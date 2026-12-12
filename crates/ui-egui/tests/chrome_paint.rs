// SPDX-License-Identifier: GPL-3.0-or-later
//! Independent checks of the chrome paint: the disabled-button fade in
//! `components/button.rs`, and the window background that `app/mod.rs` paints
//! behind the bars. One dark and one light theme are enough.
//!
//! The expected colours use egui's own public colour helpers and the fade that
//! egui applies to disabled widgets, so only the extra tint is under test.

mod dock_support;

use egui::epaint::PathStroke;
use egui::{Color32, Context, FullOutput, Pos2, RawInput, Rect, Shape, Vec2};
use ferroschem_ui_egui::components::button::UiButton;
use ferroschem_ui_egui::style::icons::IconId;
use ferroschem_ui_egui::{FerroSchemUi, UiTheme, UiThemeId};

/// Every shape painted in `out`, nested vectors flattened.
fn painted(out: &FullOutput) -> Vec<&Shape> {
    fn collect<'a>(shape: &'a Shape, all: &mut Vec<&'a Shape>) {
        all.push(shape);
        if let Shape::Vec(inner) = shape {
            for s in inner {
                collect(s, all);
            }
        }
    }
    let mut all = Vec::new();
    for clipped in &out.shapes {
        collect(&clipped.shape, &mut all);
    }
    all
}

/// The colours of every solid stroke, which is how icons are drawn.
fn stroke_colours(shapes: &[&Shape]) -> Vec<Color32> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::LineSegment { stroke, .. } => Some(stroke.color),
            Shape::Path(path) => match path.stroke {
                PathStroke {
                    color: egui::epaint::ColorMode::Solid(color),
                    ..
                } => Some(color),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The colour of every glyph of the text `text`, as it is finally painted.
fn glyph_colours(shapes: &[&Shape], text: &str) -> Vec<Color32> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Text(t) if t.galley.job.text == text => Some(t),
            _ => None,
        })
        .flat_map(|t| t.galley.rows.iter())
        .flat_map(|row| row.visuals.mesh.vertices.iter().map(|v| v.color))
        .collect()
}

/// Draw `button` alone in a central panel of theme `id`. Returns what was
/// painted and the fade egui applies to disabled widgets in that theme.
fn draw(id: UiThemeId, button: UiButton<'static>) -> (FullOutput, Color32) {
    let theme = UiTheme::from_id(id);
    let ctx = Context::default();
    theme.apply(&ctx);
    let fade = ctx.style().visuals.fade_out_to_color();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
        ..RawInput::default()
    };
    let out = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            button.show(ui, &theme);
        });
    });
    (out, fade)
}

/// What egui shows for `colour` once it fades a disabled widget.
fn faded(colour: Color32, fade: Color32) -> Color32 {
    egui::ecolor::tint_color_towards(colour, fade)
}

/// The largest difference between two colours in any of the red, green or
/// blue channels.
fn channel_gap(a: Color32, b: Color32) -> u8 {
    let [ar, ag, ab, _] = a.to_array();
    let [br, bg, bb, _] = b.to_array();
    [ar.abs_diff(br), ag.abs_diff(bg), ab.abs_diff(bb)]
        .into_iter()
        .max()
        .unwrap_or(0)
}

/// A disabled icon and a disabled label of one button share one colour, and
/// that colour is clearly different from the enabled text colour.
#[test]
fn a_disabled_icon_and_label_share_one_faded_colour_in_every_theme() {
    for id in [UiThemeId::FerroDark, UiThemeId::FerroLight] {
        let theme = UiTheme::from_id(id);
        let both = || {
            UiButton::new()
                .icon(IconId::Plus)
                .label("Grid")
                .enabled(false)
        };
        let (out, fade) = draw(id, both());
        let shapes = painted(&out);
        let icons = stroke_colours(&shapes);
        let glyphs = glyph_colours(&shapes, "Grid");
        assert!(!icons.is_empty(), "{id:?}: no icon strokes");
        assert!(!glyphs.is_empty(), "{id:?}: no glyphs for the label");
        let expected = faded(theme.text_primary, fade);
        assert!(
            icons.iter().all(|&c| c == expected),
            "{id:?} icon: {icons:?}, expected {expected:?}"
        );
        assert!(
            glyphs.iter().all(|&c| c == expected),
            "{id:?} label: {glyphs:?}, expected {expected:?}"
        );

        let (enabled_out, _) = draw(id, UiButton::new().icon(IconId::Plus).label("Grid"));
        let enabled = stroke_colours(&painted(&enabled_out));
        assert!(
            enabled.iter().all(|&c| c == theme.text_primary),
            "{id:?} enabled icon: {enabled:?}"
        );
        assert_ne!(expected, theme.text_primary, "{id:?}: fade changes nothing");
        assert!(
            channel_gap(expected, theme.text_primary) >= 20,
            "{id:?}: disabled {expected:?} is not clearly apart from enabled {:?}",
            theme.text_primary
        );
    }
}

#[test]
fn the_window_background_is_painted_first_in_every_theme() -> Result<(), String> {
    for id in [UiThemeId::FerroDark, UiThemeId::FerroLight] {
        let mut app = FerroSchemUi::new();
        app.set_theme(id);
        let ctx = Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let input = RawInput {
            screen_rect: Some(screen),
            ..RawInput::default()
        };
        // Settle the frame, then look at the one that is measured.
        for _ in 0..3 {
            let _ = ctx.run(input.clone(), |ctx| app.ui(ctx));
        }
        let out = ctx.run(input, |ctx| app.ui(ctx));
        let all = painted(&out);
        let surface = UiTheme::from_id(id).surface_base;
        let background = all
            .iter()
            .position(
                |shape| matches!(shape, Shape::Rect(r) if r.rect == screen && r.fill == surface),
            )
            .ok_or_else(|| format!("{id:?}: no full-window background of {surface:?}"))?;
        // The ribbon's mode label is the first thing drawn over the canvas.
        let bar = all
            .iter()
            .position(|shape| matches!(shape, Shape::Text(t) if t.galley.job.text == "Schematic"))
            .ok_or_else(|| format!("{id:?}: the ribbon's mode label is not drawn"))?;
        assert!(
            background < bar,
            "{id:?}: background at {background} is painted after the bar at {bar}"
        );
    }
    Ok(())
}
