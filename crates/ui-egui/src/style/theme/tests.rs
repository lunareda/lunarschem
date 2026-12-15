// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn all_themes_apply_distinct_visuals_to_egui_context() {
    let ctx = egui::Context::default();
    let mut bases = Vec::new();
    for id in UiThemeId::all() {
        let theme = UiTheme::from_id(id);
        theme.apply(&ctx);
        let visuals = ctx.style().visuals.clone();
        assert_eq!(visuals.dark_mode, theme.is_dark);
        // A hover or focus outline drawn past the widget's rect was cut off by
        // the panel or scroll area around it.
        let w = &visuals.widgets;
        for state in [
            &w.noninteractive,
            &w.inactive,
            &w.hovered,
            &w.active,
            &w.open,
        ] {
            assert_eq!(state.expansion, 0.0, "{id:?}");
        }
        assert!(!bases.contains(&theme.surface_base));
        bases.push(theme.surface_base);
    }
    assert!(!UiTheme::from_id(UiThemeId::FerroLight).is_dark);
    assert!(UiTheme::from_id(UiThemeId::FerroBlue).is_dark);
}

/// `top` (premultiplied, as egui blends it) over an opaque `under`.
fn over(top: Color32, under: Color32) -> Color32 {
    let keep = 1.0 - f32::from(top.a()) / 255.0;
    let mix = |t: u8, u: u8| (f32::from(t) + f32::from(u) * keep).round().min(255.0) as u8;
    Color32::from_rgb(
        mix(top.r(), under.r()),
        mix(top.g(), under.g()),
        mix(top.b(), under.b()),
    )
}

/// WCAG 2.x contrast ratio of two opaque colours.
fn contrast(a: Color32, b: Color32) -> f32 {
    let luminance = |c: Color32| {
        let linear = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn selected_text_is_readable_in_every_theme() {
    let ctx = egui::Context::default();
    let mut failures = Vec::new();
    for id in UiThemeId::all() {
        let theme = UiTheme::from_id(id);
        theme.apply(&ctx);
        let visuals = ctx.style().visuals.clone();
        assert_eq!(visuals.text_color(), theme.text_primary);
        let card = over(theme.surface_card, theme.surface_base);
        for under in [theme.surface_base, card] {
            let fill = over(visuals.selection.bg_fill, under);
            let ratio = contrast(theme.text_primary, fill);
            if ratio < 4.5 {
                failures.push(format!("{id:?}: {ratio:.2} on {fill:?}"));
            }
        }
        // The focus outline of text fields keeps the theme's border colour.
        assert_eq!(visuals.selection.stroke.color, theme.border_active);
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
