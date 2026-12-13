// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading one GDSII element, from its opening record to `ENDEL`.

use crate::LayoutError;
use crate::gds::record::{Record, Records, rec};
use crate::model::{
    ArraySpec, Cell, CellRef, Layer, Layout, PathEnds, Point, Shape, ShapeKind, Transform,
};

/// Everything an element can carry. Which fields matter depends on the element.
#[derive(Default)]
struct Fields {
    layer: i32,
    datatype: i32,
    width: i32,
    path_type: i16,
    begin_ext: i32,
    end_ext: i32,
    points: Vec<Point>,
    name: String,
    text: String,
    cols_rows: Option<(u16, u16)>,
    mirror: bool,
    mag: Option<f64>,
    angle: f64,
}

/// Read the records up to `ENDEL` and add the element to `cell`.
pub(super) fn read_element(
    kind: u8,
    records: &mut Records<'_>,
    layout: &mut Layout,
    cell: &mut Cell,
) -> Result<(), LayoutError> {
    let mut f = Fields::default();
    let end = loop {
        let r = records.expect_next("ENDEL")?;
        match r.kind {
            rec::ENDEL => break r,
            rec::LAYER => f.layer = layer_number(&r)?,
            rec::DATATYPE | rec::TEXTTYPE | rec::BOXTYPE | rec::NODETYPE => {
                f.datatype = layer_number(&r)?;
            }
            rec::WIDTH => f.width = r.int32(0)?,
            rec::PATHTYPE => f.path_type = r.int16(0)?,
            rec::BGNEXTN => f.begin_ext = r.int32(0)?,
            rec::ENDEXTN => f.end_ext = r.int32(0)?,
            // Long outlines are split over several XY records, so add to what is there.
            rec::XY => read_points(&r, &mut f.points)?,
            rec::SNAME => f.name = r.text(),
            rec::STRING => f.text = r.text(),
            rec::COLROW => f.cols_rows = Some((r.uint16(0)?, r.uint16(1)?)),
            rec::STRANS => f.mirror = r.int16(0)? < 0, // bit 0, the sign bit
            rec::MAG => f.mag = Some(r.real(0)?),
            rec::ANGLE => f.angle = r.real(0)?,
            rec::BGNSTR | rec::ENDSTR | rec::ENDLIB => {
                return Err(r.error("element is not closed with ENDEL"));
            }
            _ => {}
        }
    };
    match kind {
        rec::SREF | rec::AREF => {
            let r = cell_ref(kind, f, &end)?;
            cell.refs.push(r);
        }
        rec::NODE => {} // electrical hints, never drawn
        _ => {
            if let Some((layer, kind)) = shape(kind, f) {
                let layer = layout.intern_layer(layer);
                cell.shapes.push(Shape { layer, kind });
            } else {
                layout.warn(format!(
                    "cell `{}`: shape without area or points at byte {} left out",
                    cell.name, end.offset
                ));
            }
        }
    }
    Ok(())
}

/// Layer numbers are stored signed, but files above 32767 mean the unsigned value.
fn layer_number(r: &Record<'_>) -> Result<i32, LayoutError> {
    r.uint16(0).map(i32::from)
}

fn read_points(r: &Record<'_>, out: &mut Vec<Point>) -> Result<(), LayoutError> {
    if r.data.len() % 8 != 0 {
        return Err(r.error("XY record does not hold whole points"));
    }
    let count = r.data.len() / 8;
    out.reserve(count);
    for i in 0..count {
        out.push(Point {
            x: r.int32(i * 2)?,
            y: r.int32(i * 2 + 1)?,
        });
    }
    Ok(())
}

fn shape(kind: u8, f: Fields) -> Option<(Layer, ShapeKind)> {
    let layer = Layer {
        gds: Some((f.layer, f.datatype)),
        name: format!("{}/{}", f.layer, f.datatype),
    };
    let mut points = f.points;
    let first = *points.first()?;
    let kind = match kind {
        rec::TEXT => ShapeKind::Text {
            at: first,
            text: f.text,
        },
        rec::PATH => {
            // A negative width means "do not scale with the cell"; the size is the same here.
            let width = f.width.saturating_abs();
            let half = width / 2;
            let ends = match f.path_type {
                1 => PathEnds::Round,
                2 => PathEnds::Extended(half, half),
                4 => PathEnds::Extended(f.begin_ext, f.end_ext),
                _ => PathEnds::Flush,
            };
            ShapeKind::Path {
                points,
                width,
                ends,
            }
        }
        _ => {
            if points.len() > 1 && points.last() == Some(&first) {
                points.pop();
            }
            if points.len() < 3 {
                return None;
            }
            as_rect(&points).unwrap_or(ShapeKind::Polygon(points))
        }
    };
    Some((layer, kind))
}

/// Most polygons in a layout are boxes; storing two corners instead of four points halves memory.
fn as_rect(points: &[Point]) -> Option<ShapeKind> {
    let &[a, b, c, d] = points else {
        return None;
    };
    let upright = a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y;
    let flat = a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x;
    (upright || flat).then(|| {
        ShapeKind::Rect(
            Point {
                x: a.x.min(c.x),
                y: a.y.min(c.y),
            },
            Point {
                x: a.x.max(c.x),
                y: a.y.max(c.y),
            },
        )
    })
}

fn cell_ref(kind: u8, f: Fields, end: &Record<'_>) -> Result<CellRef, LayoutError> {
    if f.name.is_empty() {
        return Err(end.error("cell reference without a name"));
    }
    let mag = f.mag.unwrap_or(1.0);
    if !mag.is_finite() || mag <= 0.0 || !f.angle.is_finite() {
        return Err(end.error("cell reference with an impossible scale or angle"));
    }
    let at = *f
        .points
        .first()
        .ok_or_else(|| end.error("cell reference without a position"))?;
    let (x, y) = (f64::from(at.x), f64::from(at.y));
    let array = if kind == rec::AREF {
        let (Some((cols, rows)), Some(col_end), Some(row_end)) =
            (f.cols_rows, f.points.get(1), f.points.get(2))
        else {
            return Err(end.error("array reference without its size or corners"));
        };
        if cols == 0 || rows == 0 {
            return Err(end.error("array reference with no rows or columns"));
        }
        // The corners lie one step past the last copy, so the step is the distance divided
        // by the count.
        let step = |p: &Point, n: u16| {
            (
                (f64::from(p.x) - x) / f64::from(n),
                (f64::from(p.y) - y) / f64::from(n),
            )
        };
        ArraySpec {
            cols: u32::from(cols),
            rows: u32::from(rows),
            col_step: step(col_end, cols),
            row_step: step(row_end, rows),
        }
    } else {
        ArraySpec::single()
    };
    Ok(CellRef {
        cell: f.name,
        name: None,
        transform: Transform::gds(f.mirror, mag, f.angle, x, y),
        array,
    })
}
