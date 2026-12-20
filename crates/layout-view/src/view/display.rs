// SPDX-License-Identifier: GPL-3.0-or-later
//! Turning a cell into a flat, bounded list of shapes to draw.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};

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
    /// Maximum hierarchy depth to descend (`None` = full hierarchy, `Some(0)` = top cell + child
    /// bounding boxes only).
    pub max_depth: Option<usize>,
}

pub const DEFAULT_MAX_ITEMS: usize = 500_000;
/// Cell copies and shapes looked at before giving up, whatever is drawn.
const MAX_VISITS: u64 = 20_000_000;
/// Outlines drawn for cell copies left out once the list is full, as a share of `max_items`.
const OUTLINE_SHARE: usize = 4;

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
    /// Stands for a cell too small to show, or beyond [`DisplayOptions::max_depth`].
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
/// Bigger cell copies are opened first, so when a limit is reached the copies left out are the
/// smallest ones, and each is drawn as an outline ([`DisplayItem::CellBox`]) rather than vanishing.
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
        seq: 0,
        queue: BinaryHeap::new(),
        missed: Vec::new(),
        out: DisplayList {
            bbox: hier.bbox(top),
            ..DisplayList::default()
        },
    };
    let whole = w.out.bbox;
    w.push(top, Transform::default(), 0, whole);
    while let Some(next) = w.queue.pop() {
        if !w.draw_cell(next.cell, &next.at, next.depth) {
            w.out.truncated = true;
            w.missed.extend(next.bbox);
            break;
        }
    }
    if w.out.truncated {
        w.outline_missed();
    }
    Ok(w.out)
}

/// A cell copy waiting to be drawn; the biggest comes out of the queue first.
struct Pending {
    size: f64,
    seq: u64,
    cell: usize,
    at: Transform,
    depth: usize,
    bbox: Option<BBox>,
}

impl Ord for Pending {
    fn cmp(&self, other: &Self) -> Ordering {
        // Equal sizes keep the order they were found in.
        self.size
            .total_cmp(&other.size)
            .then_with(|| other.seq.cmp(&self.seq))
    }
}

impl PartialOrd for Pending {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Pending {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Pending {}

struct Walker<'a> {
    layout: &'a Layout,
    hier: &'a Hierarchy,
    options: &'a DisplayOptions,
    max_items: usize,
    visits: u64,
    seq: u64,
    queue: BinaryHeap<Pending>,
    /// Boxes of copies a limit cut short, outlined at the end.
    missed: Vec<BBox>,
    out: DisplayList,
}

impl Walker<'_> {
    fn push(&mut self, cell: usize, at: Transform, depth: usize, bbox: Option<BBox>) {
        let size = bbox.map_or(f64::INFINITY, |b| b.width() * b.height());
        self.seq += 1;
        self.queue.push(Pending {
            size: if size.is_nan() { 0.0 } else { size },
            seq: self.seq,
            cell,
            at,
            depth,
            bbox,
        });
    }

    /// Outline what a limit left out, biggest first, so a block never just disappears.
    fn outline_missed(&mut self) {
        let room = self.max_items / OUTLINE_SHARE;
        let missed = std::mem::take(&mut self.missed);
        let queued = std::iter::from_fn(|| self.queue.pop()).filter_map(|p| p.bbox);
        let boxes: Vec<BBox> = missed.into_iter().chain(queued).take(room).collect();
        self.out
            .items
            .extend(boxes.into_iter().map(DisplayItem::CellBox));
    }

    /// Count one unit of work; `false` once the list is full or the walk has taken too long.
    fn go_on(&mut self) -> bool {
        self.visits += 1;
        self.visits <= MAX_VISITS && self.out.items.len() < self.max_items
    }

    fn visible(&self, b: &BBox) -> bool {
        self.options.region.as_ref().is_none_or(|r| r.touches(b))
    }

    fn draw_cell(&mut self, index: usize, at: &Transform, depth: usize) -> bool {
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
            if !self.hier.is_loop(index, i) && !self.place(r, at, depth) {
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

    /// Queue every visible copy of `r`, or draw one box for copies too small or past `max_depth`.
    fn place(&mut self, r: &CellRef, at: &Transform, depth: usize) -> bool {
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
        let depth_capped = self.options.max_depth.is_some_and(|max| depth >= max);
        if depth_capped || (one.width() < min && one.height() < min) {
            if !self.go_on() {
                self.missed.push(all);
                return false;
            }
            self.out.items.push(DisplayItem::CellBox(all));
            return true;
        }
        let (cols, rows) = self.visible_copies(&r.array, &first, at);
        for row in rows.0..rows.1 {
            for col in cols.0..cols.1 {
                if !self.go_on() {
                    self.missed.push(all);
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
                let placed = b.transformed(at);
                if self.visible(&placed) {
                    let local = at.then_inner(&shift.then_inner(&r.transform));
                    self.push(child, local, depth + 1, Some(placed));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cell, Layer, Point};

    #[test]
    fn max_depth_zero_draws_child_cells_as_boxes_only() -> Result<(), LayoutError> {
        let mut layout = Layout {
            name: "test".to_owned(),
            dbu_um: 0.001,
            ..Layout::default()
        };
        let layer = layout.intern_layer(Layer {
            gds: Some((68, 20)),
            name: "68/20".to_owned(),
        });
        layout.add_cell(Cell {
            name: "child".to_owned(),
            shapes: vec![Shape {
                layer,
                kind: ShapeKind::Rect(Point { x: 0, y: 0 }, Point { x: 10, y: 10 }),
            }],
            refs: Vec::new(),
        });
        layout.add_cell(Cell {
            name: "top".to_owned(),
            shapes: Vec::new(),
            refs: vec![CellRef {
                cell: "child".to_owned(),
                name: None,
                transform: Transform::default(),
                array: ArraySpec::single(),
            }],
        });
        let hier = Hierarchy::new(&layout);
        let depth0 = build_display(
            &layout,
            &hier,
            "top",
            &DisplayOptions {
                max_depth: Some(0),
                ..DisplayOptions::default()
            },
        )?;
        assert_eq!(depth0.items.len(), 1);
        assert!(matches!(
            depth0.items.first(),
            Some(DisplayItem::CellBox(_))
        ));

        let full = build_display(&layout, &hier, "top", &DisplayOptions::default())?;
        assert_eq!(full.items.len(), 1);
        assert!(matches!(
            full.items.first(),
            Some(DisplayItem::Polygon { .. })
        ));
        Ok(())
    }

    /// A full list used to drop whole blocks that a depth-first walk had not reached yet, so parts
    /// of a memory macro appeared and vanished while zooming. Big blocks now come first and the
    /// copies left out are outlined.
    #[test]
    fn a_full_list_keeps_big_blocks_and_outlines_what_it_left_out() -> Result<(), LayoutError> {
        let mut layout = Layout {
            name: "test".to_owned(),
            dbu_um: 0.001,
            ..Layout::default()
        };
        let layer = layout.intern_layer(Layer {
            gds: Some((8, 0)),
            name: "8/0".to_owned(),
        });
        let rect = |x1, y1| Shape {
            layer,
            kind: ShapeKind::Rect(Point { x: 0, y: 0 }, Point { x: x1, y: y1 }),
        };
        let place = |cell: &str, x, array| CellRef {
            cell: cell.to_owned(),
            name: None,
            transform: Transform::shift(x, 0.0),
            array,
        };
        layout.add_cell(Cell {
            name: "bit".to_owned(),
            shapes: vec![rect(10, 10)],
            refs: Vec::new(),
        });
        layout.add_cell(Cell {
            name: "periphery".to_owned(),
            shapes: vec![rect(1000, 1000)],
            refs: Vec::new(),
        });
        let bits = ArraySpec {
            cols: 100,
            rows: 1,
            col_step: (20.0, 0.0),
            ..ArraySpec::single()
        };
        layout.add_cell(Cell {
            name: "top".to_owned(),
            shapes: Vec::new(),
            // The periphery is placed first, so a depth-first walk reached it last.
            refs: vec![
                place("periphery", -2000.0, ArraySpec::single()),
                place("bit", 0.0, bits),
            ],
        });
        let hier = Hierarchy::new(&layout);
        let options = DisplayOptions {
            max_items: 40,
            ..DisplayOptions::default()
        };
        let list = build_display(&layout, &hier, "top", &options)?;
        assert!(list.truncated);
        let big = list.items.iter().any(|item| match item {
            DisplayItem::Polygon { points, .. } => points.contains(&(-1000.0, 1000.0)),
            _ => false,
        });
        assert!(
            big,
            "the periphery must be drawn before the small bit cells"
        );
        let outlines = list
            .items
            .iter()
            .filter(|item| matches!(item, DisplayItem::CellBox(_)))
            .count();
        assert!(outlines > 0, "bit cells left out must be outlined");
        assert!(list.items.len() <= options.max_items + options.max_items / OUTLINE_SHARE);
        Ok(())
    }
}
