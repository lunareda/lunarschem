// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_render::options` through the public API.

use lunarschem_render::options::{
    MAX_RENDER_DIM, RenderError, RenderOptions, adaptive_grid_step, validate_and_resolve_camera,
};
use lunarschem_render::scene::Scene2d;

#[test]
fn validates_render_dimensions_and_caps() {
    let scene = Scene2d::default();
    let zero = RenderOptions {
        width: 0,
        ..RenderOptions::default()
    };
    assert!(matches!(
        validate_and_resolve_camera(&scene, &zero),
        Err(RenderError::InvalidDimensions { width: 0, .. })
    ));

    let huge = RenderOptions {
        height: MAX_RENDER_DIM + 1,
        ..RenderOptions::default()
    };
    assert!(matches!(
        validate_and_resolve_camera(&scene, &huge),
        Err(RenderError::InvalidDimensions { .. })
    ));
}

#[test]
fn adaptive_grid_step_scales_by_powers_of_two() {
    assert_eq!(adaptive_grid_step(20.0, 1.0, 12.0), Some(20.0));
    assert_eq!(adaptive_grid_step(20.0, 0.25, 12.0), Some(80.0));
    assert_eq!(adaptive_grid_step(-5.0, 1.0, 12.0), None);
    assert_eq!(adaptive_grid_step(20.0, f64::NAN, 12.0), None);
}
