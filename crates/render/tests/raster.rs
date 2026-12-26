// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_render::raster` through the public API.

use lunarschem_core::{
    Arc, LayerRole, Line, Pin, PinDirection, Point, Properties, Rotation, Symbol, Text,
};
use lunarschem_render::options::{RenderError, RenderOptions};
use lunarschem_render::palette::{LayerPalette, PalettePreset};
use lunarschem_render::raster::render_png;
use lunarschem_render::scene::{Scene2d, SceneOptions};

fn sample_symbol() -> Symbol {
    let mut sym = Symbol::default();
    sym.pins
        .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
    sym.pins
        .push(Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0)));
    sym.graphics.lines.push(Line {
        layer: LayerRole::SymbolBody,
        a: Point::new(0.0, -30.0),
        b: Point::new(0.0, 30.0),
        props: Properties::default(),
    });
    sym.graphics.arcs.push(Arc {
        layer: LayerRole::SymbolBody,
        center: Point::new(0.0, 0.0),
        radius: 15.0,
        start_angle: 270.0,
        arc_angle: 360.0,
        props: Properties::default(),
    });
    sym.graphics.texts.push(Text {
        text: "V1".to_owned(),
        pos: Point::new(20.0, -10.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });
    sym
}

#[test]
fn renders_valid_non_blank_png_for_all_presets() -> Result<(), RenderError> {
    let sym = sample_symbol();
    for preset in [
        PalettePreset::DarkIc,
        PalettePreset::LightCad,
        PalettePreset::Paper,
    ] {
        let palette = LayerPalette::from_preset(preset);
        let scene = Scene2d::from_symbol(&sym, &palette, &SceneOptions::default());
        let bytes = render_png(
            &scene,
            &RenderOptions {
                width: 320,
                height: 240,
                show_grid: true,
                ..RenderOptions::default()
            },
        )?;

        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(bytes.len() > 200);
    }
    Ok(())
}

#[test]
fn rejects_invalid_png_dimensions() {
    let scene = Scene2d::default();
    assert!(matches!(
        render_png(
            &scene,
            &RenderOptions {
                width: 0,
                height: 100,
                ..RenderOptions::default()
            }
        ),
        Err(RenderError::InvalidDimensions { .. })
    ));
}
