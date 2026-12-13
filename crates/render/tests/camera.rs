// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_render::camera` through the public API.

use ferroschem_core::Point;
use ferroschem_render::bbox::BoundingBox;
use ferroschem_render::camera::{Camera2d, MAX_ZOOM, MIN_ZOOM, ViewportRect, YAxisDirection};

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
fn fit_to_bounds_centers_design_inside_arbitrary_unoccluded_viewport() -> Result<(), &'static str> {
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
    let point_box = BoundingBox::from_point(Point::new(50.0, -75.0)).ok_or("valid point box")?;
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
