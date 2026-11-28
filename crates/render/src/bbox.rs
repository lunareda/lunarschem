// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Axis-aligned bounding boxes ([`BoundingBox`]), [`HasBounds`], and instance
//! coordinate transforms over [`ferroschem_core`] primitives.

use serde::{Deserialize, Serialize};

use ferroschem_core::{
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
/// FerroSchem return `Option<BoundingBox>` (`None` when a primitive or document has no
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
    /// Because FerroSchem rotations are quarter-turns (`0°`, `90°`, `180°`, `270°`),
    /// transforming the two opposite corners `min` and `max` and re-normalizing gives the
    /// exact transformed axis-aligned bounding box.
    #[must_use]
    pub const fn transform(&self, origin: Point, rot: Rotation, flip: bool) -> Option<Self> {
        let a = transform_symbol_point(self.min, origin, rot, flip);
        let b = transform_symbol_point(self.max, origin, rot, flip);
        Self::from_points(a, b)
    }
}

/// Transform a `local` symbol-space point into schematic world space for an instance at
/// `origin` with quarter-turn rotation `rot` and horizontal mirror `flip`.
///
/// Matches xschem's `ROTATION(rot, flip, 0, 0, x, y, rx, ry)` + translation by `(x0, y0)`:
/// horizontal flip (`x -> -x`) is applied first in symbol space, followed by clockwise
/// quarter-turn rotation in `+y`-down coordinates, and finally translation by `origin`.
#[must_use]
pub const fn transform_symbol_point(
    local: Point,
    origin: Point,
    rot: Rotation,
    flip: bool,
) -> Point {
    let fx = if flip { -local.x } else { local.x };
    let (rx, ry) = match rot {
        Rotation::Deg0 => (fx, local.y),
        Rotation::Deg90 => (-local.y, fx),
        Rotation::Deg180 => (-fx, -local.y),
        Rotation::Deg270 => (local.y, -fx),
    };
    Point::new(origin.x + rx, origin.y + ry)
}

/// Trait implemented by any [`ferroschem_core`] primitive or document whose 2D world-space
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

#[cfg(test)]
mod tests {
    use ferroschem_core::{LayerRole, PinDirection, Properties};

    use super::*;

    fn approx_eq(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn bounding_box_normalizes_corners_and_rejects_non_finite() -> Result<(), &'static str> {
        let bbox = BoundingBox::from_points(Point::new(30.0, -10.0), Point::new(-20.0, 40.0));
        assert_eq!(
            bbox,
            Some(BoundingBox {
                min: Point::new(-20.0, -10.0),
                max: Point::new(30.0, 40.0),
            })
        );
        let b = bbox.ok_or("expected finite bbox")?;
        assert!(approx_eq(b.width(), 50.0));
        assert!(approx_eq(b.height(), 50.0));
        assert_eq!(b.center(), Point::new(5.0, 15.0));

        assert!(BoundingBox::from_point(Point::new(f64::NAN, 0.0)).is_none());
        assert!(
            BoundingBox::from_points(Point::new(0.0, 0.0), Point::new(f64::INFINITY, 1.0))
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn bounding_box_union_pad_contains_and_intersects_behave_cleanly() -> Result<(), &'static str> {
        let a = BoundingBox::from_points(Point::new(0.0, 0.0), Point::new(10.0, 10.0));
        let b = BoundingBox::from_points(Point::new(20.0, -5.0), Point::new(30.0, 5.0));
        let union = BoundingBox::union_opt(a, b);
        assert_eq!(
            union,
            BoundingBox::from_points(Point::new(0.0, -5.0), Point::new(30.0, 10.0))
        );
        assert_eq!(BoundingBox::union_opt(a, None), a);
        assert_eq!(BoundingBox::union_opt(None, None), None);

        let ba = a.ok_or("expected box a")?;
        let bb = b.ok_or("expected box b")?;
        assert!(!ba.intersects(&bb));
        assert!(ba.pad(10.0).intersects(&bb));
        assert!(ba.contains(Point::new(10.0, 10.0)));
        assert!(!ba.contains(Point::new(10.1, 5.0)));
        assert_eq!(ba.pad(-5.0), ba);
        Ok(())
    }

    #[test]
    fn arc_bounds_covers_full_circles_partial_sweeps_and_negative_sweeps()
    -> Result<(), &'static str> {
        let full = Arc {
            layer: LayerRole::SymbolBody,
            center: Point::new(10.0, 20.0),
            radius: 15.0,
            start_angle: 0.0,
            arc_angle: 360.0,
            props: Properties::default(),
        };
        assert_eq!(
            full.bounds(),
            BoundingBox::from_points(Point::new(-5.0, 5.0), Point::new(25.0, 35.0))
        );

        // 45° to 135° passes through 90° (top extreme cy - r = -10.0 in +y-down coordinates).
        let top_cap = Arc {
            layer: LayerRole::SymbolBody,
            center: Point::new(0.0, 0.0),
            radius: 10.0,
            start_angle: 45.0,
            arc_angle: 90.0,
            props: Properties::default(),
        };
        let tb = top_cap.bounds().ok_or("expected finite arc bounds")?;
        let s45 = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
        assert!(approx_eq(tb.min.x, -s45));
        assert!(approx_eq(tb.max.x, s45));
        assert!(approx_eq(tb.min.y, -10.0));
        assert!(approx_eq(tb.max.y, -s45));

        // Negative sweep spanning 270° (bottom extreme cy + r = 10.0 in +y-down coordinates).
        let neg_sweep = Arc {
            layer: LayerRole::SymbolBody,
            center: Point::new(0.0, 0.0),
            radius: 10.0,
            start_angle: 315.0,
            arc_angle: -90.0,
            props: Properties::default(),
        };
        let nb = neg_sweep.bounds().ok_or("expected finite arc bounds")?;
        assert!(approx_eq(nb.min.x, -s45));
        assert!(approx_eq(nb.max.x, s45));
        assert!(approx_eq(nb.min.y, s45));
        assert!(approx_eq(nb.max.y, 10.0));
        Ok(())
    }

    #[test]
    fn polygon_rect_and_unresolved_instance_compute_expected_bounds() {
        let poly = Polygon {
            layer: LayerRole::SymbolBody,
            points: vec![
                Point::new(-10.0, 5.0),
                Point::new(15.0, -20.0),
                Point::new(0.0, 30.0),
            ],
            props: Properties::default(),
        };
        assert_eq!(
            poly.bounds(),
            BoundingBox::from_points(Point::new(-10.0, -20.0), Point::new(15.0, 30.0))
        );
        assert_eq!(
            Polygon {
                layer: LayerRole::SymbolBody,
                points: Vec::new(),
                props: Properties::default(),
            }
            .bounds(),
            None
        );

        let rect = Rect {
            layer: LayerRole::SymbolBody,
            a: Point::new(40.0, 10.0),
            b: Point::new(-5.0, -15.0),
            props: Properties::default(),
        };
        assert_eq!(
            rect.bounds(),
            BoundingBox::from_points(Point::new(-5.0, -15.0), Point::new(40.0, 10.0))
        );

        let unresolved_inst = Instance {
            symbol: "devices/res.sym".to_owned(),
            pos: Point::new(80.0, -40.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::default(),
            embedded_symbol: None,
        };
        assert_eq!(
            unresolved_inst.bounds(),
            BoundingBox::from_point(Point::new(80.0, -40.0))
        );
    }

    #[test]
    fn transform_symbol_point_matches_xschem_rotation_and_flip_conventions() {
        let local = Point::new(10.0, 20.0);
        let origin = Point::new(100.0, 200.0);

        assert_eq!(
            transform_symbol_point(local, origin, Rotation::Deg0, false),
            Point::new(110.0, 220.0)
        );
        assert_eq!(
            transform_symbol_point(local, origin, Rotation::Deg90, false),
            Point::new(80.0, 210.0)
        );
        assert_eq!(
            transform_symbol_point(local, origin, Rotation::Deg180, false),
            Point::new(90.0, 180.0)
        );
        assert_eq!(
            transform_symbol_point(local, origin, Rotation::Deg270, false),
            Point::new(120.0, 190.0)
        );
        assert_eq!(
            transform_symbol_point(local, origin, Rotation::Deg0, true),
            Point::new(90.0, 220.0)
        );
        assert_eq!(
            transform_symbol_point(local, origin, Rotation::Deg90, true),
            Point::new(80.0, 190.0)
        );
    }

    #[test]
    fn symbol_instance_schematic_and_document_compute_expected_bounds() {
        assert_eq!(Schematic::default().bounds(), None);
        assert_eq!(Symbol::default().bounds(), None);

        let mut sym = Symbol::default();
        sym.pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
        sym.pins
            .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0)));
        sym.graphics.lines.push(Line {
            layer: LayerRole::SymbolBody,
            a: Point::new(-5.0, -15.0),
            b: Point::new(5.0, 15.0),
            props: Properties::default(),
        });
        sym.graphics.texts.push(Text {
            text: "@name".to_owned(),
            pos: Point::new(25.0, -10.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::default(),
        });

        // Body bounds omit text templates when pins/shapes exist (pins extend ±2.5 horizontally,
        // lines extend ±5.0 horizontally and pins reach -32.5..=32.5 vertically).
        assert_eq!(
            symbol_body_bounds(&sym),
            BoundingBox::from_points(Point::new(-5.0, -32.5), Point::new(5.0, 32.5))
        );
        // Full Symbol::bounds includes text anchor at x=25.0.
        assert_eq!(
            sym.bounds(),
            BoundingBox::from_points(Point::new(-5.0, -32.5), Point::new(25.0, 32.5))
        );

        let mut sch = Schematic::default();
        sch.wires.push(Wire {
            a: Point::new(100.0, 0.0),
            b: Point::new(200.0, 0.0),
            props: Properties::default(),
        });
        sch.instances.push(Instance {
            symbol: "res.sym".to_owned(),
            pos: Point::new(150.0, 100.0),
            rot: Rotation::Deg90,
            flip: false,
            props: Properties::default(),
            embedded_symbol: Some(sym),
        });

        // Rotated 90°: local y (-32.5..=32.5) maps to -ry -> x = 150 + (-32.5..=32.5) = 117.5..=182.5,
        // local x (-5..=5) maps to y = 100 + (-5..=5) = 95..=105. Combined with wire (100..=200, 0):
        let doc = Document::Schematic(sch);
        assert_eq!(
            doc.bounds(),
            BoundingBox::from_points(Point::new(100.0, 0.0), Point::new(200.0, 105.0))
        );

        // Text-only symbol falls back to text anchor positions in `symbol_body_bounds`.
        let mut text_only = Symbol::default();
        text_only.graphics.texts.push(Text {
            text: "NOTE".to_owned(),
            pos: Point::new(12.0, -8.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::default(),
        });
        assert_eq!(
            symbol_body_bounds(&text_only),
            BoundingBox::from_point(Point::new(12.0, -8.0))
        );

        // Flipped + 270°-rotated instance transform on an asymmetric symbol box.
        let mut asym = Symbol::default();
        asym.graphics.rects.push(Rect {
            layer: LayerRole::SymbolBody,
            a: Point::new(0.0, 0.0),
            b: Point::new(10.0, 20.0),
            props: Properties::default(),
        });
        let inst_flipped = Instance {
            symbol: "asym.sym".to_owned(),
            pos: Point::new(100.0, 50.0),
            rot: Rotation::Deg270,
            flip: true,
            props: Properties::default(),
            embedded_symbol: Some(asym),
        };
        // flip: x in [0,10] -> [-10,0], y in [0,20]; rot 270: (y, -fx) -> x_local in [0,20], y_local in [0,10].
        assert_eq!(
            inst_flipped.bounds(),
            BoundingBox::from_points(Point::new(100.0, 50.0), Point::new(120.0, 60.0))
        );
    }
}
