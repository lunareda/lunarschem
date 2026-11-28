// SPDX-License-Identifier: GPL-3.0-or-later
//! UI-agnostic 2D display list ([`Scene2d`], [`DrawItem`]) built from
//! [`ferroschem_core`] documents and a [`LayerPalette`].

use serde::{Deserialize, Serialize};

use ferroschem_core::{
    Document, Graphics, LayerRole, Pin, Point, Properties, Rotation, Schematic, Symbol,
};

use crate::bbox::{BoundingBox, HasBounds, transform_symbol_point};
use crate::palette::{Color, LayerPalette};
use crate::stroke_font::measure_text_width;

/// Stroke styling attached to vector and raster [`DrawItem`]s.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrokeStyle {
    pub color: Color,
    pub width: f64,
    pub dash: Option<f64>,
}

/// Framework-agnostic 2D drawing primitive emitted into a [`Scene2d`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DrawItem {
    Line {
        a: Point,
        b: Point,
        layer: LayerRole,
        stroke: StrokeStyle,
    },
    Rect {
        min: Point,
        max: Point,
        layer: LayerRole,
        stroke: StrokeStyle,
        fill: Option<Color>,
    },
    Arc {
        center: Point,
        radius: f64,
        start_angle_deg: f64,
        sweep_angle_deg: f64,
        layer: LayerRole,
        stroke: StrokeStyle,
        fill: Option<Color>,
    },
    Polygon {
        points: Vec<Point>,
        closed: bool,
        layer: LayerRole,
        stroke: StrokeStyle,
        fill: Option<Color>,
    },
    Text {
        content: String,
        pos: Point,
        rot: Rotation,
        flip: bool,
        font_size: f64,
        layer: LayerRole,
        color: Color,
    },
    PinMarker {
        name: String,
        min: Point,
        max: Point,
        center: Point,
        stroke: StrokeStyle,
        fill: Color,
    },
    InstancePlaceholder {
        symbol: String,
        label: Option<String>,
        pos: Point,
        color: Color,
    },
}

/// Scene-building visibility toggles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneOptions {
    pub show_hidden_text: bool,
    pub show_pins: bool,
}

impl Default for SceneOptions {
    fn default() -> Self {
        Self {
            show_hidden_text: false,
            show_pins: true,
        }
    }
}

/// Complete, UI-agnostic 2D display list consumed identically by SVG export, `tiny-skia`
/// PNG rasterization, and the interactive `ui-egui` canvas.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Scene2d {
    pub background: Color,
    pub grid_color: Color,
    pub bounds: Option<BoundingBox>,
    pub items: Vec<DrawItem>,
}

impl Scene2d {
    /// Build a [`Scene2d`] display list for a standalone [`Symbol`].
    #[must_use]
    pub fn from_symbol(sym: &Symbol, palette: &LayerPalette, opts: &SceneOptions) -> Self {
        let mut items = Vec::new();
        emit_graphics(
            &sym.graphics,
            palette,
            opts,
            InstanceTransform::identity(),
            false,
            &mut items,
        );
        if opts.show_pins {
            emit_pins(
                &sym.pins,
                palette,
                InstanceTransform::identity(),
                &mut items,
            );
        }
        let bounds = items_bounds(sym.bounds(), &items);
        Self {
            background: palette.background,
            grid_color: palette.grid,
            bounds,
            items,
        }
    }

    /// Build a [`Scene2d`] display list for a [`Schematic`].
    #[must_use]
    pub fn from_schematic(sch: &Schematic, palette: &LayerPalette, opts: &SceneOptions) -> Self {
        let mut items = Vec::new();
        let mut bounds = sch.bounds();

        for wire in &sch.wires {
            let color = palette.color_for(LayerRole::Wire);
            let width = palette.stroke_width_for(LayerRole::Wire);
            let dash = parse_dash(&wire.props);
            items.push(DrawItem::Line {
                a: wire.a,
                b: wire.b,
                layer: LayerRole::Wire,
                stroke: StrokeStyle { color, width, dash },
            });
        }

        emit_graphics(
            &sch.graphics,
            palette,
            opts,
            InstanceTransform::identity(),
            false,
            &mut items,
        );

        for inst in &sch.instances {
            if let Some(sym) = &inst.embedded_symbol {
                let xform = InstanceTransform {
                    origin: inst.pos,
                    rot: inst.rot,
                    flip: inst.flip,
                };
                emit_graphics(&sym.graphics, palette, opts, xform, true, &mut items);
                if opts.show_pins {
                    emit_pins(&sym.pins, palette, xform, &mut items);
                }
            } else {
                let label = inst.instance_name().map(str::to_owned);
                let placeholder_box = BoundingBox::from_point(inst.pos).map(|b| b.pad(12.0));
                bounds = BoundingBox::union_opt(bounds, placeholder_box);
                items.push(DrawItem::InstancePlaceholder {
                    symbol: inst.symbol.clone(),
                    label,
                    pos: inst.pos,
                    color: palette.color_for(LayerRole::SymbolBody),
                });
            }
        }

        let bounds = items_bounds(bounds, &items);
        Self {
            background: palette.background,
            grid_color: palette.grid,
            bounds,
            items,
        }
    }

    /// Build a [`Scene2d`] display list from either variant of [`Document`].
    #[must_use]
    pub fn from_document(doc: &Document, palette: &LayerPalette, opts: &SceneOptions) -> Self {
        match doc {
            Document::Schematic(sch) => Self::from_schematic(sch, palette, opts),
            Document::Symbol(sym) => Self::from_symbol(sym, palette, opts),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct InstanceTransform {
    origin: Point,
    rot: Rotation,
    flip: bool,
}

impl InstanceTransform {
    const fn identity() -> Self {
        Self {
            origin: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
        }
    }

    const fn apply(self, pt: Point) -> Point {
        transform_symbol_point(pt, self.origin, self.rot, self.flip)
    }
}

fn emit_pins(
    pins: &[Pin],
    palette: &LayerPalette,
    xform: InstanceTransform,
    items: &mut Vec<DrawItem>,
) {
    let color = palette.color_for(LayerRole::Pin);
    let width = palette.stroke_width_for(LayerRole::Pin);
    for pin in pins {
        let (min_local, max_local) = pin.bounds();
        let p1 = xform.apply(min_local);
        let p2 = xform.apply(max_local);
        let center = xform.apply(pin.pos);
        let min = Point::new(p1.x.min(p2.x), p1.y.min(p2.y));
        let max = Point::new(p1.x.max(p2.x), p1.y.max(p2.y));
        items.push(DrawItem::PinMarker {
            name: pin.name.clone(),
            min,
            max,
            center,
            stroke: StrokeStyle {
                color,
                width,
                dash: None,
            },
            fill: color,
        });
    }
}

fn emit_graphics(
    graphics: &Graphics,
    palette: &LayerPalette,
    opts: &SceneOptions,
    xform: InstanceTransform,
    instantiated: bool,
    items: &mut Vec<DrawItem>,
) {
    for line in &graphics.lines {
        let color = palette.color_for(line.layer);
        let width = palette.stroke_width_for(line.layer);
        let dash = parse_dash(&line.props);
        items.push(DrawItem::Line {
            a: xform.apply(line.a),
            b: xform.apply(line.b),
            layer: line.layer,
            stroke: StrokeStyle { color, width, dash },
        });
    }

    for rect in &graphics.rects {
        let color = palette.color_for(rect.layer);
        let width = palette.stroke_width_for(rect.layer);
        let dash = parse_dash(&rect.props);
        let fill = parse_fill_color(&rect.props, color);
        let p1 = xform.apply(rect.a);
        let p2 = xform.apply(rect.b);
        items.push(DrawItem::Rect {
            min: Point::new(p1.x.min(p2.x), p1.y.min(p2.y)),
            max: Point::new(p1.x.max(p2.x), p1.y.max(p2.y)),
            layer: rect.layer,
            stroke: StrokeStyle { color, width, dash },
            fill,
        });
    }

    for arc in &graphics.arcs {
        let color = palette.color_for(arc.layer);
        let width = palette.stroke_width_for(arc.layer);
        let dash = parse_dash(&arc.props);
        let fill = parse_fill_color(&arc.props, color);
        let start_angle_deg =
            transform_arc_start_angle(arc.start_angle, arc.arc_angle, xform.rot, xform.flip);
        items.push(DrawItem::Arc {
            center: xform.apply(arc.center),
            radius: arc.radius,
            start_angle_deg,
            sweep_angle_deg: arc.arc_angle,
            layer: arc.layer,
            stroke: StrokeStyle { color, width, dash },
            fill,
        });
    }

    for poly in &graphics.polygons {
        if poly.points.is_empty() {
            continue;
        }
        let color = palette.color_for(poly.layer);
        let width = palette.stroke_width_for(poly.layer);
        let dash = parse_dash(&poly.props);
        let fill = parse_fill_color(&poly.props, color);
        let points: Vec<Point> = poly.points.iter().map(|&pt| xform.apply(pt)).collect();
        let closed = points.len() >= 3 && (points.first() == points.last() || fill.is_some());
        items.push(DrawItem::Polygon {
            points,
            closed,
            layer: poly.layer,
            stroke: StrokeStyle { color, width, dash },
            fill,
        });
    }

    for text in &graphics.texts {
        if !opts.show_hidden_text && text_is_hidden(&text.props, instantiated) {
            continue;
        }
        if text.text.is_empty() {
            continue;
        }
        let (rot, flip) = combine_text_orient(text.rot, text.flip, xform.rot, xform.flip);
        items.push(DrawItem::Text {
            content: text.text.clone(),
            pos: xform.apply(text.pos),
            rot,
            flip,
            font_size: text_font_size(text.xscale, text.yscale),
            layer: text.layer,
            color: palette.color_for(text.layer),
        });
    }
}

/// Parse optional positive finite `dash=` length from primitive [`Properties`].
#[must_use]
pub fn parse_dash(props: &Properties) -> Option<f64> {
    props
        .get("dash")
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
}

/// Resolve fill color from `fill=` property (`"full"` -> solid, `"true"` -> translucent tint).
#[must_use]
pub fn parse_fill_color(props: &Properties, base_color: Color) -> Option<Color> {
    match props.get("fill") {
        Some(v) if v.eq_ignore_ascii_case("full") => Some(base_color),
        Some(v) if v.eq_ignore_ascii_case("true") => Some(base_color.with_alpha(96)),
        _ => None,
    }
}

/// Return `true` if `hide=true` or (`instantiated` and `hide=instance`).
#[must_use]
pub fn text_is_hidden(props: &Properties, instantiated: bool) -> bool {
    match props.get("hide") {
        Some(v) if v.eq_ignore_ascii_case("true") => true,
        Some(v) if instantiated && v.eq_ignore_ascii_case("instance") => true,
        _ => false,
    }
}

/// Convert xschem text `(xscale, yscale)` into world-space font height.
#[must_use]
pub fn text_font_size(xscale: f64, yscale: f64) -> f64 {
    let scale = xscale.abs().max(yscale.abs());
    if scale.is_finite() && scale > 0.0 {
        (scale * 36.0).clamp(3.0, 200.0)
    } else {
        8.0
    }
}

fn items_bounds(initial: Option<BoundingBox>, items: &[DrawItem]) -> Option<BoundingBox> {
    let mut acc = initial;
    for item in items {
        if let DrawItem::Text {
            content,
            pos,
            rot,
            flip,
            font_size,
            ..
        } = item
        {
            let width = measure_text_width(content, *font_size);
            let lines = content.split('\n').count().max(1) as f64;
            let height = *font_size * (1.0 + (lines - 1.0) * 1.25);
            let (x0, x1) = if *flip { (-width, 0.0) } else { (0.0, width) };
            let p0 = transform_symbol_point(Point::new(x0, 0.0), *pos, *rot, false);
            let p1 = transform_symbol_point(Point::new(x1, height), *pos, *rot, false);
            acc = BoundingBox::union_opt(acc, BoundingBox::from_points(p0, p1));
        }
    }
    acc
}

/// Transform an arc's start angle by an instance `(rot, flip)`.
#[must_use]
pub fn transform_arc_start_angle(start_deg: f64, sweep_deg: f64, rot: Rotation, flip: bool) -> f64 {
    let turns = f64::from(rot.quarter_turns());
    let angle = if flip {
        270.0 * turns + 180.0 - sweep_deg - start_deg
    } else {
        start_deg + turns * 270.0
    };
    angle.rem_euclid(360.0)
}

const fn combine_text_orient(
    text_rot: Rotation,
    text_flip: bool,
    inst_rot: Rotation,
    inst_flip: bool,
) -> (Rotation, bool) {
    let inst_turns = inst_rot.quarter_turns();
    let txt_turns = text_rot.quarter_turns();
    let extra = if inst_flip && (txt_turns & 1) == 1 {
        inst_turns + 2
    } else {
        inst_turns
    };
    let combined_rot = match Rotation::from_quarter_turns((txt_turns + extra) & 3) {
        Some(r) => r,
        None => Rotation::Deg0,
    };
    (combined_rot, inst_flip ^ text_flip)
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{Arc, Instance, Line, PinDirection, Polygon, Text, Wire};

    use super::*;

    #[test]
    fn parses_dash_fill_and_hidden_text_rules() {
        let mut props = Properties::default();
        props.set("dash", "3");
        props.set("fill", "true");
        props.set("hide", "instance");

        assert_eq!(parse_dash(&props), Some(3.0));
        let base = Color::rgb(10, 20, 30);
        assert_eq!(parse_fill_color(&props, base), Some(base.with_alpha(96)));
        assert!(!text_is_hidden(&props, false));
        assert!(text_is_hidden(&props, true));

        props.set("fill", "full");
        props.set("hide", "true");
        assert_eq!(parse_fill_color(&props, base), Some(base));
        assert!(text_is_hidden(&props, false));
    }

    #[test]
    fn builds_scene_from_symbol_and_filters_hidden_text() {
        let mut sym = Symbol::default();
        sym.pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
        sym.graphics.lines.push(Line {
            layer: LayerRole::SymbolBody,
            a: Point::new(0.0, -20.0),
            b: Point::new(0.0, 20.0),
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
        let mut hidden_props = Properties::default();
        hidden_props.set("hide", "true");
        sym.graphics.texts.push(Text {
            text: "HIDDEN".to_owned(),
            pos: Point::new(5.0, 5.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: hidden_props,
        });

        let palette = LayerPalette::default();
        let scene = Scene2d::from_symbol(&sym, &palette, &SceneOptions::default());
        assert_eq!(scene.items.len(), 3); // 1 line + 1 arc + 1 pin marker (hidden text filtered)

        let scene_with_hidden = Scene2d::from_symbol(
            &sym,
            &palette,
            &SceneOptions {
                show_hidden_text: true,
                show_pins: false,
            },
        );
        assert_eq!(scene_with_hidden.items.len(), 3); // 1 line + 1 arc + 1 text (pins filtered)
    }

    #[test]
    fn builds_scene_from_schematic_with_embedded_symbol_and_placeholder() {
        let mut embedded = Symbol::default();
        let mut poly_props = Properties::default();
        poly_props.set("fill", "true");
        embedded.graphics.polygons.push(Polygon {
            layer: LayerRole::SymbolBody,
            points: vec![
                Point::new(0.0, 0.0),
                Point::new(10.0, 0.0),
                Point::new(0.0, 10.0),
                Point::new(0.0, 0.0),
            ],
            props: poly_props,
        });
        let mut inst_hidden_props = Properties::default();
        inst_hidden_props.set("hide", "instance");
        embedded.graphics.texts.push(Text {
            text: "@#0:net_name".to_owned(),
            pos: Point::new(5.0, -5.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.15,
            yscale: 0.15,
            layer: LayerRole::NetAnnotation,
            props: inst_hidden_props,
        });

        let mut sch = Schematic::default();
        sch.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(100.0, 0.0),
            props: Properties::default(),
        });
        sch.instances.push(Instance {
            symbol: "embedded.sym".to_owned(),
            pos: Point::new(50.0, 20.0),
            rot: Rotation::Deg90,
            flip: false,
            props: Properties::default(),
            embedded_symbol: Some(embedded),
        });
        let mut ext_props = Properties::default();
        ext_props.set("name", "R1");
        sch.instances.push(Instance {
            symbol: "devices/res.sym".to_owned(),
            pos: Point::new(200.0, 100.0),
            rot: Rotation::Deg0,
            flip: false,
            props: ext_props,
            embedded_symbol: None,
        });

        let palette = LayerPalette::default();
        let scene = Scene2d::from_document(
            &Document::Schematic(sch),
            &palette,
            &SceneOptions::default(),
        );
        assert!(scene.bounds.is_some());
        assert!(scene.items.iter().any(|i| matches!(
            i,
            DrawItem::Polygon {
                closed: true,
                fill: Some(_),
                ..
            }
        )));
        assert!(scene.items.iter().any(|i| matches!(
            i,
            DrawItem::InstancePlaceholder {
                label: Some(l),
                ..
            } if l == "R1"
        )));
    }

    #[test]
    fn transform_arc_start_angle_matches_rotation_and_flip() {
        assert!(
            (transform_arc_start_angle(0.0, 90.0, Rotation::Deg90, false) - 270.0).abs() < 1e-9
        );
        assert!((transform_arc_start_angle(0.0, 90.0, Rotation::Deg0, true) - 90.0).abs() < 1e-9);
    }
}
