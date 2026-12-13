// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::components::panel::spec::spec as spec_of;
use crate::components::panel::state::PanelId;

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1))
}

fn all_finite(r: Rect) -> bool {
    r.min.x.is_finite() && r.min.y.is_finite() && r.max.x.is_finite() && r.max.y.is_finite()
}

#[test]
fn non_finite_input_never_yields_nan() {
    let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX];
    for v in bad {
        let pos = clamp_pos_in_canvas(Pos2::new(v, v), rect(v, v, v, v), Vec2::splat(v));
        assert!(pos.x.is_finite() && pos.y.is_finite(), "{v}: {pos:?}");

        let layout = ShellLayoutSnapshot {
            browser_rect: Some(rect(v, v, v, v)),
            inspector_rect: Some(rect(v, v, v, v)),
            assistant_panel_rect: Some(rect(v, v, v, v)),
            ribbon_rect: Some(rect(v, v, v, v)),
            nav_pill_rect: Some(rect(v, v, v, v)),
            ..ShellLayoutSnapshot::default()
        };
        let env = PanelEnv::new(rect(v, v, v, v), &layout, true);
        for id in PanelId::ALL {
            let spec = spec_of(id);
            assert!(all_finite(default_geometry(spec, &env)), "{v} {id:?}");
            let card = default_collapsed_pos(spec, &env, Vec2::new(v, v));
            assert!(card.x.is_finite() && card.y.is_finite(), "{v} {id:?}");
        }
    }
}

/// A panel bigger than a zero-size canvas still gets finite geometry.
#[test]
fn tiny_canvas_gives_finite_geometry() {
    let env = PanelEnv::new(Rect::ZERO, &ShellLayoutSnapshot::default(), true);
    for id in PanelId::ALL {
        assert!(all_finite(default_geometry(spec_of(id), &env)), "{id:?}");
    }
}
