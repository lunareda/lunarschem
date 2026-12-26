// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 LunarSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Hierarchical 2D orientation/mirror transforms ([`Transform2d`]) and bounded
//! [`TransformStack`] matching xschem's dihedral `D4` composition rules.

use serde::{Deserialize, Serialize};

use lunarschem_core::{Point, Rotation};

use crate::bbox::{BoundingBox, transform_symbol_point};

/// Maximum hierarchical nesting depth allowed in [`TransformStack`] (matches `ParseLimits`).
pub const MAX_TRANSFORM_DEPTH: usize = 32;

/// Rigid 2D placement transform: horizontal mirror (`flip`), quarter-turn `rot`, and
/// translation (`origin`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Transform2d {
    pub origin: Point,
    pub rot: Rotation,
    pub flip: bool,
}

impl Transform2d {
    /// Identity transform at `(0, 0)` with `0°` rotation and no flip.
    #[must_use]
    pub const fn identity() -> Self {
        Self {
            origin: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
        }
    }

    /// Construct a placement transform from `(origin, rot, flip)`.
    #[must_use]
    pub const fn new(origin: Point, rot: Rotation, flip: bool) -> Self {
        Self { origin, rot, flip }
    }

    /// Transform a local point into the parent coordinate frame.
    #[must_use]
    pub const fn apply_point(self, local: Point) -> Point {
        transform_symbol_point(local, self.origin, self.rot, self.flip)
    }

    /// Compose `self` (parent transform) with `child` (local transform) such that
    /// `self.compose(child).apply_point(p) == self.apply_point(child.apply_point(p))`.
    ///
    /// Matches xschem's hierarchical LCC composition in `src/save.c`.
    #[must_use]
    pub const fn compose(self, child: Self) -> Self {
        let origin = self.apply_point(child.origin);
        let child_turns = child.rot.quarter_turns();
        let mapped_child = if self.flip {
            (4 - child_turns) & 3
        } else {
            child_turns
        };
        let rot = match Rotation::from_quarter_turns((mapped_child + self.rot.quarter_turns()) & 3)
        {
            Some(r) => r,
            None => Rotation::Deg0,
        };
        Self {
            origin,
            rot,
            flip: self.flip ^ child.flip,
        }
    }

    /// Transform an axis-aligned [`BoundingBox`] through this placement.
    #[must_use]
    pub const fn apply_bounds(self, bbox: BoundingBox) -> Option<BoundingBox> {
        bbox.transform(self.origin, self.rot, self.flip)
    }

    /// Transform a circular arc's `start_angle` (degrees) through `(self.rot, self.flip)`.
    #[must_use]
    pub fn apply_arc_start_angle(self, start_deg: f64, sweep_deg: f64) -> f64 {
        let turns = f64::from(self.rot.quarter_turns());
        let angle = if self.flip {
            270.0 * turns + 180.0 - sweep_deg - start_deg
        } else {
            start_deg + turns * 270.0
        };
        angle.rem_euclid(360.0)
    }

    /// Combine a symbol text's local `(text_rot, text_flip)` with this placement transform.
    #[must_use]
    pub const fn apply_text_orient(self, text_rot: Rotation, text_flip: bool) -> (Rotation, bool) {
        let inst_turns = self.rot.quarter_turns();
        let txt_turns = text_rot.quarter_turns();
        let extra = if self.flip && (txt_turns & 1) == 1 {
            inst_turns + 2
        } else {
            inst_turns
        };
        let combined_rot = match Rotation::from_quarter_turns((txt_turns + extra) & 3) {
            Some(r) => r,
            None => Rotation::Deg0,
        };
        (combined_rot, self.flip ^ text_flip)
    }
}

/// Bounded hierarchical matrix/transform stack for nested schematic or symbol expansion.
#[derive(Debug, Clone, PartialEq)]
pub struct TransformStack {
    stack: Vec<Transform2d>,
}

impl Default for TransformStack {
    fn default() -> Self {
        Self::new()
    }
}

impl TransformStack {
    /// Create a stack seeded with [`Transform2d::identity()`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            stack: vec![Transform2d::identity()],
        }
    }

    /// Return the active composed transform at the top of the stack.
    #[must_use]
    pub fn current(&self) -> Transform2d {
        self.stack
            .last()
            .copied()
            .unwrap_or_else(Transform2d::identity)
    }

    /// Number of pushed child transforms currently active (`0` at root).
    #[must_use]
    pub fn depth(&self) -> usize {
        self.stack.len().saturating_sub(1)
    }

    /// Compose and push a child transform; returns `false` if [`MAX_TRANSFORM_DEPTH`] is reached.
    pub fn push(&mut self, local: Transform2d) -> bool {
        if self.depth() >= MAX_TRANSFORM_DEPTH {
            return false;
        }
        let next = self.current().compose(local);
        self.stack.push(next);
        true
    }

    /// Pop the most recently pushed transform (never pops the root identity element).
    pub fn pop(&mut self) -> Option<Transform2d> {
        if self.stack.len() <= 1 {
            return None;
        }
        self.stack.pop()
    }
}
