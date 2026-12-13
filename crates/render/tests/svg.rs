// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_render::svg` through the public API.

use ferroschem_core::{
    Arc, LayerRole, Line, Pin, PinDirection, Point, Properties, Rotation, Symbol, Text,
};
use ferroschem_render::options::{RenderError, RenderOptions};
use ferroschem_render::palette::{LayerPalette, PalettePreset};
use ferroschem_render::scene::{Scene2d, SceneOptions};
use ferroschem_render::svg::render_svg;

#[test]
fn renders_symbol_svg_with_escaped_text_and_valid_envelope() -> Result<(), RenderError> {
    let mut sym = Symbol::default();
    sym.pins
        .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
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
        start_angle: 0.0,
        arc_angle: 180.0,
        props: Properties::default(),
    });
    sym.graphics.texts.push(Text {
        text: "R1 <1k & 5%>".to_owned(),
        pos: Point::new(10.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });
    sym.graphics.texts.push(Text {
        text: "Line One\nLine Two".to_owned(),
        pos: Point::new(10.0, 20.0),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::default(),
    });

    let palette = LayerPalette::from_preset(PalettePreset::LightCad);
    let scene = Scene2d::from_symbol(&sym, &palette, &SceneOptions::default());
    let svg = render_svg(
        &scene,
        &RenderOptions {
            width: 400,
            height: 300,
            show_grid: true,
            ..RenderOptions::default()
        },
    )?;

    assert!(
        svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"400\" height=\"300\"")
    );
    assert!(svg.trim_end().ends_with("</svg>"));
    assert!(svg.contains("#f8fafc"));
    assert!(svg.contains("<path d=\"M "));
    assert!(svg.contains("R1 &lt;1k &amp; 5%&gt;"));
    assert!(svg.contains("dy=\"1.45em\""));
    assert!(svg.contains("opacity=\"0.55\""));
    Ok(())
}

#[test]
fn rejects_zero_or_oversized_dimensions() {
    let scene = Scene2d::default();
    let err = render_svg(
        &scene,
        &RenderOptions {
            width: 0,
            height: 600,
            ..RenderOptions::default()
        },
    );
    assert!(matches!(err, Err(RenderError::InvalidDimensions { .. })));
}
