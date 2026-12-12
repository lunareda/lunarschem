// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout model shared by every reader.
//!
//! A layout is a set of named cells. A cell holds shapes on layers and references to other
//! cells, so one transistor drawn once can appear a million times. Coordinates are whole
//! numbers of *database units*; [`Layout::dbu_um`] says how many micrometres one unit is.

use std::collections::HashMap;

use serde::Serialize;

/// Index of a layer in [`Layout::layers`].
///
/// A `u32` wrapped in its own type (the "newtype" pattern) costs nothing at run time, but the
/// compiler now rejects passing a cell index where a layer index is expected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct LayerId(pub u32);

/// A drawing layer. GDSII numbers its layers, Magic names them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Layer {
    /// GDSII layer and datatype, when known.
    pub gds: Option<(i32, i32)>,
    /// A name: `68/20` until a `.lyp` file supplies a better one, or the Magic layer name.
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// An axis-aligned box in database units. `f64` holds every `i32` exactly, and rotated cells
/// need fractions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct BBox {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl BBox {
    #[must_use]
    pub const fn point(x: f64, y: f64) -> Self {
        Self {
            x0: x,
            y0: y,
            x1: x,
            y1: y,
        }
    }

    #[must_use]
    pub const fn union(self, o: Self) -> Self {
        Self {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    #[must_use]
    pub fn touches(&self, o: &Self) -> bool {
        self.x0 <= o.x1 && o.x0 <= self.x1 && self.y0 <= o.y1 && o.y0 <= self.y1
    }

    #[must_use]
    pub fn width(&self) -> f64 {
        self.x1 - self.x0
    }

    #[must_use]
    pub fn height(&self) -> f64 {
        self.y1 - self.y0
    }

    /// The box around this box after `t`.
    #[must_use]
    pub fn transformed(&self, t: &Transform) -> Self {
        let corners = [
            (self.x0, self.y0),
            (self.x1, self.y0),
            (self.x1, self.y1),
            (self.x0, self.y1),
        ];
        let (x, y) = t.apply(self.x0, self.y0);
        corners.iter().fold(Self::point(x, y), |b, &(cx, cy)| {
            let (x, y) = t.apply(cx, cy);
            b.union(Self::point(x, y))
        })
    }
}

/// Grow `acc` so that it also covers `add`.
pub(crate) fn extend(acc: &mut Option<BBox>, add: BBox) {
    *acc = Some(acc.map_or(add, |b| b.union(add)));
}

/// How the two ends of a path are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum PathEnds {
    #[default]
    Flush,
    Round,
    /// Extended by these many units at the start and the end.
    Extended(i32, i32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ShapeKind {
    /// A closed outline, without repeating the first point.
    Polygon(Vec<Point>),
    Rect(Point, Point),
    Path {
        points: Vec<Point>,
        width: i32,
        ends: PathEnds,
    },
    Text {
        at: Point,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shape {
    pub layer: LayerId,
    pub kind: ShapeKind,
}

/// An affine map `x' = a*x + b*y + c`, `y' = d*x + e*y + f`: rotation, mirror, scale and shift.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Transform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Default for Transform {
    fn default() -> Self {
        Self::shift(0.0, 0.0)
    }
}

impl Transform {
    #[must_use]
    pub const fn shift(x: f64, y: f64) -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: x,
            d: 0.0,
            e: 1.0,
            f: y,
        }
    }

    /// GDSII order: mirror about the x axis, then scale, rotate, and finally shift.
    #[must_use]
    pub fn gds(mirror: bool, mag: f64, angle_deg: f64, x: f64, y: f64) -> Self {
        // Exact values for the usual quarter turns: `sin(180 degrees)` is not quite 0 in binary
        // floating point, and an error of one unit would show up in bounding boxes.
        let turn = angle_deg.rem_euclid(360.0);
        let (sin, cos) = if turn == 0.0 {
            (0.0, 1.0)
        } else if turn == 90.0 {
            (1.0, 0.0)
        } else if turn == 180.0 {
            (0.0, -1.0)
        } else if turn == 270.0 {
            (-1.0, 0.0)
        } else {
            turn.to_radians().sin_cos()
        };
        let m = if mirror { -1.0 } else { 1.0 };
        Self {
            a: mag * cos,
            b: -mag * sin * m,
            c: x,
            d: mag * sin,
            e: mag * cos * m,
            f: y,
        }
    }

    #[must_use]
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.b * y + self.c,
            self.d * x + self.e * y + self.f,
        )
    }

    /// The map that applies `inner` first and then `self`.
    #[must_use]
    pub fn then_inner(&self, inner: &Self) -> Self {
        let (c, f) = self.apply(inner.c, inner.f);
        Self {
            a: self.a * inner.a + self.b * inner.d,
            b: self.a * inner.b + self.b * inner.e,
            c,
            d: self.d * inner.a + self.e * inner.d,
            e: self.d * inner.b + self.e * inner.e,
            f,
        }
    }

    /// How much lengths grow.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.a.hypot(self.d)
    }
}

/// A regular grid of copies. The steps are in the parent's coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ArraySpec {
    pub cols: u32,
    pub rows: u32,
    pub col_step: (f64, f64),
    pub row_step: (f64, f64),
}

impl ArraySpec {
    #[must_use]
    pub const fn single() -> Self {
        Self {
            cols: 1,
            rows: 1,
            col_step: (0.0, 0.0),
            row_step: (0.0, 0.0),
        }
    }

    #[must_use]
    pub const fn count(&self) -> u64 {
        self.cols as u64 * self.rows as u64
    }

    /// The shift of copy `(col, row)`.
    #[must_use]
    pub fn offset(&self, col: u32, row: u32) -> (f64, f64) {
        let (c, r) = (f64::from(col), f64::from(row));
        (
            c * self.col_step.0 + r * self.row_step.0,
            c * self.col_step.1 + r * self.row_step.1,
        )
    }
}

/// One placement (or array of placements) of another cell.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CellRef {
    pub cell: String,
    /// Instance name; only Magic has one.
    pub name: Option<String>,
    pub transform: Transform,
    pub array: ArraySpec,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Cell {
    pub name: String,
    pub shapes: Vec<Shape>,
    pub refs: Vec<CellRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Layout {
    pub name: String,
    /// Size of one database unit in micrometres.
    pub dbu_um: f64,
    pub layers: Vec<Layer>,
    pub cells: Vec<Cell>,
    /// Problems that did not stop the reader, such as references to missing cells.
    pub warnings: Vec<String>,
    #[serde(skip)]
    pub(crate) layer_index: HashMap<Layer, LayerId>,
    #[serde(skip)]
    pub(crate) cell_index: HashMap<String, usize>,
}

/// Warnings kept per layout; a broken file can produce one per record.
const MAX_WARNINGS: usize = 200;

impl Layout {
    /// The id of `layer`, adding it on first use.
    pub(crate) fn intern_layer(&mut self, layer: Layer) -> LayerId {
        if let Some(id) = self.layer_index.get(&layer) {
            return *id;
        }
        let id = LayerId(u32::try_from(self.layers.len()).unwrap_or(u32::MAX));
        self.layers.push(layer.clone());
        self.layer_index.insert(layer, id);
        id
    }

    /// Add a cell. A second cell of the same name is merged into the first, as KLayout does.
    pub(crate) fn add_cell(&mut self, mut cell: Cell) {
        if let Some(existing) = self
            .cell_index
            .get(&cell.name)
            .and_then(|i| self.cells.get_mut(*i))
        {
            existing.shapes.append(&mut cell.shapes);
            existing.refs.append(&mut cell.refs);
            let name = cell.name;
            self.warn(format!("cell `{name}` is defined more than once; merged"));
            return;
        }
        self.cell_index.insert(cell.name.clone(), self.cells.len());
        self.cells.push(cell);
    }

    pub(crate) fn warn(&mut self, message: String) {
        if self.warnings.len() < MAX_WARNINGS {
            self.warnings.push(message);
        } else if self.warnings.len() == MAX_WARNINGS {
            self.warnings.push("further warnings left out".to_owned());
        }
    }

    #[must_use]
    pub fn cell_position(&self, name: &str) -> Option<usize> {
        self.cell_index.get(name).copied()
    }

    #[must_use]
    pub fn cell(&self, name: &str) -> Option<&Cell> {
        self.cell_position(name).and_then(|i| self.cells.get(i))
    }

    #[must_use]
    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.get(id.0 as usize)
    }

    /// Layers called `name`: `68/20`, a full name, or the name without its number.
    #[must_use]
    pub fn layer_ids(&self, name: &str) -> Vec<LayerId> {
        (0u32..)
            .zip(&self.layers)
            .filter(|(_, l)| {
                l.name == name
                    || l.name
                        .split_once(' ')
                        .is_some_and(|(number, plain)| number == name || plain == name)
            })
            .map(|(i, _)| LayerId(i))
            .collect()
    }

    /// Cells that no other cell refers to, in file order.
    #[must_use]
    pub fn top_cells(&self) -> Vec<&str> {
        let used: std::collections::HashSet<&str> = self
            .cells
            .iter()
            .flat_map(|c| {
                // A cell that refers to itself is still a top cell.
                c.refs
                    .iter()
                    .filter(|r| r.cell != c.name)
                    .map(|r| r.cell.as_str())
            })
            .collect();
        self.cells
            .iter()
            .map(|c| c.name.as_str())
            .filter(|n| !used.contains(n))
            .collect()
    }
}
