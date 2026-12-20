// SPDX-License-Identifier: GPL-3.0-or-later
//! The streams here are built record by record, so the tests need no binary files.

use super::gunzip_bounded;
use super::record::rec;
use crate::hier::Hierarchy;
use crate::{BBox, DisplayOptions, LayoutError, build_display, parse_gds};

fn record(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut data = data.to_vec();
    if data.len() % 2 == 1 {
        data.push(0);
    }
    let len = u16::try_from(data.len() + 4).unwrap_or(u16::MAX);
    let mut out = len.to_be_bytes().to_vec();
    out.extend([kind, 0]);
    out.extend(data);
    out
}

fn i16s(v: &[i16]) -> Vec<u8> {
    v.iter().flat_map(|n| n.to_be_bytes()).collect()
}

fn i32s(v: &[i32]) -> Vec<u8> {
    v.iter().flat_map(|n| n.to_be_bytes()).collect()
}

/// 0.001 user units and 1e-9 m per database unit, as most files have it.
const UNITS: [u8; 16] = [
    0x3e, 0x41, 0x89, 0x37, 0x4b, 0xc6, 0xa7, 0xf0, 0x39, 0x44, 0xb8, 0x2f, 0xa0, 0x9b, 0x5a, 0x54,
];

fn library(cells: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = record(rec::HEADER, &i16s(&[600]));
    out.extend(record(rec::LIBNAME, b"LIB"));
    out.extend(record(rec::UNITS, &UNITS));
    for (name, body) in cells {
        out.extend(record(rec::BGNSTR, &[0; 24]));
        out.extend(record(rec::STRNAME, name.as_bytes()));
        out.extend(body);
        out.extend(record(rec::ENDSTR, &[]));
    }
    out.extend(record(rec::ENDLIB, &[]));
    out
}

fn boundary(layer: i16, xy: &[i32]) -> Vec<u8> {
    [
        record(rec::BOUNDARY, &[]),
        record(rec::LAYER, &i16s(&[layer])),
        record(rec::DATATYPE, &i16s(&[20])),
        record(rec::XY, &i32s(xy)),
        record(rec::ENDEL, &[]),
    ]
    .concat()
}

fn sref(cell: &str, xy: &[i32], extra: &[u8], array: Option<(i16, i16)>) -> Vec<u8> {
    let kind = if array.is_some() {
        rec::AREF
    } else {
        rec::SREF
    };
    let mut out = record(kind, &[]);
    out.extend(record(rec::SNAME, cell.as_bytes()));
    out.extend(extra);
    if let Some((c, r)) = array {
        out.extend(record(rec::COLROW, &i16s(&[c, r])));
    }
    out.extend(record(rec::XY, &i32s(xy)));
    out.extend(record(rec::ENDEL, &[]));
    out
}

const BOX_100_200: [i32; 10] = [0, 0, 100, 0, 100, 200, 0, 200, 0, 0];

#[test]
fn reads_shapes_references_and_arrays_with_boxes_and_counts() -> Result<(), LayoutError> {
    // Mirrored and turned by 90 degrees, then shifted: the box covers x 1000..1200, y 0..100.
    let turned = [
        record(rec::STRANS, &[0x80, 0]),
        record(rec::ANGLE, &[0x42, 0x5a, 0, 0, 0, 0, 0, 0]), // 90.0
    ]
    .concat();
    let top = [
        sref("leaf", &[1000, 0], &turned, None),
        sref("leaf", &[0, 1000, 900, 1000, 0, 1500], &[], Some((3, 2))),
    ]
    .concat();
    let layout = parse_gds(&library(&[
        ("leaf", boundary(68, &BOX_100_200)),
        ("top", top),
        ("$$$CONTEXT_INFO$$$", sref("leaf", &[0, 0], &[], None)),
    ]))?;
    assert!((layout.dbu_um - 0.001).abs() < f64::EPSILON);
    assert_eq!(layout.top_cells(), ["top"]);

    let hier = Hierarchy::new(&layout);
    let top = layout.cell_position("top").unwrap_or(usize::MAX);
    let want = BBox {
        x0: 0.0,
        y0: 0.0,
        x1: 1200.0,
        y1: 1450.0,
    };
    assert_eq!(hier.bbox(top), Some(want));
    let flat: Vec<u64> = hier
        .counts(top)
        .map(|c| c.values().map(|n| n.flat).collect())
        .unwrap_or_default();
    assert_eq!(flat, [7]);

    // A view of one array copy draws only that copy.
    let options = DisplayOptions {
        region: Some(BBox {
            x0: 310.0,
            y0: 1260.0,
            x1: 320.0,
            y1: 1270.0,
        }),
        ..DisplayOptions::default()
    };
    let list = build_display(&layout, &hier, "top", &options)?;
    assert_eq!(list.items.len(), 1);
    Ok(())
}

#[test]
fn broken_streams_are_errors_and_never_crash() {
    let good = library(&[
        ("leaf", boundary(68, &BOX_100_200)),
        ("top", sref("leaf", &[0, 0], &[], None)),
    ]);
    // Every possible cut, as a full disk or an aborted copy leaves behind.
    for end in 0..good.len() {
        assert!(
            parse_gds(good.get(..end).unwrap_or(&[])).is_err(),
            "a file cut at byte {end} was accepted"
        );
    }
    // Every byte damaged in turn: an error or a layout, but no crash and no endless loop.
    for i in 0..good.len() {
        let mut bad = good.clone();
        if let Some(b) = bad.get_mut(i) {
            *b ^= 0xff;
        }
        if let Ok(layout) = parse_gds(&bad) {
            let hier = Hierarchy::new(&layout);
            for cell in &layout.cells {
                let _ = build_display(&layout, &hier, &cell.name, &DisplayOptions::default());
            }
        }
    }
}

/// A gzip member (RFC 1952) around `data`, with a file name in the header as `gzip` writes it.
/// The CRC is left zero: the reader does not check it.
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 0x08, 0x08, 0, 0, 0, 0, 0, 0xff];
    out.extend(b"chip.gds\0");
    out.extend(miniz_oxide::deflate::compress_to_vec(data, 6));
    out.extend([0; 4]);
    out.extend(u32::try_from(data.len()).unwrap_or(0).to_le_bytes());
    out
}

#[test]
fn gzip_streams_read_like_plain_ones_and_stay_bounded() -> Result<(), LayoutError> {
    let plain = library(&[
        ("leaf", boundary(68, &BOX_100_200)),
        ("top", sref("leaf", &[0, 0], &[], None)),
    ]);
    let packed = gzip(&plain);
    let layout = parse_gds(&packed)?;
    assert_eq!(layout, parse_gds(&plain)?);
    // A decompression bomb stops at the limit instead of filling memory.
    assert!(matches!(
        gunzip_bounded(&packed, plain.len() - 1),
        Err(LayoutError::LimitExceeded(_))
    ));
    // A cut or damaged download is an error or a layout, never a crash.
    for end in 0..packed.len() {
        let _ = parse_gds(packed.get(..end).unwrap_or(&[]));
    }
    for i in 0..packed.len() {
        let mut bad = packed.clone();
        if let Some(b) = bad.get_mut(i) {
            *b ^= 0xff;
        }
        let _ = parse_gds(&bad);
    }
    Ok(())
}

#[test]
fn reference_loops_and_deep_or_huge_hierarchies_stay_bounded() -> Result<(), LayoutError> {
    let looped = parse_gds(&library(&[
        ("a", sref("b", &[0, 0], &[], None)),
        (
            "b",
            [sref("a", &[0, 0], &[], None), boundary(1, &BOX_100_200)].concat(),
        ),
    ]))?;
    let hier = Hierarchy::new(&looped);
    assert_eq!(hier.warnings.len(), 1);
    let list = build_display(&looped, &hier, "a", &DisplayOptions::default())?;
    assert_eq!(list.items.len(), 1);

    // 50,000 levels, then eight levels of 10,000 by 10,000 copies: 10^64 shapes.
    let mut cells = vec![("c0".to_owned(), boundary(1, &BOX_100_200))];
    for i in 1..50_000 {
        cells.push((
            format!("c{i}"),
            sref(&format!("c{}", i - 1), &[0, 0], &[], None),
        ));
    }
    for i in 50_000..50_008 {
        let below = format!("c{}", i - 1);
        let body = sref(&below, &[0, 0, 10, 0, 0, 10], &[], Some((10_000, 10_000)));
        cells.push((format!("c{i}"), body));
    }
    let cells: Vec<(&str, Vec<u8>)> = cells.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    let deep = parse_gds(&library(&cells))?;
    let hier = Hierarchy::new(&deep);
    let options = DisplayOptions {
        max_items: 100,
        ..DisplayOptions::default()
    };
    let list = build_display(&deep, &hier, "c50007", &options)?;
    assert!(list.truncated);
    Ok(())
}
