// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared offscreen rendering options, error type, camera resolution, and adaptive
//! grid spacing used by both SVG and PNG backends.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::camera::{Camera2d, ViewportRect};
use crate::scene::Scene2d;

/// Maximum permitted offscreen render width or height in pixels (`8192 × 8192`).
pub const MAX_RENDER_DIM: u32 = 8192;

/// Maximum number of grid lines generated per axis to guard against hostile inputs.
pub const MAX_GRID_LINES_PER_AXIS: usize = 400;

/// Errors returned by offscreen SVG or PNG rendering.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RenderError {
    #[error("invalid render dimensions {width}x{height} (must be 1..={max})")]
    InvalidDimensions { width: u32, height: u32, max: u32 },
    #[error("offscreen encode failed: {0}")]
    EncodeFailed(String),
}

/// Configuration for offscreen SVG and PNG rendering.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RenderOptions {
    pub width: u32,
    pub height: u32,
    pub padding_px: f64,
    pub show_grid: bool,
    pub grid_spacing: f64,
    pub camera: Option<Camera2d>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            width: 800,
            height: 600,
            padding_px: 32.0,
            show_grid: false,
            grid_spacing: 20.0,
            camera: None,
        }
    }
}

/// Validate `opts` dimensions and resolve the active [`ViewportRect`] and [`Camera2d`].
///
/// When `opts.camera` is `None`, fits `scene.bounds` neatly inside `(0, 0, width, height)`
/// with `opts.padding_px`, or centers on `(0, 0)` at `zoom = 1.0` for empty scenes.
pub fn validate_and_resolve_camera(
    scene: &Scene2d,
    opts: &RenderOptions,
) -> Result<(ViewportRect, Camera2d), RenderError> {
    if opts.width == 0
        || opts.height == 0
        || opts.width > MAX_RENDER_DIM
        || opts.height > MAX_RENDER_DIM
    {
        return Err(RenderError::InvalidDimensions {
            width: opts.width,
            height: opts.height,
            max: MAX_RENDER_DIM,
        });
    }

    let Some(viewport) = ViewportRect::from_size(f64::from(opts.width), f64::from(opts.height))
    else {
        return Err(RenderError::InvalidDimensions {
            width: opts.width,
            height: opts.height,
            max: MAX_RENDER_DIM,
        });
    };

    let camera = if let Some(cam) = opts.camera {
        cam
    } else {
        let mut cam = Camera2d::default();
        if let Some(bounds) = &scene.bounds {
            cam.fit_to_bounds(bounds, viewport, opts.padding_px);
        } else {
            cam.center_on(ferroschem_core::Point::new(0.0, 0.0), viewport);
        }
        cam
    };

    Ok((viewport, camera))
}

/// Double `base_spacing` (up to 32 times) until adjacent grid lines are at least `min_px`
/// screen pixels apart. Returns `None` if inputs are non-finite or non-positive.
#[must_use]
pub fn adaptive_grid_step(base_spacing: f64, zoom: f64, min_px: f64) -> Option<f64> {
    if !base_spacing.is_finite()
        || base_spacing <= 0.0
        || !zoom.is_finite()
        || zoom <= 0.0
        || !min_px.is_finite()
        || min_px <= 0.0
    {
        return None;
    }

    let mut step = base_spacing;
    for _ in 0..32 {
        if step * zoom >= min_px {
            return Some(step);
        }
        step *= 2.0;
    }
    Some(step)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
