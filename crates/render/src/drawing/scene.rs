// SPDX-License-Identifier: GPL-3.0-or-later
//! UI-agnostic 2D display list ([`Scene2d`], [`DrawItem`]) built from
//! [`lunarschem_core`] documents and a [`LayerPalette`].

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use lunarschem_core::{
    Document, EvalContext, Graphics, InlineEvaluator, LayerRole, Pin, Point, Properties, Rotation,
    Schematic, Symbol,
};

use crate::bbox::{BoundingBox, HasBounds, symbol_body_bounds, transform_symbol_point};
use crate::palette::{Color, LayerPalette};
use crate::resolver::{EmptyResolver, SymbolResolver};
use crate::stroke_font::{Centred, measure_text_height, measure_text_width, readable_text_layout};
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
        #[serde(default)]
        centred: Centred,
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
    /// Draw the parameter texts of placed symbols (`W=@W`, `@model`, operating point
    /// annotations). Off keeps the instance name and net labels; a view setting only, the
    /// document is untouched.
    #[serde(default = "default_true")]
    pub show_param_labels: bool,
    /// Size of schematic and symbol text, in percent of the size the file gives it. A view
    /// setting only: the document, netlists and exports at 100 % are untouched. Read through
    /// [`SceneOptions::text_scale`], which keeps it in range.
    #[serde(default = "default_text_percent")]
    pub text_scale_percent: u16,
}

fn default_true() -> bool {
    true
}

fn default_text_percent() -> u16 {
    100
}

/// Smallest and largest [`SceneOptions::text_scale_percent`].
pub const TEXT_SCALE_PERCENT_RANGE: std::ops::RangeInclusive<u16> = 50..=300;

impl SceneOptions {
    /// The factor text is drawn at, from [`Self::text_scale_percent`] held to
    /// [`TEXT_SCALE_PERCENT_RANGE`].
    #[must_use]
    pub fn text_scale(&self) -> f64 {
        let percent = self.text_scale_percent.clamp(
            *TEXT_SCALE_PERCENT_RANGE.start(),
            *TEXT_SCALE_PERCENT_RANGE.end(),
        );
        f64::from(percent) / 100.0
    }
}

impl Default for SceneOptions {
    fn default() -> Self {
        Self {
            show_hidden_text: false,
            show_pins: true,
            show_param_labels: true,
            text_scale_percent: default_text_percent(),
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
            None,
            None,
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
            None,
            None,
            &mut items,
        );

        for inst in &sch.instances {
            let resolved_sym = lunarschem_core::resolve_instance_symbol(inst, resolver);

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
                        (!inst.label_offsets.is_empty()).then_some(&inst.label_offsets),
                        (!inst.hidden_labels.is_empty()).then_some(&inst.hidden_labels),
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
        let resolved = lunarschem_core::resolve_instance_symbol(inst, resolver);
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
    label_offsets: Option<&BTreeMap<usize, Point>>,
    hidden_labels: Option<&BTreeSet<usize>>,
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

    // xschem's `hide_texts=true` on a placed symbol hides all of its texts.
    let instance_texts_hidden = template_ctx.is_some_and(|ctx| {
        ctx.instance
            .props
            .get("hide_texts")
            .is_some_and(prop_is_true)
    });
    for (text_idx, text) in graphics.texts.iter().enumerate() {
        if !opts.show_hidden_text
            && (text_is_hidden(&text.props, instantiated)
                || instance_texts_hidden
                || hidden_labels.is_some_and(|h| h.contains(&text_idx))
                || (!opts.show_param_labels
                    && template_ctx.is_some()
                    && !wire_text
                    && is_parameter_text(&text.text)))
        {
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
        let local_pos = label_offsets
            .and_then(|offsets| offsets.get(&text_idx))
            .map_or(text.pos, |&off| {
                Point::new(text.pos.x + off.x, text.pos.y + off.y)
            });
        items.push(DrawItem::Text {
            content,
            pos: xform.apply_point(local_pos),
            rot,
            flip,
            centred: text_centred(&text.props),
            font_size: text_font_size(text.xscale, text.yscale) * opts.text_scale(),
            layer,
            color: palette.color_for(layer),
        });
    }
}

/// Resolved world-space geometry of one visible symbol label belonging to a placed [`Instance`].
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceLabelBox {
    pub text_idx: usize,
    pub template: String,
    pub content: String,
    pub bounds: BoundingBox,
    pub anchor: Point,
    pub rot: Rotation,
    pub flip: bool,
    pub centred: Centred,
    pub font_size: f64,
}

/// Summary of one expandable symbol text for a placed [`Instance`], including hidden state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceLabelInfo {
    pub text_idx: usize,
    pub template: String,
    pub content: String,
    pub hidden: bool,
    pub is_param: bool,
}

/// List every symbol text that belongs to a placed [`Instance`] (excluding symbol-level hidden
/// texts and empty expansions) so UI controls can toggle individual labels.
#[must_use]
pub fn instance_label_info(
    inst: &lunarschem_core::Instance,
    sym: &Symbol,
    schematic_name: Option<&str>,
    hier_path: &str,
) -> Vec<InstanceLabelInfo> {
    let template_ctx = TemplateContext::new(inst, sym, schematic_name, hier_path);
    let mut out = Vec::new();
    for (text_idx, text) in sym.graphics.texts.iter().enumerate() {
        if text_is_hidden(&text.props, true) {
            continue;
        }
        let content = crate::template::expand_template(&text.text, &template_ctx);
        if content.trim().is_empty() {
            continue;
        }
        out.push(InstanceLabelInfo {
            text_idx,
            template: text.text.clone(),
            content,
            hidden: inst.hidden_labels.contains(&text_idx),
            is_param: is_parameter_text(&text.text),
        });
    }
    out
}

/// Compute world-space hit boxes and orientations for every visible label of `inst` / `sym`,
/// with text drawn at `text_scale` times its own size (see [`SceneOptions::text_scale`]).
#[must_use]
pub fn instance_label_boxes(
    inst: &lunarschem_core::Instance,
    sym: &Symbol,
    schematic_name: Option<&str>,
    hier_path: &str,
    text_scale: f64,
) -> Vec<InstanceLabelBox> {
    if inst.props.get("hide_texts").is_some_and(prop_is_true) {
        return Vec::new();
    }
    let xform = Transform2d::new(inst.pos, inst.rot, inst.flip);
    let template_ctx = TemplateContext::new(inst, sym, schematic_name, hier_path);
    let mut out = Vec::new();
    for (text_idx, text) in sym.graphics.texts.iter().enumerate() {
        if text_is_hidden(&text.props, true) || inst.hidden_labels.contains(&text_idx) {
            continue;
        }
        let content = crate::template::expand_template(&text.text, &template_ctx);
        if content.trim().is_empty() {
            continue;
        }
        let local_pos = inst.label_offsets.get(&text_idx).map_or(text.pos, |&off| {
            Point::new(text.pos.x + off.x, text.pos.y + off.y)
        });
        let world_pos = xform.apply_point(local_pos);
        let (rot, flip) = xform.apply_text_orient(text.rot, text.flip);
        let centred = text_centred(&text.props);
        let font_size = text_font_size(text.xscale, text.yscale) * text_scale;
        let item = DrawItem::Text {
            content: content.clone(),
            pos: world_pos,
            rot,
            flip,
            centred,
            font_size,
            layer: text.layer,
            color: Color::rgb(0, 0, 0),
        };
        if let Some(bounds) = draw_item_bounds(&item) {
            out.push(InstanceLabelBox {
                text_idx,
                template: text.text.clone(),
                content,
                bounds,
                anchor: world_pos,
                rot,
                flip,
                centred,
                font_size,
            });
        }
    }
    out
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

/// Whether an xschem boolean property value is true (`true` or `1`).
fn prop_is_true(value: &str) -> bool {
    let v = value.trim();
    v.eq_ignore_ascii_case("true") || v == "1"
}

/// Whether a symbol text shows a parameter of the placed instance rather than its name: it
/// substitutes some `@` attribute other than the name.
#[must_use]
pub fn is_parameter_text(template: &str) -> bool {
    let t = template.trim();
    t.contains('@') && !matches!(t, "@name" | "@spiceprefix@name" | "@lab" | "@symname")
}

pub use lunarschem_core::text_metrics::text_font_size;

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
            let arc = lunarschem_core::Arc {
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
            centred,
            font_size,
            ..
        } => {
            let width = measure_text_width(content, *font_size);
            let height = measure_text_height(content, *font_size);
            let (display_rot, x_shift, y_shift) =
                readable_text_layout(*rot, *flip, *centred, width, height);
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

/// How the `hcenter` and `vcenter` attributes of a text place it.
fn text_centred(props: &Properties) -> Centred {
    let set = |name| props.get(name).is_some_and(prop_is_true);
    Centred {
        x: set("hcenter"),
        y: set("vcenter"),
    }
}

/// Transform an arc's start angle by an instance `(rot, flip)`.
#[must_use]
pub fn transform_arc_start_angle(start_deg: f64, sweep_deg: f64, rot: Rotation, flip: bool) -> f64 {
    Transform2d::new(Point::new(0.0, 0.0), rot, flip).apply_arc_start_angle(start_deg, sweep_deg)
}
