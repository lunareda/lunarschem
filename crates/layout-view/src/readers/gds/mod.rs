// SPDX-License-Identifier: GPL-3.0-or-later
//! GDSII stream reader (plain `.gds` and gzip-compressed `.gds.gz`).
//!
//! A GDSII file is a flat list of records. Each starts with a 4-byte header: a big-endian length
//! that includes the header, a record type and a data type. Nesting comes from paired records:
//! `BGNLIB .. ENDLIB` holds cells (`BGNSTR .. ENDSTR`), which hold elements
//! (`BOUNDARY`, `PATH`, `SREF`, .. up to `ENDEL`).

mod element;
mod record;
#[cfg(test)]
mod tests;

use std::borrow::Cow;

use crate::model::{Cell, Layout};
use crate::{LayoutError, gds::element::read_element};
use record::{Records, rec};

/// Largest stream accepted (1 GiB), both compressed and decompressed.
pub const MAX_GDS_BYTES: usize = 1024 * 1024 * 1024;

/// KLayout stores data about generated cells in a cell of this name. It is not part of the layout.
const KLAYOUT_CONTEXT: &str = "$$$CONTEXT_INFO$$$";

/// Read a whole GDSII stream (plain `.gds` or gzip-compressed `.gds.gz`).
///
/// # Errors
/// [`LayoutError::Malformed`] when the stream is cut short or a record is out of place, or
/// [`LayoutError::LimitExceeded`] when the stream exceeds [`MAX_GDS_BYTES`].
pub fn parse_gds(bytes: &[u8]) -> Result<Layout, LayoutError> {
    if bytes.len() > MAX_GDS_BYTES {
        return Err(LayoutError::LimitExceeded(format!(
            "GDSII stream is larger than {MAX_GDS_BYTES} bytes"
        )));
    }
    let data: Cow<'_, [u8]> = if bytes.starts_with(&[0x1f, 0x8b]) {
        Cow::Owned(gunzip_bounded(bytes, MAX_GDS_BYTES)?)
    } else {
        Cow::Borrowed(bytes)
    };
    parse_gds_uncompressed(&data)
}

/// Decompress an RFC 1952 gzip stream with a hard output limit to guard against decompression bombs.
fn gunzip_bounded(bytes: &[u8], max_bytes: usize) -> Result<Vec<u8>, LayoutError> {
    let err = |msg: &str| LayoutError::Malformed {
        format: "GDSII",
        offset: 0,
        message: format!("invalid gzip stream: {msg}"),
    };
    if bytes.len() < 18 {
        return Err(err("truncated gzip header"));
    }
    if bytes.get(2) != Some(&0x08) {
        return Err(err("unsupported gzip compression method"));
    }
    let flg = bytes.get(3).copied().unwrap_or(0);
    let mut pos = 10usize;
    if (flg & 0x04) != 0 {
        let lo = bytes
            .get(pos)
            .copied()
            .ok_or_else(|| err("truncated FEXTRA"))?;
        let hi = bytes
            .get(pos + 1)
            .copied()
            .ok_or_else(|| err("truncated FEXTRA"))?;
        let xlen = usize::from(u16::from_le_bytes([lo, hi]));
        pos = pos.saturating_add(2).saturating_add(xlen);
    }
    if (flg & 0x08) != 0 {
        pos = skip_cstr(bytes, pos).ok_or_else(|| err("unterminated FNAME"))?;
    }
    if (flg & 0x10) != 0 {
        pos = skip_cstr(bytes, pos).ok_or_else(|| err("unterminated FCOMMENT"))?;
    }
    if (flg & 0x02) != 0 {
        pos = pos.saturating_add(2);
    }
    let end = bytes.len().saturating_sub(8);
    let payload = bytes
        .get(pos..end)
        .ok_or_else(|| err("truncated gzip payload"))?;
    miniz_oxide::inflate::decompress_to_vec_with_limit(payload, max_bytes).map_err(|e| {
        if e.status == miniz_oxide::inflate::TINFLStatus::HasMoreOutput {
            LayoutError::LimitExceeded(format!(
                "decompressed GDSII stream exceeds {max_bytes} bytes"
            ))
        } else {
            err("corrupt deflate payload")
        }
    })
}

fn skip_cstr(bytes: &[u8], start: usize) -> Option<usize> {
    let tail = bytes.get(start..)?;
    let nul = tail.iter().position(|&b| b == 0)?;
    Some(start + nul + 1)
}

fn parse_gds_uncompressed(bytes: &[u8]) -> Result<Layout, LayoutError> {
    let mut records = Records::new(bytes);
    let first = records.expect_next("HEADER")?;
    if first.kind != rec::HEADER {
        return Err(first.error("not a GDSII file: the first record is not HEADER"));
    }

    let mut layout = Layout::default();
    loop {
        let r = records.expect_next("ENDLIB")?;
        match r.kind {
            rec::LIBNAME => layout.name = r.text(),
            rec::UNITS => {
                // Two numbers: user units per database unit, and metres per database unit.
                let metres = r.real(1)?;
                let um = metres * 1e6;
                if !um.is_finite() || um <= 0.0 {
                    return Err(r.error("database unit is not a positive number"));
                }
                // The 8-byte real is not exact: 1 nm reads as 0.0009999999999999998 um.
                layout.dbu_um = (um * 1e9).round() / 1e9;
                if layout.dbu_um <= 0.0 {
                    layout.dbu_um = um;
                }
            }
            rec::BGNSTR => read_cell(&mut records, &mut layout)?,
            rec::ENDLIB => break,
            // Library-wide extras (fonts, generations, attribute tables) do not affect drawing.
            _ => {}
        }
    }
    if layout.dbu_um <= 0.0 {
        return Err(LayoutError::Malformed {
            format: "GDSII",
            offset: 0,
            message: "the UNITS record is missing".to_owned(),
        });
    }
    warn_missing_cells(&mut layout);
    Ok(layout)
}

fn read_cell(records: &mut Records<'_>, layout: &mut Layout) -> Result<(), LayoutError> {
    let mut cell = Cell::default();
    loop {
        let r = records.expect_next("ENDSTR")?;
        match r.kind {
            rec::STRNAME => cell.name = r.text(),
            rec::ENDSTR => {
                if cell.name.is_empty() {
                    return Err(r.error("cell without a name"));
                }
                if cell.name != KLAYOUT_CONTEXT {
                    layout.add_cell(cell);
                }
                return Ok(());
            }
            rec::BOUNDARY
            | rec::PATH
            | rec::SREF
            | rec::AREF
            | rec::TEXT
            | rec::NODE
            | rec::BOX => read_element(r.kind, records, layout, &mut cell)?,
            rec::BGNSTR | rec::ENDLIB => {
                return Err(r.error("cell is not closed with ENDSTR"));
            }
            _ => {}
        }
    }
}

/// Name each missing cell once.
fn warn_missing_cells(layout: &mut Layout) {
    let missing: std::collections::BTreeSet<String> = layout
        .cells
        .iter()
        .flat_map(|c| &c.refs)
        .filter(|r| !layout.cell_index.contains_key(&r.cell))
        .map(|r| r.cell.clone())
        .collect();
    for name in missing {
        layout.warn(format!("cell `{name}` is used but not in the file"));
    }
}
