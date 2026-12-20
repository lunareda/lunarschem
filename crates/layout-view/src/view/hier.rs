// SPDX-License-Identifier: GPL-3.0-or-later
//! Facts about whole cells: bounding boxes and shape counts through the hierarchy.
//!
//! Counting the shapes of a chip by visiting each copy would take forever, so results are worked
//! out once per cell, children first, and multiplied by the number of copies.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;

use crate::model::{BBox, CellRef, LayerId, Layout, Shape, ShapeKind, Transform, extend};
use crate::path::path_outline;

/// Shapes on one layer of a cell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LayerCount {
    /// Drawn in the cell itself.
    pub own: u64,
    /// Including every copy of every cell below it.
    pub flat: u64,
}

/// Summary of one unique child cell referenced by a parent cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChildSummary {
    pub cell: usize,
    pub name: String,
    /// Total placed copies (including array repetitions).
    pub instances: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Hierarchy {
    boxes: Vec<Option<BBox>>,
    counts: Vec<BTreeMap<LayerId, LayerCount>>,
    /// Unique children of each cell, worked out once so a cell browser can ask every frame.
    children: Vec<Vec<ChildSummary>>,
    /// References that would close a loop, as (cell, reference) positions. They are never followed.
    loops: HashSet<(usize, usize)>,
    pub warnings: Vec<String>,
}

impl Hierarchy {
    #[must_use]
    pub fn new(layout: &Layout) -> Self {
        let mut h = Self {
            boxes: vec![None; layout.cells.len()],
            counts: vec![BTreeMap::new(); layout.cells.len()],
            ..Self::default()
        };
        for cell in h.children_first(layout) {
            h.measure(layout, cell);
        }
        h.children = (0..layout.cells.len())
            .map(|cell| h.unique_children(layout, cell))
            .collect();
        h
    }

    /// The box around a cell and everything in it; `None` when it is empty.
    #[must_use]
    pub fn bbox(&self, cell: usize) -> Option<BBox> {
        self.boxes.get(cell).copied().flatten()
    }

    #[must_use]
    pub fn counts(&self, cell: usize) -> Option<&BTreeMap<LayerId, LayerCount>> {
        self.counts.get(cell)
    }

    /// Total flattened shapes across all layers of `cell`.
    #[must_use]
    pub fn total_flat_shapes(&self, cell: usize) -> u64 {
        self.counts(cell).map_or(0, |m| {
            m.values().fold(0u64, |acc, n| acc.saturating_add(n.flat))
        })
    }

    /// Unique child cells referenced by `cell` (excluding loop references), in order of first use.
    #[must_use]
    pub fn children(&self, cell: usize) -> &[ChildSummary] {
        self.children.get(cell).map_or(&[], Vec::as_slice)
    }

    fn unique_children(&self, layout: &Layout, cell: usize) -> Vec<ChildSummary> {
        let Some(parent) = layout.cells.get(cell) else {
            return Vec::new();
        };
        let mut out: Vec<ChildSummary> = Vec::new();
        let mut index_map = std::collections::HashMap::<usize, usize>::new();
        for (i, r) in parent.refs.iter().enumerate() {
            if self.is_loop(cell, i) {
                continue;
            }
            let Some(child) = layout.cell_position(&r.cell) else {
                continue;
            };
            let copies = r.array.count();
            if let Some(&slot) = index_map.get(&child) {
                if let Some(entry) = out.get_mut(slot) {
                    entry.instances = entry.instances.saturating_add(copies);
                }
            } else {
                index_map.insert(child, out.len());
                out.push(ChildSummary {
                    cell: child,
                    name: r.cell.clone(),
                    instances: copies,
                });
            }
        }
        out
    }

    /// The box around the first copy of a reference, in the parent's coordinates.
    #[must_use]
    pub fn ref_bbox(&self, layout: &Layout, r: &CellRef) -> Option<BBox> {
        let child = layout.cell_position(&r.cell)?;
        Some(self.bbox(child)?.transformed(&r.transform))
    }

    /// Where `cell` first appears below `top`, as the map from its coordinates to `top`'s.
    #[must_use]
    pub fn first_placement(&self, layout: &Layout, top: &str, cell: &str) -> Option<Transform> {
        let top = layout.cell_position(top)?;
        let want = layout.cell_position(cell)?;
        let mut seen = HashSet::from([top]);
        let mut queue = std::collections::VecDeque::from([(top, Transform::default())]);
        while let Some((at, map)) = queue.pop_front() {
            if at == want {
                return Some(map);
            }
            for r in layout.cells.get(at).into_iter().flat_map(|c| &c.refs) {
                if let Some(child) = layout.cell_position(&r.cell)
                    && seen.insert(child)
                {
                    queue.push_back((child, map.then_inner(&r.transform)));
                }
            }
        }
        None
    }

    #[must_use]
    pub fn is_loop(&self, cell: usize, reference: usize) -> bool {
        self.loops.contains(&(cell, reference))
    }

    /// Depth-first order with each cell after the cells it uses. The stack is a `Vec` on the heap:
    /// recursion would overflow the program's stack on a file that nests cells very deeply.
    fn children_first(&mut self, layout: &Layout) -> Vec<usize> {
        #[derive(Clone, Copy, PartialEq)]
        enum Seen {
            No,
            Open,
            Done,
        }
        let mut seen = vec![Seen::No; layout.cells.len()];
        let mut order = Vec::with_capacity(layout.cells.len());
        for start in 0..layout.cells.len() {
            if seen.get(start) != Some(&Seen::No) {
                continue;
            }
            let mut stack = vec![(start, 0usize)];
            if let Some(s) = seen.get_mut(start) {
                *s = Seen::Open;
            }
            while let Some((cell, next)) = stack.pop() {
                let Some(r) = layout.cells.get(cell).and_then(|c| c.refs.get(next)) else {
                    if let Some(s) = seen.get_mut(cell) {
                        *s = Seen::Done;
                    }
                    order.push(cell);
                    continue;
                };
                stack.push((cell, next + 1));
                let Some(child) = layout.cell_position(&r.cell) else {
                    continue;
                };
                match seen.get(child) {
                    Some(Seen::No) => {
                        if let Some(s) = seen.get_mut(child) {
                            *s = Seen::Open;
                        }
                        stack.push((child, 0));
                    }
                    Some(Seen::Open) => {
                        self.loops.insert((cell, next));
                        if self.warnings.len() < 50 {
                            let parent = layout.cells.get(cell).map_or("", |c| c.name.as_str());
                            self.warnings.push(format!(
                                "cell `{parent}` contains itself through `{}`; that reference is left out",
                                r.cell
                            ));
                        }
                    }
                    _ => {}
                }
            }
        }
        order
    }

    fn measure(&mut self, layout: &Layout, index: usize) {
        let Some(cell) = layout.cells.get(index) else {
            return;
        };
        let mut bbox = None;
        let mut counts: BTreeMap<LayerId, LayerCount> = BTreeMap::new();
        for shape in &cell.shapes {
            if let Some(b) = shape_bbox(shape) {
                extend(&mut bbox, b);
            }
            let c = counts.entry(shape.layer).or_default();
            c.own += 1;
            c.flat += 1;
        }
        for (i, r) in cell.refs.iter().enumerate() {
            if self.is_loop(index, i) {
                continue;
            }
            if let Some(b) = self.ref_bbox(layout, r) {
                extend(&mut bbox, array_bbox(&b, r));
            }
            let child = layout.cell_position(&r.cell);
            if let Some(child_counts) = child.and_then(|c| self.counts.get(c)) {
                let copies = r.array.count();
                for (layer, n) in child_counts {
                    let c = counts.entry(*layer).or_default();
                    // A few nested arrays can describe more shapes than a u64 counts.
                    c.flat = c.flat.saturating_add(n.flat.saturating_mul(copies));
                }
            }
        }
        if let Some(b) = self.boxes.get_mut(index) {
            *b = bbox;
        }
        if let Some(c) = self.counts.get_mut(index) {
            *c = counts;
        }
    }
}

/// The box around all copies, given the box of the first.
pub(crate) fn array_bbox(first: &BBox, r: &CellRef) -> BBox {
    let (c, w) = (
        r.array.cols.saturating_sub(1),
        r.array.rows.saturating_sub(1),
    );
    [(c, 0), (0, w), (c, w)]
        .iter()
        .fold(*first, |acc, &(i, j)| {
            let (dx, dy) = r.array.offset(i, j);
            acc.union(BBox {
                x0: first.x0 + dx,
                y0: first.y0 + dy,
                x1: first.x1 + dx,
                y1: first.y1 + dy,
            })
        })
}

#[must_use]
pub fn shape_bbox(shape: &Shape) -> Option<BBox> {
    let of = |points: &mut dyn Iterator<Item = (f64, f64)>| {
        let mut b = None;
        for (x, y) in points {
            extend(&mut b, BBox::point(x, y));
        }
        b
    };
    let int = |p: &crate::model::Point| (f64::from(p.x), f64::from(p.y));
    match &shape.kind {
        ShapeKind::Polygon(points) => of(&mut points.iter().map(int)),
        ShapeKind::Rect(a, b) => of(&mut [int(a), int(b)].into_iter()),
        ShapeKind::Text { at, .. } => of(&mut std::iter::once(int(at))),
        ShapeKind::Path {
            points,
            width,
            ends,
        } => match path_outline(points, *width, *ends) {
            Some(outline) => of(&mut outline.into_iter()),
            None => of(&mut points.iter().map(int)),
        },
    }
}
