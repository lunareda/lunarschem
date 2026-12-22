// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn semantic_scale_strictly_preserves_heading_over_body_and_caption() {
    let ctx = egui::Context::default();
    let cfg = TypographyConfig::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| cfg.apply(ctx));
    let _ = ctx.run(egui::RawInput::default(), |ctx| cfg.apply(ctx));

    let style = ctx.style();
    let heading = style.text_styles.get(&TextStyle::Heading).map(|f| f.size);
    let panel = style.text_styles.get(&panel_title_style()).map(|f| f.size);
    let section = style
        .text_styles
        .get(&section_heading_style())
        .map(|f| f.size);
    let body = style.text_styles.get(&TextStyle::Body).map(|f| f.size);
    let button = style.text_styles.get(&TextStyle::Button).map(|f| f.size);
    let small = style.text_styles.get(&TextStyle::Small).map(|f| f.size);

    assert!(heading > panel && panel > section && section > body);
    assert_eq!(body, button);
    assert!(body > small);
    assert_eq!(
        style
            .text_styles
            .get(&panel_title_style())
            .map(|f| &f.family),
        Some(&ui_bold_family())
    );
}

#[test]
fn all_font_family_slugs_round_trip_and_build_definitions() {
    for ui_font in UiFontFamily::all() {
        assert_eq!(UiFontFamily::from_slug(ui_font.slug()), Some(ui_font));
        for code_font in CodeFontFamily::all() {
            assert_eq!(CodeFontFamily::from_slug(code_font.slug()), Some(code_font));
            let defs = build_font_definitions(ui_font, code_font);
            assert!(defs.families.contains_key(&FontFamily::Proportional));
            assert!(defs.families.contains_key(&ui_bold_family()));
            assert!(defs.families.contains_key(&FontFamily::Monospace));

            // Signs the interface writes. Without a fallback font they show as empty boxes.
            let ctx = egui::Context::default();
            ctx.set_fonts(defs);
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                for family in [
                    FontFamily::Proportional,
                    ui_bold_family(),
                    FontFamily::Monospace,
                ] {
                    let font = FontId::new(14.0, family);
                    for sign in "→⋯∠⇧⌘✓★Δ…".chars() {
                        let drawn = ctx.fonts(|fonts| fonts.has_glyph(&font, sign));
                        assert!(drawn, "{sign} is missing in {font:?} for {ui_font:?}");
                    }
                }
            });
        }
    }
}

#[test]
fn non_finite_and_out_of_range_sizes_clamp_safely() {
    let mut cfg = TypographyConfig::default();
    cfg.set_ui_size(f32::NAN);
    assert_eq!(cfg.ui_size, DEFAULT_UI_FONT_SIZE);
    cfg.set_ui_size(99.0);
    assert_eq!(cfg.ui_size, MAX_UI_FONT_SIZE);
    cfg.set_ui_size(4.0);
    assert_eq!(cfg.ui_size, MIN_UI_FONT_SIZE);

    cfg.set_code_size(f32::INFINITY);
    assert_eq!(cfg.code_size, DEFAULT_CODE_FONT_SIZE);
    cfg.set_code_size(40.0);
    assert_eq!(cfg.code_size, MAX_CODE_FONT_SIZE);
    cfg.set_code_size(3.0);
    assert_eq!(cfg.code_size, MIN_CODE_FONT_SIZE);
}
