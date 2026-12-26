// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 LunarSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Axis-aligned bounding boxes ([`BoundingBox`]), [`HasBounds`], and instance
//! coordinate transforms over [`lunarschem_core`] primitives.

use serde::{Deserialize, Serialize};

use lunarschem_core::{
    Arc, Document, Graphics, Instance, Line, Pin, Point, Polygon, Rect, Rotation, Schematic,
    Symbol, Text, Wire,
};

#[inline]
const fn is_finite_point(pt: Point) -> bool {
    pt.x.is_finite() && pt.y.is_finite()
}

/// Non-empty, finite, axis-aligned 2D bounding box (`min.x <= max.x`, `min.y <= max.y`).
///
/// Instead of using a magic sentinel like `(0, 0, 0, 0)` for empty shapes, functions in
/// LunarSchem return `Option<BoundingBox>` (`None` when a primitive or document has no
/// finite geometry). That prevents `(0, 0)` from accidentally stretching off-origin
/// circuits toward the origin.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoundingBox {
    pub min: Point,
    pub max: Point,
}

impl BoundingBox {
    /// Construct a zero-area bounding box enclosing a single finite [`Point`].
    #[must_use]
    pub const fn from_point(pt: Point) -> Option<Self> {
        if is_finite_point(pt) {
            Some(Self { min: pt, max: pt })
        } else {
            None
        }
    }

    /// Construct a normalized bounding box enclosing points `a` and `b`.
    ///
    /// Returns `None` if any coordinate is non-finite (`NaN` or `±inf`).
    #[must_use]
    pub const fn from_points(a: Point, b: Point) -> Option<Self> {
        if !is_finite_point(a) || !is_finite_point(b) {
            return None;
        }
        Some(Self {
            min: Point::new(a.x.min(b.x), a.y.min(b.y)),
            max: Point::new(a.x.max(b.x), a.y.max(b.y)),
        })
    }

    /// Construct a bounding box from an iterator of [`Point`]s, ignoring non-finite points.
    ///
    /// Returns `None` if the iterator yields no finite points.
    #[must_use]
    pub fn from_points_iter(points: impl IntoIterator<Item = Point>) -> Option<Self> {
        let mut acc: Option<Self> = None;
        for pt in points {
            if !is_finite_point(pt) {
                continue;
            }
            match &mut acc {
                Some(bbox) => bbox.include_point(pt),
                None => acc = Some(Self { min: pt, max: pt }),
            }
        }
        acc
    }

    /// Expand this box in place to enclose `pt` (ignored if `pt` has non-finite coordinates).
    pub fn include_point(&mut self, pt: Point) {
        if !is_finite_point(pt) {
            return;
        }
        self.min.x = self.min.x.min(pt.x);
        self.min.y = self.min.y.min(pt.y);
        self.max.x = self.max.x.max(pt.x);
        self.max.y = self.max.y.max(pt.y);
    }

    /// Return the smallest [`BoundingBox`] enclosing both `self` and `other`.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self {
            min: Point::new(self.min.x.min(other.min.x), self.min.y.min(other.min.y)),
            max: Point::new(self.max.x.max(other.max.x), self.max.y.max(other.max.y)),
        }
    }

    /// Combine two optional bounding boxes (`None` acts as the identity element).
    #[must_use]
    pub const fn union_opt(a: Option<Self>, b: Option<Self>) -> Option<Self> {
        match (a, b) {
            (Some(lhs), Some(rhs)) => Some(lhs.union(rhs)),
            (Some(lhs), None) => Some(lhs),
            (None, Some(rhs)) => Some(rhs),
            (None, None) => None,
        }
    }

    /// Horizontal extent (`max.x - min.x`), always `>= 0.0`.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.max.x - self.min.x
    }

    /// Vertical extent (`max.y - min.y`), always `>= 0.0`.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.max.y - self.min.y
    }

    /// Geometric midpoint of the bounding box.
    #[must_use]
    pub fn center(&self) -> Point {
        Point::new(
            self.min.x + self.width() * 0.5,
            self.min.y + self.height() * 0.5,
        )
    }

    /// Return a copy expanded outward on all four sides by `margin` (if finite and `> 0.0`).
    #[must_use]
    pub fn pad(&self, margin: f64) -> Self {
        if !margin.is_finite() || margin <= 0.0 {
            return *self;
        }
        Self {
            min: Point::new(self.min.x - margin, self.min.y - margin),
            max: Point::new(self.max.x + margin, self.max.y + margin),
        }
    }

    /// Return `true` if `pt` lies inside or on the boundary of this bounding box.
    #[must_use]
    pub fn contains(&self, pt: Point) -> bool {
        pt.x >= self.min.x && pt.x <= self.max.x && pt.y >= self.min.y && pt.y <= self.max.y
    }

    /// Return `true` if `self` and `other` overlap or touch on any edge/corner.
    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
    }

    /// Transform this axis-aligned box by a placed symbol's `(origin, rot, flip)`.
    ///
    /// Because LunarSchem rotations are quarter-turns (`0°`, `90°`, `180°`, `270°`),
    /// transforming the two opposite corners `min` and `max` and re-normalizing gives the
    /// exact transformed axis-aligned bounding box.
    #[must_use]
    pub const fn transform(&self, origin: Point, rot: Rotation, flip: bool) -> Option<Self> {
        let a = transform_symbol_point(self.min, origin, rot, flip);
        let b = transform_symbol_point(self.max, origin, rot, flip);
        Self::from_points(a, b)
    }
}

pub use lunarschem_core::transform_symbol_point;

/// Trait implemented by any [`lunarschem_core`] primitive or document whose 2D world-space
/// bounding box can be computed.
pub trait HasBounds {
    /// Compute the tight axis-aligned bounding box in world coordinates, or `None` if empty.
    #[must_use]
    fn bounds(&self) -> Option<BoundingBox>;
}

impl HasBounds for Point {
    fn bounds(&self) -> Option<BoundingBox> {
        BoundingBox::from_point(*self)
    }
}

impl HasBounds for Line {
    fn bounds(&self) -> Option<BoundingBox> {
        BoundingBox::from_points(self.a, self.b)
    }
}

impl HasBounds for Rect {
    fn bounds(&self) -> Option<BoundingBox> {
        BoundingBox::from_points(self.a, self.b)
    }
}

impl HasBounds for Arc {
    /// Exact bounding box of a circular arc (adapted from xschem's `arc_bbox` in `draw.c`).
    ///
    /// Angles follow xschem's `+y`-down canvas convention where `0°` points right `(+x)` and
    /// `90°` points up `(-y)`, so `(x, y) = (cx + r cos θ, cy - r sin θ)`.
    fn bounds(&self) -> Option<BoundingBox> {
        if !is_finite_point(self.center)
            || !self.radius.is_finite()
            || self.radius < 0.0
            || !self.start_angle.is_finite()
            || !self.arc_angle.is_finite()
        {
            return None;
        }
        let cx = self.center.x;
        let cy = self.center.y;
        let r = self.radius;

        if self.arc_angle.abs() >= 360.0 {
            return BoundingBox::from_points(
                Point::new(cx - r, cy - r),
                Point::new(cx + r, cy + r),
            );
        }

        let (start_deg, sweep_deg) = if self.arc_angle < 0.0 {
            (self.start_angle + self.arc_angle, -self.arc_angle)
        } else {
            (self.start_angle, self.arc_angle)
        };
        let start_norm = start_deg.rem_euclid(360.0);
        let end_norm = start_norm + sweep_deg;

        let point_at_deg = |deg: f64| {
            let rad = deg.to_radians();
            Point::new(cx + r * rad.cos(), cy - r * rad.sin())
        };

        let mut bbox = BoundingBox::from_points(point_at_deg(start_norm), point_at_deg(end_norm))?;

        // Check the 8 fixed cardinal directions in [0, 720) in O(1) time without unbounded loops.
        const CARDINALS: [(f64, f64, f64); 8] = [
            (0.0, 1.0, 0.0),
            (90.0, 0.0, -1.0),
            (180.0, -1.0, 0.0),
            (270.0, 0.0, 1.0),
            (360.0, 1.0, 0.0),
            (450.0, 0.0, -1.0),
            (540.0, -1.0, 0.0),
            (630.0, 0.0, 1.0),
        ];
        for &(deg, dx, dy) in &CARDINALS {
            if deg >= start_norm && deg <= end_norm {
                bbox.include_point(Point::new(cx + r * dx, cy + r * dy));
            }
        }
        Some(bbox)
    }
}

impl HasBounds for Polygon {
    fn bounds(&self) -> Option<BoundingBox> {
        BoundingBox::from_points_iter(self.points.iter().copied())
    }
}

impl HasBounds for Text {
    fn bounds(&self) -> Option<BoundingBox> {
        BoundingBox::from_point(self.pos)
    }
}

impl HasBounds for Pin {
    fn bounds(&self) -> Option<BoundingBox> {
        let (min, max) = Pin::bounds(self);
        BoundingBox::from_points(min, max)
    }
}

impl HasBounds for Wire {
    fn bounds(&self) -> Option<BoundingBox> {
        BoundingBox::from_points(self.a, self.b)
    }
}

fn union_slice<T: HasBounds>(items: &[T]) -> Option<BoundingBox> {
    items
        .iter()
        .fold(None, |acc, item| BoundingBox::union_opt(acc, item.bounds()))
}

impl HasBounds for Graphics {
    fn bounds(&self) -> Option<BoundingBox> {
        let mut acc = union_slice(&self.lines);
        acc = BoundingBox::union_opt(acc, union_slice(&self.rects));
        acc = BoundingBox::union_opt(acc, union_slice(&self.arcs));
        acc = BoundingBox::union_opt(acc, union_slice(&self.polygons));
        BoundingBox::union_opt(acc, union_slice(&self.texts))
    }
}

/// Compute the structural bounding box of a [`Symbol`]'s pins and body shapes (`lines`,
/// `rects`, `arcs`, `polygons`), matching xschem's `calc_symbol_bbox` by excluding
/// unexpanded `@prop` template texts unless the symbol contains only text.
#[must_use]
pub fn symbol_body_bounds(sym: &Symbol) -> Option<BoundingBox> {
    let mut acc = union_slice(&sym.pins);
    acc = BoundingBox::union_opt(acc, union_slice(&sym.graphics.lines));
    acc = BoundingBox::union_opt(acc, union_slice(&sym.graphics.rects));
    acc = BoundingBox::union_opt(acc, union_slice(&sym.graphics.arcs));
    acc = BoundingBox::union_opt(acc, union_slice(&sym.graphics.polygons));
    if acc.is_some() {
        acc
    } else {
        union_slice(&sym.graphics.texts)
    }
}

impl HasBounds for Symbol {
    fn bounds(&self) -> Option<BoundingBox> {
        BoundingBox::union_opt(symbol_body_bounds(self), union_slice(&self.graphics.texts))
    }
}

impl HasBounds for Instance {
    /// Bounding box of a placed [`Instance`].
    ///
    /// Includes the instance origin (`pos`) and, if an `embedded_symbol` is present, its
    /// transformed body bounds. External symbol references without embedded symbols are
    /// resolved in Phase 3 via a symbol library table.
    fn bounds(&self) -> Option<BoundingBox> {
        let origin_box = BoundingBox::from_point(self.pos)?;
        let Some(sym) = &self.embedded_symbol else {
            return Some(origin_box);
        };
        let sym_box = symbol_body_bounds(sym).or_else(|| sym.bounds());
        let transformed = sym_box.and_then(|b| b.transform(self.pos, self.rot, self.flip));
        BoundingBox::union_opt(Some(origin_box), transformed)
    }
}

impl HasBounds for Schematic {
    fn bounds(&self) -> Option<BoundingBox> {
        let mut acc = union_slice(&self.wires);
        acc = BoundingBox::union_opt(acc, union_slice(&self.instances));
        BoundingBox::union_opt(acc, self.graphics.bounds())
    }
}

impl HasBounds for Document {
    fn bounds(&self) -> Option<BoundingBox> {
        match self {
            Self::Schematic(sch) => sch.bounds(),
            Self::Symbol(sym) => sym.bounds(),
        }
    }
}
