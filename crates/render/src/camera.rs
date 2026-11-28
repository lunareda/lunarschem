// SPDX-License-Identifier: GPL-3.0-or-later
//! Framework-agnostic 2D viewport camera ([`Camera2d`]), [`ViewportRect`], and
//! coordinate conversions (`world ↔ screen`).

use serde::{Deserialize, Serialize};

use ferroschem_core::Point;

use crate::bbox::BoundingBox;

/// Minimum allowed camera zoom factor (`screen_pixels / world_unit`).
pub const MIN_ZOOM: f64 = 0.005;

/// Maximum allowed camera zoom factor (`screen_pixels / world_unit`).
pub const MAX_ZOOM: f64 = 10_000.0;

/// Fallback world span used when framing a degenerate zero-area [`BoundingBox`].
pub const DEFAULT_FALLBACK_SPAN: f64 = 100.0;

/// Screen-space vertical axis convention relative to world coordinates.
///
/// FerroSchem world coordinates (like xschem, SVG, and egui) have `+y` pointing **down**,
/// so [`YAxisDirection::Down`] is the default. [`YAxisDirection::Up`] supports inverted
/// Cartesian outputs without changing any world data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum YAxisDirection {
    /// World `+y` maps to screen `+y` (downward, matching xschem and egui).
    #[default]
    Down,
    /// World `+y` maps to screen `-y` (upward, Cartesian Y-up).
    Up,
}

impl YAxisDirection {
    /// Multiplier applied to world `y` when converting into screen `y`.
    #[must_use]
    pub const fn sign(self) -> f64 {
        match self {
            Self::Down => 1.0,
            Self::Up => -1.0,
        }
    }
}

/// Non-empty rectangular viewport region in screen-pixel coordinates.
///
/// Used to frame designs inside the **unoccluded** canvas rectangle between floating UI
/// cards (`Browser`, `Inspector`, ribbon, and bottom bar) as specified in ADR 0004.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl ViewportRect {
    /// Construct a validated [`ViewportRect`], returning `None` if any value is non-finite
    /// or `width <= 0.0 || height <= 0.0`.
    #[must_use]
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Option<Self> {
        if !x.is_finite()
            || !y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
        {
            return None;
        }
        Some(Self {
            x,
            y,
            width,
            height,
        })
    }

    /// Construct a [`ViewportRect`] anchored at `(0, 0)` with the given dimensions.
    #[must_use]
    pub fn from_size(width: f64, height: f64) -> Option<Self> {
        Self::new(0.0, 0.0, width, height)
    }

    /// Top-left corner `(x, y)` in screen pixels.
    #[must_use]
    pub const fn min(&self) -> Point {
        Point::new(self.x, self.y)
    }

    /// Bottom-right corner `(x + width, y + height)` in screen pixels.
    #[must_use]
    pub fn max(&self) -> Point {
        Point::new(self.x + self.width, self.y + self.height)
    }

    /// Center point of the viewport rectangle in screen pixels.
    #[must_use]
    pub fn center(&self) -> Point {
        Point::new(self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    /// Return `true` if `screen_pt` falls inside or on the edges of this viewport.
    #[must_use]
    pub fn contains(&self, screen_pt: Point) -> bool {
        screen_pt.x >= self.x
            && screen_pt.x <= self.x + self.width
            && screen_pt.y >= self.y
            && screen_pt.y <= self.y + self.height
    }
}

/// 2D affine camera mapping between schematic world space and screen-pixel coordinates.
///
/// Forward transform:
/// `screen.x = offset.x + world.x * zoom`
/// `screen.y = offset.y + world.y * y_axis.sign() * zoom`
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera2d {
    /// Screen-pixel coordinates where the world origin `(0, 0)` appears.
    pub offset: Point,
    /// Scale factor in screen pixels per world unit, clamped to `[MIN_ZOOM, MAX_ZOOM]`.
    pub zoom: f64,
    /// Vertical axis orientation between world and screen space.
    pub y_axis: YAxisDirection,
}

impl Default for Camera2d {
    fn default() -> Self {
        Self {
            offset: Point::new(0.0, 0.0),
            zoom: 1.0,
            y_axis: YAxisDirection::Down,
        }
    }
}

impl Camera2d {
    /// Create a [`Camera2d`], sanitizing non-finite offsets to `0.0` and clamping `zoom`
    /// to `[MIN_ZOOM, MAX_ZOOM]`.
    #[must_use]
    pub fn new(offset: Point, zoom: f64, y_axis: YAxisDirection) -> Self {
        let safe_offset = Point::new(
            if offset.x.is_finite() { offset.x } else { 0.0 },
            if offset.y.is_finite() { offset.y } else { 0.0 },
        );
        let safe_zoom = if zoom.is_finite() {
            zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            1.0
        };
        Self {
            offset: safe_offset,
            zoom: safe_zoom,
            y_axis,
        }
    }

    /// Builder-style helper to set [`YAxisDirection`].
    #[must_use]
    pub const fn with_y_axis(mut self, y_axis: YAxisDirection) -> Self {
        self.y_axis = y_axis;
        self
    }

    #[inline]
    fn effective_zoom(&self) -> f64 {
        if self.zoom.is_finite() && self.zoom > 0.0 {
            self.zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            1.0
        }
    }

    /// Update `zoom`, clamping finite inputs to `[MIN_ZOOM, MAX_ZOOM]`.
    pub fn set_zoom(&mut self, zoom: f64) {
        if zoom.is_finite() {
            self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        }
    }

    /// Convert a `world` coordinate to screen pixels.
    #[must_use]
    pub fn world_to_screen(&self, world: Point) -> Point {
        let z = self.effective_zoom();
        Point::new(
            self.offset.x + world.x * z,
            self.offset.y + world.y * self.y_axis.sign() * z,
        )
    }

    /// Convert a `screen`-pixel coordinate back into world space.
    #[must_use]
    pub fn screen_to_world(&self, screen: Point) -> Point {
        let z = self.effective_zoom();
        Point::new(
            (screen.x - self.offset.x) / z,
            (screen.y - self.offset.y) / (self.y_axis.sign() * z),
        )
    }

    /// Project a world-space [`BoundingBox`] into normalized screen-space bounds.
    #[must_use]
    pub fn world_to_screen_bounds(&self, bounds: &BoundingBox) -> Option<BoundingBox> {
        BoundingBox::from_points(
            self.world_to_screen(bounds.min),
            self.world_to_screen(bounds.max),
        )
    }

    /// Return the visible world-space rectangle covered by `viewport`.
    #[must_use]
    pub fn visible_world_bounds(&self, viewport: ViewportRect) -> Option<BoundingBox> {
        BoundingBox::from_points(
            self.screen_to_world(viewport.min()),
            self.screen_to_world(viewport.max()),
        )
    }

    /// Pan the canvas by `delta_screen` screen pixels (adds `delta_screen` to `offset`).
    pub fn pan_by_screen(&mut self, delta_screen: Point) {
        if !delta_screen.x.is_finite() || !delta_screen.y.is_finite() {
            return;
        }
        self.offset.x += delta_screen.x;
        self.offset.y += delta_screen.y;
    }

    /// Shift the camera viewport by `delta_world` in world coordinates (i.e. `world_center`
    /// moves by `+delta_world`).
    pub fn pan_by_world(&mut self, delta_world: Point) {
        if !delta_world.x.is_finite() || !delta_world.y.is_finite() {
            return;
        }
        let z = self.effective_zoom();
        self.offset.x -= delta_world.x * z;
        self.offset.y -= delta_world.y * self.y_axis.sign() * z;
    }

    /// Position the camera so `world_center` appears at the center of `viewport`.
    pub fn center_on(&mut self, world_center: Point, viewport: ViewportRect) {
        if !world_center.x.is_finite() || !world_center.y.is_finite() {
            return;
        }
        let z = self.effective_zoom();
        let vp_center = viewport.center();
        self.offset.x = vp_center.x - world_center.x * z;
        self.offset.y = vp_center.y - world_center.y * self.y_axis.sign() * z;
    }

    /// Return the world point currently at the center of `viewport`.
    #[must_use]
    pub fn world_center(&self, viewport: ViewportRect) -> Point {
        self.screen_to_world(viewport.center())
    }

    /// Multiply `zoom` by `factor` while keeping `anchor_screen` pinned to the exact same
    /// world coordinate.
    pub fn zoom_at_screen_point(&mut self, factor: f64, anchor_screen: Point) {
        if !factor.is_finite()
            || factor <= 0.0
            || !anchor_screen.x.is_finite()
            || !anchor_screen.y.is_finite()
        {
            return;
        }
        let world_anchor = self.screen_to_world(anchor_screen);
        let new_zoom = (self.effective_zoom() * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.zoom = new_zoom;
        self.offset.x = anchor_screen.x - world_anchor.x * new_zoom;
        self.offset.y = anchor_screen.y - world_anchor.y * self.y_axis.sign() * new_zoom;
    }

    /// Frame `bounds` centered inside `viewport` with `padding_px` margin on each side.
    pub fn fit_to_bounds(&mut self, bounds: &BoundingBox, viewport: ViewportRect, padding_px: f64) {
        let pad = if padding_px.is_finite() && padding_px > 0.0 {
            padding_px
        } else {
            0.0
        };
        let avail_w = (viewport.width - 2.0 * pad).max(viewport.width * 0.1);
        let avail_h = (viewport.height - 2.0 * pad).max(viewport.height * 0.1);
        let (world_w, world_h) =
            if bounds.width() <= f64::EPSILON && bounds.height() <= f64::EPSILON {
                (DEFAULT_FALLBACK_SPAN, DEFAULT_FALLBACK_SPAN)
            } else {
                (bounds.width().max(1.0), bounds.height().max(1.0))
            };
        self.zoom = (avail_w / world_w)
            .min(avail_h / world_h)
            .clamp(MIN_ZOOM, MAX_ZOOM);
        self.center_on(bounds.center(), viewport);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn point_approx_eq(a: Point, b: Point) -> bool {
        approx_eq(a.x, b.x) && approx_eq(a.y, b.y)
    }

    #[test]
    fn world_and_screen_round_trip_for_both_y_axis_directions() {
        let test_points = [
            Point::new(0.0, 0.0),
            Point::new(-120.5, 45.25),
            Point::new(340.0, -80.0),
        ];

        for y_axis in [YAxisDirection::Down, YAxisDirection::Up] {
            let cam = Camera2d::new(Point::new(400.0, 300.0), 2.5, y_axis);
            for world in test_points {
                let screen = cam.world_to_screen(world);
                let back = cam.screen_to_world(screen);
                assert!(point_approx_eq(back, world));
            }
        }

        // Verify Y sign difference explicitly:
        let cam_down = Camera2d::new(Point::new(0.0, 100.0), 2.0, YAxisDirection::Down);
        let cam_up = Camera2d::new(Point::new(0.0, 100.0), 2.0, YAxisDirection::Up);
        assert_eq!(
            cam_down.world_to_screen(Point::new(5.0, 10.0)),
            Point::new(10.0, 120.0)
        );
        assert_eq!(
            cam_up.world_to_screen(Point::new(5.0, 10.0)),
            Point::new(10.0, 80.0)
        );
    }

    #[test]
    fn zoom_at_screen_point_preserves_cursor_world_coordinate() {
        for y_axis in [YAxisDirection::Down, YAxisDirection::Up] {
            let mut cam = Camera2d::new(Point::new(150.0, 220.0), 1.5, y_axis);
            let cursor = Point::new(512.0, 384.0);
            let world_before = cam.screen_to_world(cursor);

            cam.zoom_at_screen_point(2.25, cursor);
            assert!(approx_eq(cam.zoom, 1.5 * 2.25));
            assert!(point_approx_eq(cam.screen_to_world(cursor), world_before));
            assert!(point_approx_eq(cam.world_to_screen(world_before), cursor));

            cam.zoom_at_screen_point(0.2, cursor);
            assert!(point_approx_eq(cam.screen_to_world(cursor), world_before));
        }
    }

    #[test]
    fn zoom_clamping_and_invalid_inputs_never_produce_nan() {
        let mut cam = Camera2d::new(
            Point::new(f64::NAN, f64::INFINITY),
            100_000.0,
            YAxisDirection::Down,
        );
        assert_eq!(cam.offset, Point::new(0.0, 0.0));
        assert_eq!(cam.zoom, MAX_ZOOM);

        cam.set_zoom(0.0);
        assert_eq!(cam.zoom, MIN_ZOOM);
        cam.set_zoom(f64::NAN);
        assert_eq!(cam.zoom, MIN_ZOOM);

        cam.zoom_at_screen_point(-2.0, Point::new(10.0, 10.0));
        assert_eq!(cam.zoom, MIN_ZOOM);
        cam.pan_by_screen(Point::new(f64::NAN, 5.0));
        assert_eq!(cam.offset, Point::new(0.0, 0.0));
    }

    #[test]
    fn pan_by_screen_and_pan_by_world_move_expected_directions() -> Result<(), &'static str> {
        let vp = ViewportRect::from_size(800.0, 600.0).ok_or("valid viewport")?;
        let mut cam = Camera2d::new(Point::new(400.0, 300.0), 2.0, YAxisDirection::Down);
        let initial_center = cam.world_center(vp);
        assert!(point_approx_eq(initial_center, Point::new(0.0, 0.0)));

        // Panning screen right by 20px moves the world origin right on screen,
        // so the center of the viewport looks 10 world units to the left.
        cam.pan_by_screen(Point::new(20.0, -40.0));
        assert!(point_approx_eq(
            cam.world_center(vp),
            Point::new(-10.0, 20.0)
        ));

        // Panning camera in world space shifts world_center by +delta_world.
        let before = cam.world_center(vp);
        let delta = Point::new(25.0, -15.0);
        cam.pan_by_world(delta);
        assert!(point_approx_eq(
            cam.world_center(vp),
            Point::new(before.x + delta.x, before.y + delta.y)
        ));
        Ok(())
    }

    #[test]
    fn fit_to_bounds_centers_design_inside_arbitrary_unoccluded_viewport()
    -> Result<(), &'static str> {
        // Simulates an unoccluded center region between left Browser (260px),
        // top bar/ribbon (80px), right Inspector (260px), and bottom bar (40px).
        let vp = ViewportRect::new(260.0, 80.0, 800.0, 600.0).ok_or("valid viewport")?;
        let bounds = BoundingBox::from_points(Point::new(0.0, 0.0), Point::new(200.0, 100.0))
            .ok_or("valid bounds")?;

        for y_axis in [YAxisDirection::Down, YAxisDirection::Up] {
            let mut cam = Camera2d::default().with_y_axis(y_axis);
            cam.fit_to_bounds(&bounds, vp, 40.0);

            assert!(point_approx_eq(cam.world_center(vp), bounds.center()));
            // Available padded size: 720 x 520. min(720/200, 520/100) = 3.6.
            assert!(approx_eq(cam.zoom, 3.6));

            let screen_bounds = cam
                .world_to_screen_bounds(&bounds)
                .ok_or("valid screen bounds")?;
            assert!(screen_bounds.min.x >= vp.x + 40.0 - 1e-9);
            assert!(screen_bounds.max.x <= vp.x + vp.width - 40.0 + 1e-9);
            assert!(screen_bounds.min.y >= vp.y + 40.0 - 1e-9);
            assert!(screen_bounds.max.y <= vp.y + vp.height - 40.0 + 1e-9);

            let visible_world = cam.visible_world_bounds(vp).ok_or("valid visible world")?;
            assert!(visible_world.contains(bounds.min));
            assert!(visible_world.contains(bounds.max));
        }
        Ok(())
    }

    #[test]
    fn fit_to_bounds_handles_zero_area_point_bounds() -> Result<(), &'static str> {
        let vp = ViewportRect::from_size(400.0, 400.0).ok_or("valid viewport")?;
        let point_box =
            BoundingBox::from_point(Point::new(50.0, -75.0)).ok_or("valid point box")?;
        let mut cam = Camera2d::default();
        cam.fit_to_bounds(&point_box, vp, 50.0);
        assert!(point_approx_eq(
            cam.world_center(vp),
            Point::new(50.0, -75.0)
        ));
        // Available 300x300 over DEFAULT_FALLBACK_SPAN (100.0) => zoom 3.0.
        assert!(approx_eq(cam.zoom, 3.0));
        Ok(())
    }

    #[test]
    fn viewport_rect_validates_positive_finite_dimensions() -> Result<(), &'static str> {
        assert!(ViewportRect::new(0.0, 0.0, 0.0, 100.0).is_none());
        assert!(ViewportRect::new(0.0, 0.0, 100.0, -1.0).is_none());
        assert!(ViewportRect::new(f64::NAN, 0.0, 100.0, 100.0).is_none());

        let vp = ViewportRect::new(10.0, 20.0, 100.0, 50.0).ok_or("valid viewport")?;
        assert_eq!(vp.min(), Point::new(10.0, 20.0));
        assert_eq!(vp.max(), Point::new(110.0, 70.0));
        assert_eq!(vp.center(), Point::new(60.0, 45.0));
        assert!(vp.contains(Point::new(10.0, 20.0)));
        assert!(vp.contains(Point::new(110.0, 70.0)));
        assert!(!vp.contains(Point::new(110.1, 45.0)));
        Ok(())
    }
}
