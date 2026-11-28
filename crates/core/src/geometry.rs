// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! 2D geometry primitives (`Point`, `Rotation`) and symbol point transforms in schematic
//! user coordinates.

use serde::{Deserialize, Serialize};

/// A 2D point or size vector in schematic user coordinates (`f64`).
///
/// Convention: `+x` points right and `+y` points **down** (matching xschem and KiCad
/// schematic canvas coordinates).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Return `true` when both coordinates are finite (`!NaN` and `!±inf`).
    #[must_use]
    pub const fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    /// Snap this point to the nearest grid multiple of `step`, normalizing `-0.0` to `0.0`.
    ///
    /// Returns `None` if either coordinate or `step` is non-finite, or if `step <= 0.0`.
    #[must_use]
    pub fn snap_to_grid(self, step: f64) -> Option<Self> {
        if !self.is_finite() || !step.is_finite() || step <= 0.0 {
            return None;
        }
        let x = snap_axis(self.x, step)?;
        let y = snap_axis(self.y, step)?;
        Some(Self::new(x, y))
    }
}

fn snap_axis(value: f64, step: f64) -> Option<f64> {
    let snapped = (value / step).round() * step;
    if !snapped.is_finite() {
        return None;
    }
    Some(if snapped == 0.0 { 0.0 } else { snapped })
}

/// Quarter-turn rotation (`0`, `1`, `2`, `3`, corresponding to 0°, 90°, 180°, 270°).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Rotation {
    #[default]
    Deg0 = 0,
    Deg90 = 1,
    Deg180 = 2,
    Deg270 = 3,
}

impl Rotation {
    /// Convert a quarter-turn integer (`0..=3`) into a [`Rotation`].
    #[must_use]
    pub const fn from_quarter_turns(turns: u16) -> Option<Self> {
        match turns {
            0 => Some(Self::Deg0),
            1 => Some(Self::Deg90),
            2 => Some(Self::Deg180),
            3 => Some(Self::Deg270),
            _ => None,
        }
    }

    /// Return the integer quarter-turn code (`0..=3`).
    #[must_use]
    pub const fn quarter_turns(self) -> u16 {
        match self {
            Self::Deg0 => 0,
            Self::Deg90 => 1,
            Self::Deg180 => 2,
            Self::Deg270 => 3,
        }
    }

    /// Return the angle in degrees (`0`, `90`, `180`, or `270`).
    #[must_use]
    pub const fn degrees(self) -> u16 {
        self.quarter_turns() * 90
    }

    /// Rotate by `delta` quarter-turns (positive clockwise, negative counter-clockwise).
    #[must_use]
    pub const fn rotate_quarter_turns(self, delta: i32) -> Self {
        let idx = (self.quarter_turns() as i32)
            .wrapping_add(delta)
            .rem_euclid(4);
        match idx {
            0 => Self::Deg0,
            1 => Self::Deg90,
            2 => Self::Deg180,
            _ => Self::Deg270,
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_converts_valid_quarter_turns_and_rejects_invalid() {
        assert_eq!(Rotation::from_quarter_turns(0), Some(Rotation::Deg0));
        assert_eq!(Rotation::from_quarter_turns(1), Some(Rotation::Deg90));
        assert_eq!(Rotation::from_quarter_turns(2), Some(Rotation::Deg180));
        assert_eq!(Rotation::from_quarter_turns(3), Some(Rotation::Deg270));
        assert_eq!(Rotation::from_quarter_turns(4), None);
        assert_eq!(Rotation::Deg270.degrees(), 270);
    }

    #[test]
    fn point_is_finite_rejects_nan_and_infinity() {
        assert!(Point::new(0.0, -42.5).is_finite());
        assert!(!Point::new(f64::NAN, 0.0).is_finite());
        assert!(!Point::new(0.0, f64::INFINITY).is_finite());
        assert!(!Point::new(f64::NEG_INFINITY, 1.0).is_finite());
    }

    #[test]
    fn point_snap_to_grid_snaps_cleanly_and_rejects_hostile_inputs() {
        let snapped = Point::new(29.0, -31.0).snap_to_grid(20.0);
        assert_eq!(snapped, Some(Point::new(20.0, -40.0)));

        // -0.0 must normalize to positive +0.0 so bit equality / JSON output stay clean.
        let zero = Point::new(-1.0, -0.0).snap_to_grid(20.0);
        assert_eq!(zero, Some(Point::new(0.0, 0.0)));
        if let Some(p) = zero {
            assert!(!p.x.is_sign_negative());
            assert!(!p.y.is_sign_negative());
        }

        assert_eq!(Point::new(10.0, 10.0).snap_to_grid(0.0), None);
        assert_eq!(Point::new(10.0, 10.0).snap_to_grid(-20.0), None);
        assert_eq!(Point::new(10.0, 10.0).snap_to_grid(f64::NAN), None);
        assert_eq!(Point::new(f64::INFINITY, 10.0).snap_to_grid(20.0), None);
    }

    #[test]
    fn rotation_quarter_turn_wrapping_handles_negative_and_extreme_deltas() {
        assert_eq!(Rotation::Deg0.rotate_quarter_turns(1), Rotation::Deg90);
        assert_eq!(Rotation::Deg0.rotate_quarter_turns(-1), Rotation::Deg270);
        assert_eq!(Rotation::Deg180.rotate_quarter_turns(3), Rotation::Deg90);
        assert_eq!(Rotation::Deg90.rotate_quarter_turns(4), Rotation::Deg90);
        assert_eq!(
            Rotation::Deg270.rotate_quarter_turns(i32::MAX),
            Rotation::Deg180
        );
        assert_eq!(
            Rotation::Deg0.rotate_quarter_turns(i32::MIN),
            Rotation::Deg0
        );
    }

    #[test]
    fn transform_symbol_point_matches_all_d4_orientations() {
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
        assert_eq!(
            transform_symbol_point(local, origin, Rotation::Deg180, true),
            Point::new(110.0, 180.0)
        );
        assert_eq!(
            transform_symbol_point(local, origin, Rotation::Deg270, true),
            Point::new(120.0, 210.0)
        );
    }
}
