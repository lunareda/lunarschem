// SPDX-License-Identifier: GPL-3.0-or-later
//! UI-agnostic 2D display list ([`Scene2d`], [`DrawItem`]) built from
//! [`ferroschem_core`] documents and a [`LayerPalette`].

use serde::{Deserialize, Serialize};

use ferroschem_core::{
    Document, EvalContext, Graphics, InlineEvaluator, LayerRole, Pin, Point, Properties, Rotation,
    Schematic, Symbol,
};

use crate::bbox::{BoundingBox, HasBounds, symbol_body_bounds, transform_symbol_point};
use crate::palette::{Color, LayerPalette};
use crate::resolver::{EmptyResolver, SymbolResolver};
use crate::stroke_font::{measure_text_height, measure_text_width, readable_text_layout};
use crate::template::{TemplateContext, expand_template_with_evaluator};
use crate::transform::{Transform2d, TransformStack};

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
            Transform2d::identity(),
            false,
            None,
            false,
            None,
            None,
            "",
            &mut items,
        );
        if opts.show_pins {
            emit_pins(&sym.pins, palette, Transform2d::identity(), &mut items);
        }
        let bounds = items_bounds(sym.bounds(), &items);
        Self {
            background: palette.background,
            grid_color: palette.grid,
            bounds,
            items,
        }
    }

    /// Build a [`Scene2d`] display list for a [`Schematic`] without an external symbol
    /// resolver (only embedded symbols are expanded; external references emit placeholders).
    #[must_use]
    pub fn from_schematic(sch: &Schematic, palette: &LayerPalette, opts: &SceneOptions) -> Self {
        Self::from_schematic_with_resolver(sch, palette, opts, &EmptyResolver, None, "")
    }

    /// Build a [`Scene2d`] display list for a [`Schematic`] using `resolver` to expand
    /// external symbol references, compose transforms via [`TransformStack`], and substitute
    /// `@prop` templates.
    #[must_use]
    pub fn from_schematic_with_resolver(
        sch: &Schematic,
        palette: &LayerPalette,
        opts: &SceneOptions,
        resolver: &dyn SymbolResolver,
        schematic_name: Option<&str>,
        hier_path: &str,
    ) -> Self {
        Self::from_schematic_with_evaluator(
            sch,
            palette,
            opts,
            resolver,
            schematic_name,
            hier_path,
            None,
        )
    }

    /// Build a [`Scene2d`] display list for a [`Schematic`], evaluating inline script
    /// expressions (such as `tcleval(...)`) via `evaluator` when provided.
    #[must_use]
    pub fn from_schematic_with_evaluator<'e>(
        sch: &Schematic,
        palette: &LayerPalette,
        opts: &SceneOptions,
        resolver: &dyn SymbolResolver,
        schematic_name: Option<&str>,
        hier_path: &str,
        mut evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    ) -> Self {
        let mut items = Vec::new();
        let mut bounds = resolved_schematic_bounds(sch, resolver);
        let mut stack = TransformStack::new();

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
            stack.current(),
            false,
            None,
            false,
            evaluator.as_deref_mut(),
            schematic_name,
            hier_path,
            &mut items,
        );

        for inst in &sch.instances {
            let resolved_sym = inst
                .embedded_symbol
                .as_ref()
                .or_else(|| resolver.resolve_symbol(&inst.symbol));

            if let Some(sym) = resolved_sym {
                let local = Transform2d::new(inst.pos, inst.rot, inst.flip);
                if stack.push(local) {
                    let xform = stack.current();
                    let template_ctx = TemplateContext::new(inst, sym, schematic_name, hier_path);
                    let wire_text = is_label_or_pin_symbol(sym);
                    emit_graphics(
                        &sym.graphics,
                        palette,
                        opts,
                        xform,
                        true,
                        Some(&template_ctx),
                        wire_text,
                        evaluator.as_deref_mut(),
                        schematic_name,
                        hier_path,
                        &mut items,
                    );
                    if opts.show_pins {
                        emit_pins(&sym.pins, palette, xform, &mut items);
                    }
                    stack.pop();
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

    /// Build a [`Scene2d`] display list from either variant of [`Document`] using
    /// [`EmptyResolver`].
    #[must_use]
    pub fn from_document(doc: &Document, palette: &LayerPalette, opts: &SceneOptions) -> Self {
        Self::from_document_with_resolver(doc, palette, opts, &EmptyResolver, None, "")
    }

    /// Build a [`Scene2d`] display list from either variant of [`Document`], resolving
    /// placed instances via `resolver`.
    #[must_use]
    pub fn from_document_with_resolver(
        doc: &Document,
        palette: &LayerPalette,
        opts: &SceneOptions,
        resolver: &dyn SymbolResolver,
        schematic_name: Option<&str>,
        hier_path: &str,
    ) -> Self {
        Self::from_document_with_evaluator(
            doc,
            palette,
            opts,
            resolver,
            schematic_name,
            hier_path,
            None,
        )
    }

    /// Build a [`Scene2d`] display list from either variant of [`Document`], resolving
    /// placed instances via `resolver` and evaluating inline expressions via `evaluator`.
    #[must_use]
    pub fn from_document_with_evaluator<'e>(
        doc: &Document,
        palette: &LayerPalette,
        opts: &SceneOptions,
        resolver: &dyn SymbolResolver,
        schematic_name: Option<&str>,
        hier_path: &str,
        evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    ) -> Self {
        match doc {
            Document::Schematic(sch) => Self::from_schematic_with_evaluator(
                sch,
                palette,
                opts,
                resolver,
                schematic_name,
                hier_path,
                evaluator,
            ),
            Document::Symbol(sym) => Self::from_symbol(sym, palette, opts),
        }
    }
}

/// Compute world-space bounds of `sch` including resolved external symbol bodies.
#[must_use]
pub fn resolved_schematic_bounds(
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
) -> Option<BoundingBox> {
    let mut acc = sch.bounds();
    for inst in &sch.instances {
        let resolved = inst
            .embedded_symbol
            .as_ref()
            .or_else(|| resolver.resolve_symbol(&inst.symbol));
        if let Some(sym) = resolved
            && let Some(sym_box) = symbol_body_bounds(sym).or_else(|| sym.bounds())
        {
            let xform = Transform2d::new(inst.pos, inst.rot, inst.flip);
            acc = BoundingBox::union_opt(acc, xform.apply_bounds(sym_box));
        }
    }
    acc
}

fn is_label_or_pin_symbol(sym: &Symbol) -> bool {
    matches!(
        sym.props.get("type"),
        Some("label" | "ipin" | "opin" | "iopin" | "bus_tap" | "show_label")
    )
}

fn emit_pins(pins: &[Pin], palette: &LayerPalette, xform: Transform2d, items: &mut Vec<DrawItem>) {
    let color = palette.color_for(LayerRole::Pin);
    let width = palette.stroke_width_for(LayerRole::Pin);
    for pin in pins {
        let (min_local, max_local) = pin.bounds();
        let p1 = xform.apply_point(min_local);
        let p2 = xform.apply_point(max_local);
        let center = xform.apply_point(pin.pos);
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

#[allow(clippy::too_many_arguments)]
fn emit_graphics<'e>(
    graphics: &Graphics,
    palette: &LayerPalette,
    opts: &SceneOptions,
    xform: Transform2d,
    instantiated: bool,
    template_ctx: Option<&TemplateContext<'_>>,
    wire_text: bool,
    mut evaluator: Option<&mut (dyn InlineEvaluator + 'e)>,
    schematic_name: Option<&str>,
    hier_path: &str,
    items: &mut Vec<DrawItem>,
) {
    for line in &graphics.lines {
        let color = palette.color_for(line.layer);
        let width = palette.stroke_width_for(line.layer);
        let dash = parse_dash(&line.props);
        items.push(DrawItem::Line {
            a: xform.apply_point(line.a),
            b: xform.apply_point(line.b),
            layer: line.layer,
            stroke: StrokeStyle { color, width, dash },
        });
    }

    for rect in &graphics.rects {
        let color = palette.color_for(rect.layer);
        let width = palette.stroke_width_for(rect.layer);
        let dash = parse_dash(&rect.props);
        let fill = parse_fill_color(&rect.props, color);
        let p1 = xform.apply_point(rect.a);
        let p2 = xform.apply_point(rect.b);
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
        let start_angle_deg = xform.apply_arc_start_angle(arc.start_angle, arc.arc_angle);
        items.push(DrawItem::Arc {
            center: xform.apply_point(arc.center),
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
        let points: Vec<Point> = poly
            .points
            .iter()
            .map(|&pt| xform.apply_point(pt))
            .collect();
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
        let content = if let Some(ctx) = template_ctx {
            expand_template_with_evaluator(&text.text, ctx, evaluator.as_deref_mut())
        } else if let Some(eval) = evaluator.as_deref_mut()
            && eval.needs_eval(&text.text)
        {
            let eval_ctx = EvalContext {
                instance: None,
                symbol: None,
                schematic_name,
                hier_path,
            };
            eval.eval_inline(&text.text, &eval_ctx)
                .unwrap_or_else(|_| text.text.clone())
        } else {
            text.text.clone()
        };
        if content.trim().is_empty() {
            continue;
        }
        let (rot, flip) = xform.apply_text_orient(text.rot, text.flip);
        let layer = if wire_text && text.layer == LayerRole::Text {
            LayerRole::Wire
        } else {
            text.layer
        };
        items.push(DrawItem::Text {
            content,
            pos: xform.apply_point(text.pos),
            rot,
            flip,
            font_size: text_font_size(text.xscale, text.yscale),
            layer,
            color: palette.color_for(layer),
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

/// Compute the tight world-space [`BoundingBox`] of a single [`DrawItem`], or `None` if it has
/// non-finite or empty geometry.
#[must_use]
pub fn draw_item_bounds(item: &DrawItem) -> Option<BoundingBox> {
    match item {
        DrawItem::Line { a, b, .. } => BoundingBox::from_points(*a, *b),
        DrawItem::Rect { min, max, .. } | DrawItem::PinMarker { min, max, .. } => {
            BoundingBox::from_points(*min, *max)
        }
        DrawItem::Arc {
            center,
            radius,
            start_angle_deg,
            sweep_angle_deg,
            layer,
            ..
        } => {
            let arc = ferroschem_core::Arc {
                layer: *layer,
                center: *center,
                radius: *radius,
                start_angle: *start_angle_deg,
                arc_angle: *sweep_angle_deg,
                props: Properties::default(),
            };
            HasBounds::bounds(&arc)
        }
        DrawItem::Polygon { points, .. } => BoundingBox::from_points_iter(points.iter().copied()),
        DrawItem::Text {
            content,
            pos,
            rot,
            flip,
            font_size,
            ..
        } => {
            let width = measure_text_width(content, *font_size);
            let height = measure_text_height(content, *font_size);
            let (display_rot, x_shift, y_shift) = readable_text_layout(*rot, *flip, width, height);
            let p0 = transform_symbol_point(Point::new(x_shift, y_shift), *pos, display_rot, false);
            let p1 = transform_symbol_point(
                Point::new(x_shift + width, y_shift + height),
                *pos,
                display_rot,
                false,
            );
            BoundingBox::from_points(p0, p1)
        }
        DrawItem::InstancePlaceholder { pos, .. } => {
            BoundingBox::from_point(*pos).map(|b| b.pad(24.0))
        }
    }
}

fn items_bounds(initial: Option<BoundingBox>, items: &[DrawItem]) -> Option<BoundingBox> {
    let mut acc = initial;
    for item in items {
        if matches!(item, DrawItem::Text { .. }) {
            acc = BoundingBox::union_opt(acc, draw_item_bounds(item));
        }
    }
    acc
}

/// Transform an arc's start angle by an instance `(rot, flip)`.
#[must_use]
pub fn transform_arc_start_angle(start_deg: f64, sweep_deg: f64, rot: Rotation, flip: bool) -> f64 {
    Transform2d::new(Point::new(0.0, 0.0), rot, flip).apply_arc_start_angle(start_deg, sweep_deg)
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
            raw_text: None,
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
            raw_text: None,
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

    #[test]
    fn resolves_external_symbols_expands_templates_and_propagates_bounds() {
        use crate::resolver::MemoryLibrary;

        let mut sym = Symbol::default();
        sym.props.set("template", "name=R1 value=1k");
        sym.pins
            .push(Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0)));
        sym.graphics.lines.push(Line {
            layer: LayerRole::SymbolBody,
            a: Point::new(0.0, -30.0),
            b: Point::new(0.0, 30.0),
            props: Properties::default(),
        });
        sym.graphics.texts.push(Text {
            text: "@name=@value".to_owned(),
            pos: Point::new(10.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::default(),
        });

        let mut lab_sym = Symbol::default();
        lab_sym.props.set("type", "label");
        lab_sym.graphics.texts.push(Text {
            text: "@lab".to_owned(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::default(),
        });

        let mut lib = MemoryLibrary::new();
        lib.insert_symbol("devices/res.sym", sym);
        lib.insert_symbol("devices/lab_pin.sym", lab_sym);

        let mut sch = Schematic::default();
        let mut r_props = Properties::default();
        r_props.set("name", "R42");
        sch.instances.push(Instance {
            symbol: "res.sym".to_owned(),
            pos: Point::new(200.0, 100.0),
            rot: Rotation::Deg90,
            flip: false,
            props: r_props,
            raw_text: None,
            embedded_symbol: None,
        });
        let mut l_props = Properties::default();
        l_props.set("lab", "OUT");
        sch.instances.push(Instance {
            symbol: "lab_pin.sym".to_owned(),
            pos: Point::new(300.0, 100.0),
            rot: Rotation::Deg0,
            flip: false,
            props: l_props,
            raw_text: None,
            embedded_symbol: None,
        });

        let palette = LayerPalette::default();
        let scene = Scene2d::from_schematic_with_resolver(
            &sch,
            &palette,
            &SceneOptions::default(),
            &lib,
            Some("top.sch"),
            "",
        );

        assert!(scene.items.iter().any(|i| matches!(
            i,
            DrawItem::Text { content, .. } if content == "R42=1k"
        )));
        assert!(scene.items.iter().any(|i| matches!(
            i,
            DrawItem::Text {
                content,
                layer: LayerRole::Wire,
                ..
            } if content == "OUT"
        )));
        let bounds = resolved_schematic_bounds(&sch, &lib);
        assert!(bounds.is_some_and(|b| b.min.x <= 170.0 && b.max.x >= 300.0));
    }

    struct MockRenderEval;

    impl InlineEvaluator for MockRenderEval {
        fn needs_eval(&self, input: &str) -> bool {
            input.contains("tcleval(")
        }

        fn eval_inline(&mut self, input: &str, _ctx: &EvalContext<'_>) -> Result<String, String> {
            if input.contains("BAD") {
                return Err("missing simulation".into());
            }
            Ok(input.replace("tcleval(1k)", "1.0k"))
        }
    }

    #[test]
    fn scene_evaluates_inline_text_and_falls_back_gracefully_on_error() {
        let mut sym = Symbol::default();
        sym.props.set("template", "name=R1 value=1k");
        sym.graphics.texts.push(ferroschem_core::Text {
            text: "@name=tcleval(@value)".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::default(),
        });

        let mut sch = Schematic::default();
        sch.graphics.texts.push(ferroschem_core::Text {
            text: "tcleval(BAD)".into(),
            pos: Point::new(10.0, 10.0),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::default(),
        });

        let mut lib = crate::resolver::MemoryLibrary::new();
        lib.insert_symbol("res.sym", sym);
        sch.instances.push(Instance {
            symbol: "res.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
        });

        let palette = LayerPalette::default();
        let mut eval = MockRenderEval;
        let scene = Scene2d::from_schematic_with_evaluator(
            &sch,
            &palette,
            &SceneOptions::default(),
            &lib,
            Some("top.sch"),
            "",
            Some(&mut eval),
        );

        assert!(scene.items.iter().any(|i| matches!(
            i,
            DrawItem::Text { content, .. } if content == "R1=1.0k"
        )));
        // Error in standalone text falls back to raw text rather than blanking.
        assert!(scene.items.iter().any(|i| matches!(
            i,
            DrawItem::Text { content, .. } if content == "tcleval(BAD)"
        )));
    }
}
