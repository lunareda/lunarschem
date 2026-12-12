// SPDX-License-Identifier: GPL-3.0-or-later
//! Turning a cell into a flat, bounded list of shapes to draw.

use std::collections::HashSet;

use serde::Serialize;

use crate::LayoutError;
use crate::hier::{Hierarchy, array_bbox, shape_bbox};
use crate::model::{ArraySpec, BBox, CellRef, LayerId, Layout, Shape, ShapeKind, Transform};
use crate::path::path_outline;

/// What to include. Lengths are in database units of the shown cell.
#[derive(Debug, Clone, Default)]
pub struct DisplayOptions {
    /// Only shapes that touch this box.
    pub region: Option<BBox>,
    /// Cells smaller than this in both directions are drawn as one empty box.
    pub min_size: f64,
    /// Only these layers; `None` shows all.
    pub layers: Option<HashSet<LayerId>>,
    /// Most items to return; 0 means [`DEFAULT_MAX_ITEMS`].
    pub max_items: usize,
}

pub const DEFAULT_MAX_ITEMS: usize = 500_000;
/// Cell copies and shapes looked at before giving up, whatever is drawn.
const MAX_VISITS: u64 = 20_000_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum DisplayItem {
    Polygon {
        layer: LayerId,
        points: Vec<(f64, f64)>,
    },
    Text {
        layer: LayerId,
        at: (f64, f64),
        text: String,
    },
    /// Stands for a cell too small to show.
    CellBox(BBox),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DisplayList {
    pub items: Vec<DisplayItem>,
    pub bbox: Option<BBox>,
    /// The list is incomplete because a limit was reached.
    pub truncated: bool,
}

/// List what `cell` looks like.
///
/// # Errors
/// [`LayoutError::NotFound`] when the layout has no such cell.
pub fn build_display(
    layout: &Layout,
    hier: &Hierarchy,
    cell: &str,
    options: &DisplayOptions,
) -> Result<DisplayList, LayoutError> {
    let top = layout
        .cell_position(cell)
        .ok_or_else(|| LayoutError::NotFound(format!("no cell `{cell}` in the layout")))?;
    let mut w = Walker {
        layout,
        hier,
        options,
        max_items: match options.max_items {
            0 => DEFAULT_MAX_ITEMS,
            n => n,
        },
        visits: 0,
        stack: vec![(top, Transform::default())],
        out: DisplayList {
            bbox: hier.bbox(top),
            ..DisplayList::default()
        },
    };
    while let Some((cell, at)) = w.stack.pop() {
        if !w.draw_cell(cell, &at) {
            w.out.truncated = true;
            break;
        }
    }
    Ok(w.out)
}

struct Walker<'a> {
    layout: &'a Layout,
    hier: &'a Hierarchy,
    options: &'a DisplayOptions,
    max_items: usize,
    visits: u64,
    stack: Vec<(usize, Transform)>,
    out: DisplayList,
}

impl Walker<'_> {
    /// Count one unit of work; `false` once the list is full or the walk has taken too long.
    fn go_on(&mut self) -> bool {
        self.visits += 1;
        self.visits <= MAX_VISITS && self.out.items.len() < self.max_items
    }

    fn visible(&self, b: &BBox) -> bool {
        self.options.region.as_ref().is_none_or(|r| r.touches(b))
    }

    fn draw_cell(&mut self, index: usize, at: &Transform) -> bool {
        let Some(cell) = self.layout.cells.get(index) else {
            return true;
        };
        for shape in &cell.shapes {
            if !self.go_on() {
                return false;
            }
            self.draw_shape(shape, at);
        }
        for (i, r) in cell.refs.iter().enumerate() {
            if !self.hier.is_loop(index, i) && !self.place(r, at) {
                return false;
            }
        }
        true
    }

    fn draw_shape(&mut self, shape: &Shape, at: &Transform) {
        if self
            .options
            .layers
            .as_ref()
            .is_some_and(|l| !l.contains(&shape.layer))
            || !shape_bbox(shape).is_some_and(|b| self.visible(&b.transformed(at)))
        {
            return;
        }
        let layer = shape.layer;
        let map = |x: f64, y: f64| at.apply(x, y);
        let points: Vec<(f64, f64)> = match &shape.kind {
            ShapeKind::Text { at: p, text } => {
                self.out.items.push(DisplayItem::Text {
                    layer,
                    at: map(f64::from(p.x), f64::from(p.y)),
                    text: text.clone(),
                });
                return;
            }
            ShapeKind::Rect(a, b) => {
                let (x0, y0) = (f64::from(a.x), f64::from(a.y));
                let (x1, y1) = (f64::from(b.x), f64::from(b.y));
                vec![map(x0, y0), map(x1, y0), map(x1, y1), map(x0, y1)]
            }
            ShapeKind::Polygon(points) => points
                .iter()
                .map(|p| map(f64::from(p.x), f64::from(p.y)))
                .collect(),
            ShapeKind::Path {
                points,
                width,
                ends,
            } => match path_outline(points, *width, *ends) {
                Some(outline) => outline.into_iter().map(|(x, y)| map(x, y)).collect(),
                None => return, // a line without width has no area to fill
            },
        };
        self.out.items.push(DisplayItem::Polygon { layer, points });
    }

    /// Queue every visible copy of `r`, or draw one box for copies too small to see.
    fn place(&mut self, r: &CellRef, at: &Transform) -> bool {
        let Some(child) = self.layout.cell_position(&r.cell) else {
            return true;
        };
        let Some(first) = self.hier.ref_bbox(self.layout, r) else {
            return true;
        };
        let all = array_bbox(&first, r).transformed(at);
        if !self.visible(&all) {
            return true;
        }
        let one = first.transformed(at);
        let min = self.options.min_size;
        if one.width() < min && one.height() < min {
            if !self.go_on() {
                return false;
            }
            self.out.items.push(DisplayItem::CellBox(all));
            return true;
        }
        let (cols, rows) = self.visible_copies(&r.array, &first, at);
        for row in rows.0..rows.1 {
            for col in cols.0..cols.1 {
                if !self.go_on() {
                    return false;
                }
                let (dx, dy) = r.array.offset(col, row);
                let shift = Transform::shift(dx, dy);
                let b = BBox {
                    x0: first.x0 + dx,
                    y0: first.y0 + dy,
                    x1: first.x1 + dx,
                    y1: first.y1 + dy,
                };
                if self.visible(&b.transformed(at)) {
                    let local = at.then_inner(&shift.then_inner(&r.transform));
                    self.stack.push((child, local));
                }
            }
        }
        true
    }

    /// The columns and rows worth visiting. For an upright grid the region gives them directly, so
    /// zooming into a huge memory array does not walk over a billion copies.
    fn visible_copies(
        &self,
        array: &ArraySpec,
        first: &BBox,
        at: &Transform,
    ) -> ((u32, u32), (u32, u32)) {
        let full = ((0, array.cols), (0, array.rows));
        let (Some(region), true) = (self.options.region, array.count() > 1) else {
            return full;
        };
        let Some(region) = inverse(at).map(|inv| region.transformed(&inv)) else {
            return full;
        };
        let upright = array.col_step.1 == 0.0 && array.row_step.0 == 0.0;
        let turned = array.col_step.0 == 0.0 && array.row_step.1 == 0.0;
        let x = |step: f64, n: u32| span(step, n, (first.x0, first.x1), (region.x0, region.x1));
        let y = |step: f64, n: u32| span(step, n, (first.y0, first.y1), (region.y0, region.y1));
        if upright {
            (
                x(array.col_step.0, array.cols),
                y(array.row_step.1, array.rows),
            )
        } else if turned {
            (
                y(array.col_step.1, array.cols),
                x(array.row_step.0, array.rows),
            )
        } else {
            full
        }
    }
}

/// Which of `n` copies, `step` apart, can overlap `want` when the first covers `have`.
fn span(step: f64, n: u32, have: (f64, f64), want: (f64, f64)) -> (u32, u32) {
    if step == 0.0 || !step.is_finite() {
        return (0, n);
    }
    let (a, b) = ((want.0 - have.1) / step, (want.1 - have.0) / step);
    let limit = f64::from(n);
    // One extra copy on each side absorbs rounding. Both values are inside 0..=n, so the casts
    // cannot lose anything.
    let lo = (a.min(b).floor() - 1.0).clamp(0.0, limit);
    let hi = (a.max(b).ceil() + 2.0).clamp(0.0, limit);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (lo as u32, hi as u32)
}

fn inverse(t: &Transform) -> Option<Transform> {
    let det = t.a * t.e - t.b * t.d;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let (a, b, d, e) = (t.e / det, -t.b / det, -t.d / det, t.a / det);
    Some(Transform {
        a,
        b,
        c: -(a * t.c + b * t.f),
        d,
        e,
        f: -(d * t.c + e * t.f),
    })
}
