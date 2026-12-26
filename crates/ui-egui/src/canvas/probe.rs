// SPDX-License-Identifier: GPL-3.0-or-later
//! Interactive schematic probing resolution and visual overlays for `Probe [P]` mode:
//! single-ended node voltage (`V(net)`), differential net-to-net (`V(a) - V(b)`),
//! current clamp on 2-terminal devices (`I(dev)`) and multi-pin terminals (`I(dev:pin)`),
//! and `Alt+Click` instantaneous device power dissipation (`P(dev)`).

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use lunarschem_core::{
    Document, Instance, InstanceDrillKind, Point, Symbol, classify_instance_drill,
};
use lunarschem_render::{
    BoundingBox, Camera2d, HasBounds, IndexedScene, SymbolResolver, symbol_body_bounds,
    transform_symbol_point,
};

use crate::app::types::UiConnectivityCache;
use crate::canvas::paint::{paint_dashed_or_solid_segment, to_pos2};
use crate::canvas::snap::{HitTarget, hit_test_indexed};

/// High-level probe action emitted by interactive `Probe [P]` canvas gestures or Inspector buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeRequest {
    Voltage {
        net: String,
        new_pane: bool,
    },
    Differential {
        net_a: String,
        net_b: String,
        new_pane: bool,
    },
    Current {
        expr: String,
        label: String,
        new_pane: bool,
    },
    Power {
        expr: String,
        label: String,
        new_pane: bool,
    },
}

/// Active primary-drag state when dragging a differential voltage probe from net A toward net B.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeDiffDrag {
    pub net_a: String,
    pub start_world: Point,
    pub current_world: Point,
}

/// Resolved hover/click probe target under the pointer in `Probe [P]` mode.
#[derive(Debug, Clone, PartialEq)]
pub enum ProbeTarget {
    Voltage {
        net: String,
    },
    CurrentDevice {
        instance_idx: usize,
        name: String,
        from_world: Point,
        to_world: Point,
        center_world: Point,
    },
    CurrentPin {
        instance_idx: usize,
        name: String,
        pin_name: String,
        expr: String,
        pin_world: Point,
        body_center: Point,
    },
    PowerDevice {
        instance_idx: usize,
        name: String,
        center_world: Point,
        expr: String,
        label: String,
    },
}

/// Returns `true` if `net` represents SPICE reference ground (`0` or `GND`).
#[must_use]
pub fn is_ground_net(net: &str) -> bool {
    let t = net.trim();
    t.eq_ignore_ascii_case("0") || t.eq_ignore_ascii_case("gnd")
}

/// Returns `true` when instance `idx` is a multi-terminal electrical device (not a label/port/power rail).
#[must_use]
pub fn is_electrical_device(
    inst: &Instance,
    sym: &Symbol,
    conn: &UiConnectivityCache,
    instance_idx: usize,
) -> bool {
    if sym.pins.len() < 2 || conn.ports.iter().any(|p| p.instance_index == instance_idx) {
        return false;
    }
    if sym.props.get("type").is_some_and(|t| {
        matches!(
            t.trim().to_ascii_lowercase().as_str(),
            "label"
                | "ipin"
                | "opin"
                | "iopin"
                | "noconn"
                | "bus_tap"
                | "title"
                | "code"
                | "code_shown"
                | "gnd"
                | "vdd"
        )
    }) {
        return false;
    }
    inst.props.get("name").is_some_and(|n| !n.trim().is_empty())
}

/// Whether `sym` is a resistor of a PDK: its first two pins are the ends `P` and `M`, in either order, and
/// a third one is what it lies on.
fn is_resistor(sym: &Symbol) -> bool {
    let kind = sym.props.get("type").map(|t| t.to_ascii_lowercase());
    let ends = [("P", "M"), ("M", "P")];
    kind.is_some_and(|t| t == "res" || t.ends_with("resistor"))
        && matches!(sym.pins.as_slice(), [a, b, ..] if ends.iter().any(|(p, m)| {
            a.name.eq_ignore_ascii_case(p) && b.name.eq_ignore_ascii_case(m)
        }))
}

/// The current into pin `pin_idx` of device `name`. What goes in at one end of a resistor comes out at the
/// other, and the simulator saves it once, from the first pin to the second.
#[must_use]
pub fn pin_current_expr(name: &str, sym: &Symbol, pin_idx: usize) -> String {
    match pin_idx {
        0 if is_resistor(sym) => format!("i({name})"),
        1 if is_resistor(sym) => format!("-i({name})"),
        _ => {
            let pin = sym.pins.get(pin_idx).map_or("", |p| p.name.as_str());
            format!("i({name}:{pin})")
        }
    }
}

/// Build an instantaneous power dissipation expression `P(name)` and its legend label.
#[must_use]
pub fn build_power_expr(
    instance_idx: usize,
    name: &str,
    sym: &Symbol,
    conn: &UiConnectivityCache,
) -> Option<(String, String)> {
    let label = format!("P({name})");
    if sym.pins.len() == 2 || is_resistor(sym) {
        let net_a = conn
            .pin_to_net
            .iter()
            .find(|p| p.instance_index == instance_idx && p.pin_index == 0)
            .map(|p| p.net.as_str())?;
        let net_b = conn
            .pin_to_net
            .iter()
            .find(|p| p.instance_index == instance_idx && p.pin_index == 1)
            .map(|p| p.net.as_str())?;
        let expr = match (is_ground_net(net_a), is_ground_net(net_b)) {
            (true, true) => return None,
            (false, true) => format!("v({net_a}) * i({name})"),
            (true, false) => format!("-v({net_b}) * i({name})"),
            (false, false) => format!("(v({net_a}) - v({net_b})) * i({name})"),
        };
        return Some((expr, label));
    }

    let nets = sym.pins.iter().enumerate().filter_map(|(pin_idx, pin)| {
        let mut bindings = conn.pin_to_net.iter();
        let binding =
            bindings.find(|p| p.instance_index == instance_idx && p.pin_index == pin_idx)?;
        Some((pin.name.as_str(), binding.net.as_str()))
    });
    let nets: Vec<_> = nets.collect();
    pins_power(name, &nets).map(|expr| (expr, label))
}

/// The power of a device from the nets of its `pins`, given as `(pin, net)`.
fn pins_power(name: &str, pins: &[(&str, &str)]) -> Option<String> {
    let net_at = |pin: &str| {
        let mut pins = pins.iter();
        pins.find(|(p, _)| p.eq_ignore_ascii_case(pin))
            .map(|(_, net)| *net)
    };
    if let (Some(drain), Some(source), Some(_)) = (net_at("D"), net_at("S"), net_at("G")) {
        // ngspice turns the sign of every current of a p-channel device around, and has none but the
        // drain's for many models. Drain voltage and current always have the same direction, so the
        // power of the channel is their product without a sign, whichever type it is.
        let across = match (is_ground_net(drain), is_ground_net(source)) {
            (true, true) => return None,
            (false, true) => format!("v({drain})"),
            (true, false) => format!("v({source})"),
            (false, false) => format!("(v({drain}) - v({source}))"),
        };
        return Some(format!("abs({across} * i({name}:D))"));
    }
    let terms = pins.iter().filter(|(_, net)| !is_ground_net(net));
    let terms: Vec<String> = terms
        .map(|(pin, net)| format!("v({net}) * i({name}:{pin})"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" + "))
}

/// Convert a resolved [`ProbeTarget`] into an executable [`ProbeRequest`].
#[must_use]
pub fn probe_target_to_request(target: &ProbeTarget, new_pane: bool) -> ProbeRequest {
    match target {
        ProbeTarget::Voltage { net } => ProbeRequest::Voltage {
            net: net.clone(),
            new_pane,
        },
        ProbeTarget::CurrentDevice { name, .. } => ProbeRequest::Current {
            expr: format!("i({name})"),
            label: format!("I({name})"),
            new_pane,
        },
        ProbeTarget::CurrentPin {
            name,
            pin_name,
            expr,
            ..
        } => ProbeRequest::Current {
            expr: expr.clone(),
            label: format!("I({name}:{pin_name})"),
            new_pane,
        },
        ProbeTarget::PowerDevice { expr, label, .. } => ProbeRequest::Power {
            expr: expr.clone(),
            label: label.clone(),
            new_pane,
        },
    }
}

/// Resolve the connected net name under a geometric [`HitTarget`] (wire, port, or nearest pin).
pub(crate) fn resolve_hit_net(
    hit: HitTarget,
    world_pt: Point,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    conn: &UiConnectivityCache,
) -> Option<String> {
    match hit {
        HitTarget::Wire(idx) => conn.wire_to_net.get(&idx.to_string()).cloned(),
        HitTarget::Instance(idx) => {
            if let Some(port) = conn.ports.iter().find(|p| p.instance_index == idx) {
                return Some(port.net.clone());
            }
            let matching: Vec<_> = conn
                .pin_to_net
                .iter()
                .filter(|pn| pn.instance_index == idx)
                .collect();
            if matching.len() == 1 {
                return matching.first().map(|pn| pn.net.clone());
            }
            let sch = doc.as_schematic()?;
            let inst = sch.instances.get(idx)?;
            let sym = inst
                .embedded_symbol
                .as_ref()
                .or_else(|| resolver.resolve_symbol(&inst.symbol))?;
            let mut best: Option<(f64, &str)> = None;
            for pn in matching {
                if let Some(pin) = sym.pins.get(pn.pin_index) {
                    let wp = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
                    let dx = wp.x - world_pt.x;
                    let dy = wp.y - world_pt.y;
                    let d2 = dx * dx + dy * dy;
                    if best.is_none_or(|(b, _)| d2 < b) {
                        best = Some((d2, pn.net.as_str()));
                    }
                }
            }
            best.map(|(_, net)| net.to_owned())
        }
        HitTarget::Pin(_)
        | HitTarget::InstanceLabel(_, _)
        | HitTarget::Line(_)
        | HitTarget::Rect(_)
        | HitTarget::Arc(_)
        | HitTarget::Polygon(_)
        | HitTarget::Text(_)
        | HitTarget::None => None,
    }
}

/// Whether `inst` holds a sheet or HDL module of its own. The simulator saves no current for such
/// a block, so its pins are probed for voltage and a click on its body selects it.
pub(crate) fn is_hierarchical_block(inst: &Instance, resolver: &dyn SymbolResolver) -> bool {
    matches!(
        classify_instance_drill(inst, resolver),
        InstanceDrillKind::Subcircuit | InstanceDrillKind::HdlBlock
    )
}

/// Resolve what object under `world_pt` would be probed in `Probe [P]` mode.
#[must_use]
pub fn resolve_probe_target(
    indexed: &IndexedScene,
    world_pt: Point,
    zoom: f64,
    alt_held: bool,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    conn: &UiConnectivityCache,
) -> Option<ProbeTarget> {
    let Document::Schematic(sch) = doc else {
        return None;
    };
    let tol_world = 14.0 / zoom.max(0.05);
    let hit = hit_test_indexed(indexed, doc, resolver, world_pt, tol_world);

    if alt_held {
        if let HitTarget::Instance(idx) = hit
            && let Some(inst) = sch.instances.get(idx)
            && let Some(sym) = inst
                .embedded_symbol
                .as_ref()
                .or_else(|| resolver.resolve_symbol(&inst.symbol))
            && is_electrical_device(inst, sym, conn, idx)
            && let Some(name) = inst
                .props
                .get("name")
                .map(str::trim)
                .filter(|n| !n.is_empty())
            && let Some((expr, label)) = build_power_expr(idx, name, sym, conn)
        {
            return Some(ProbeTarget::PowerDevice {
                instance_idx: idx,
                name: name.to_owned(),
                center_world: device_center(inst, sym),
                expr,
                label,
            });
        }
        return None;
    }

    // 1. Prefer snapping onto a pin of a 3+ terminal device so terminal current is easy to grab.
    let mut best_pin: Option<(f64, usize, usize, ProbeTarget)> = None;
    if let Some(pin_query) = BoundingBox::from_point(world_pt).map(|b| b.pad(tol_world)) {
        indexed.pin_bvh.query_box(pin_query, |_, entry| {
            let Some(inst) = sch.instances.get(entry.instance_idx) else {
                return;
            };
            let Some(sym) = inst
                .embedded_symbol
                .as_ref()
                .or_else(|| resolver.resolve_symbol(&inst.symbol))
            else {
                return;
            };
            if sym.pins.len() < 3 || !is_electrical_device(inst, sym, conn, entry.instance_idx) {
                return;
            }
            let Some(pin) = sym.pins.get(entry.pin_idx) else {
                return;
            };
            let Some(name) = inst
                .props
                .get("name")
                .map(str::trim)
                .filter(|n| !n.is_empty())
            else {
                return;
            };
            let dist = (entry.pos.x - world_pt.x).hypot(entry.pos.y - world_pt.y);
            if dist <= tol_world
                && best_pin.as_ref().is_none_or(|(d, bi, bp, _)| {
                    dist < *d || (dist == *d && (entry.instance_idx, entry.pin_idx) < (*bi, *bp))
                })
            {
                if is_hierarchical_block(inst, resolver) {
                    if let Some(pin_net) = conn.pin_to_net.iter().find(|p| {
                        p.instance_index == entry.instance_idx && p.pin_index == entry.pin_idx
                    }) {
                        let net = pin_net.net.clone();
                        let target = ProbeTarget::Voltage { net };
                        best_pin = Some((dist, entry.instance_idx, entry.pin_idx, target));
                    }
                    return;
                }
                let center = device_center(inst, sym);
                best_pin = Some((
                    dist,
                    entry.instance_idx,
                    entry.pin_idx,
                    ProbeTarget::CurrentPin {
                        instance_idx: entry.instance_idx,
                        name: name.to_owned(),
                        pin_name: pin.name.clone(),
                        expr: pin_current_expr(name, sym, entry.pin_idx),
                        pin_world: entry.pos,
                        body_center: center,
                    },
                ));
            }
        });
    }
    if let Some((_, _, _, target)) = best_pin {
        return Some(target);
    }

    // 2. Dispatch geometric hit on wire vs. electrical component vs. non-device annotation.
    match hit {
        HitTarget::Wire(idx) => conn
            .wire_to_net
            .get(&idx.to_string())
            .cloned()
            .map(|net| ProbeTarget::Voltage { net }),
        HitTarget::Instance(idx) => {
            let inst = sch.instances.get(idx)?;
            let sym = inst
                .embedded_symbol
                .as_ref()
                .or_else(|| resolver.resolve_symbol(&inst.symbol))?;
            if !is_electrical_device(inst, sym, conn, idx) {
                return resolve_hit_net(hit, world_pt, doc, resolver, conn)
                    .map(|net| ProbeTarget::Voltage { net });
            }
            if is_hierarchical_block(inst, resolver) {
                return None;
            }
            let name = inst
                .props
                .get("name")
                .map(str::trim)
                .filter(|n| !n.is_empty())?
                .to_owned();
            if let (2, Some(p0), Some(p1)) = (sym.pins.len(), sym.pins.first(), sym.pins.get(1)) {
                let from_world = transform_symbol_point(p0.pos, inst.pos, inst.rot, inst.flip);
                let to_world = transform_symbol_point(p1.pos, inst.pos, inst.rot, inst.flip);
                let center_world = Point::new(
                    (from_world.x + to_world.x) * 0.5,
                    (from_world.y + to_world.y) * 0.5,
                );
                Some(ProbeTarget::CurrentDevice {
                    instance_idx: idx,
                    name,
                    from_world,
                    to_world,
                    center_world,
                })
            } else {
                let center = device_center(inst, sym);
                let (pin_idx, nearest_pin) =
                    sym.pins.iter().enumerate().min_by(|(_, a), (_, b)| {
                        let wa = transform_symbol_point(a.pos, inst.pos, inst.rot, inst.flip);
                        let wb = transform_symbol_point(b.pos, inst.pos, inst.rot, inst.flip);
                        let da = (wa.x - world_pt.x).hypot(wa.y - world_pt.y);
                        let db = (wb.x - world_pt.x).hypot(wb.y - world_pt.y);
                        da.total_cmp(&db)
                    })?;
                let pin_world =
                    transform_symbol_point(nearest_pin.pos, inst.pos, inst.rot, inst.flip);
                Some(ProbeTarget::CurrentPin {
                    instance_idx: idx,
                    expr: pin_current_expr(&name, sym, pin_idx),
                    name,
                    pin_name: nearest_pin.name.clone(),
                    pin_world,
                    body_center: center,
                })
            }
        }
        HitTarget::Pin(_)
        | HitTarget::InstanceLabel(_, _)
        | HitTarget::Line(_)
        | HitTarget::Rect(_)
        | HitTarget::Arc(_)
        | HitTarget::Polygon(_)
        | HitTarget::Text(_)
        | HitTarget::None => None,
    }
}

fn device_center(inst: &Instance, sym: &Symbol) -> Point {
    if let Some(wb) = symbol_body_bounds(sym)
        .or_else(|| sym.bounds())
        .and_then(|b| b.transform(inst.pos, inst.rot, inst.flip))
    {
        return wb.center();
    }
    if sym.pins.is_empty() {
        return inst.pos;
    }
    let mut sx = 0.0;
    let mut sy = 0.0;
    for pin in &sym.pins {
        let wp = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
        sx += wp.x;
        sy += wp.y;
    }
    let n = sym.pins.len() as f64;
    Point::new(sx / n, sy / n)
}

fn scaled_badge_font_size(painter: &egui::Painter) -> f32 {
    let style = painter.ctx().style();
    (egui::TextStyle::Monospace.resolve(&style).size * 0.80).clamp(10.0, 14.0)
}

/// Paint a custom schematic probe cursor anchored with its tip at `tip`.
/// Shows a voltage stylus by default, a current-clamp icon over pins/devices, and a
/// thermometer/power probe when holding Alt or hovering a power target.
pub(crate) fn paint_probe_cursor_icon(
    painter: &egui::Painter,
    tip: Pos2,
    target: Option<&ProbeTarget>,
    alt_held: bool,
) {
    let outline = Color32::from_rgba_unmultiplied(0x10, 0x12, 0x16, 220);
    let metal = Color32::from_rgb(0xe2, 0xe8, 0xf0);
    let highlight = Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 180);

    match target {
        Some(ProbeTarget::CurrentDevice { .. } | ProbeTarget::CurrentPin { .. }) => {
            let emerald = Color32::from_rgb(0x10, 0xb9, 0x81);
            let center = Pos2::new(tip.x + 8.0, tip.y + 8.0);
            let r = 6.5_f32;
            // Open current-clamp jaws around center, with handle extending down-right.
            let mut jaw = Vec::with_capacity(14);
            for i in 0..=12 {
                let t = f32::from(i as u8) / 12.0;
                let a = -0.35 * std::f32::consts::PI + t * 1.65 * std::f32::consts::PI;
                jaw.push(Pos2::new(center.x + r * a.cos(), center.y + r * a.sin()));
            }
            painter.add(egui::Shape::line(
                jaw.clone(),
                Stroke::new(4.2_f32, outline),
            ));
            painter.add(egui::Shape::line(jaw, Stroke::new(2.2_f32, emerald)));
            let h0 = Pos2::new(center.x + 4.5, center.y + 4.5);
            let h1 = Pos2::new(center.x + 12.5, center.y + 12.5);
            painter.line_segment([h0, h1], Stroke::new(5.0_f32, outline));
            painter.line_segment([h0, h1], Stroke::new(3.0_f32, emerald));
            // Precision hotspot dot right at pointer tip.
            painter.circle_filled(tip, 2.5, outline);
            painter.circle_filled(tip, 1.4, metal);
        }
        Some(ProbeTarget::PowerDevice { .. }) => {
            paint_power_probe_cursor(painter, tip, outline, metal, highlight);
        }
        _ if alt_held => {
            paint_power_probe_cursor(painter, tip, outline, metal, highlight);
        }
        _ => {
            // Classic angled voltage probe stylus with its metallic needle tip at `tip`.
            let amber = Color32::from_rgb(0xf5, 0x9e, 0x0b);
            let collar = Pos2::new(tip.x + 5.5, tip.y + 5.5);
            let grip_end = Pos2::new(tip.x + 15.5, tip.y + 15.5);
            let lead_mid = Pos2::new(tip.x + 19.5, tip.y + 17.0);
            let lead_end = Pos2::new(tip.x + 21.5, tip.y + 13.5);

            // Soft lead tail
            painter.add(egui::Shape::line(
                vec![grip_end, lead_mid, lead_end],
                Stroke::new(3.0_f32, outline),
            ));
            painter.add(egui::Shape::line(
                vec![grip_end, lead_mid, lead_end],
                Stroke::new(1.5_f32, amber),
            ));
            // Insulated probe barrel
            painter.line_segment([collar, grip_end], Stroke::new(6.2_f32, outline));
            painter.line_segment([collar, grip_end], Stroke::new(4.0_f32, amber));
            painter.line_segment(
                [
                    Pos2::new(collar.x + 1.5, collar.y + 0.5),
                    Pos2::new(grip_end.x - 1.5, grip_end.y - 2.5),
                ],
                Stroke::new(1.0_f32, highlight),
            );
            // Metallic probe needle
            painter.line_segment([tip, collar], Stroke::new(3.4_f32, outline));
            painter.line_segment([tip, collar], Stroke::new(1.7_f32, metal));
            painter.circle_filled(tip, 1.3, metal);
        }
    }
}

fn paint_power_probe_cursor(
    painter: &egui::Painter,
    tip: Pos2,
    outline: Color32,
    metal: Color32,
    highlight: Color32,
) {
    let rose = Color32::from_rgb(0xf4, 0x3f, 0x5e);
    let stem_top = Pos2::new(tip.x + 4.5, tip.y + 4.5);
    let bulb = Pos2::new(tip.x + 14.5, tip.y + 14.5);
    painter.line_segment([tip, stem_top], Stroke::new(3.2_f32, outline));
    painter.line_segment([tip, stem_top], Stroke::new(1.5_f32, metal));
    painter.line_segment([stem_top, bulb], Stroke::new(5.6_f32, outline));
    painter.line_segment([stem_top, bulb], Stroke::new(3.2_f32, rose));
    painter.circle_filled(bulb, 4.6, outline);
    painter.circle_filled(bulb, 3.2, rose);
    painter.circle_filled(Pos2::new(bulb.x - 1.0, bulb.y - 1.0), 1.0, highlight);
}

/// Paint voltage/current-clamp/power hover indicators for `target`.
pub(crate) fn paint_probe_target_overlay(
    painter: &egui::Painter,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    conn: &UiConnectivityCache,
    target: &ProbeTarget,
    cursor_world: Point,
    camera: &Camera2d,
) {
    let font_size = scaled_badge_font_size(painter);
    let sp = to_pos2(camera.world_to_screen(cursor_world));
    match target {
        ProbeTarget::Voltage { net } => {
            let probe_col = Color32::from_rgb(0xf5, 0x9e, 0x0b);
            paint_net_wires(painter, doc, conn, net, camera, probe_col);
            paint_probe_pill(
                painter,
                Pos2::new(sp.x + 12.0, sp.y - 20.0),
                &format!("V({net})"),
                probe_col,
                Color32::from_rgb(0xfb, 0xbf, 0x24),
                font_size,
            );
        }
        ProbeTarget::CurrentDevice {
            instance_idx,
            name,
            from_world,
            to_world,
            center_world,
        } => {
            let emerald = Color32::from_rgb(0x10, 0xb9, 0x81);
            paint_instance_tint(painter, doc, resolver, *instance_idx, camera, emerald);
            let s_from = to_pos2(camera.world_to_screen(*from_world));
            let s_to = to_pos2(camera.world_to_screen(*to_world));
            let s_center = to_pos2(camera.world_to_screen(*center_world));
            paint_current_clamp(painter, s_center, 10.0, emerald);
            paint_direction_arrow(painter, s_from, s_to, s_center, 11.0, emerald);
            paint_probe_pill(
                painter,
                Pos2::new(sp.x + 14.0, sp.y - 22.0),
                &format!("I({name})"),
                emerald,
                Color32::from_rgb(0x6e, 0xe7, 0xb7),
                font_size,
            );
        }
        ProbeTarget::CurrentPin {
            instance_idx,
            name,
            pin_name,
            pin_world,
            body_center,
            ..
        } => {
            let emerald = Color32::from_rgb(0x10, 0xb9, 0x81);
            paint_instance_tint(painter, doc, resolver, *instance_idx, camera, emerald);
            let s_pin = to_pos2(camera.world_to_screen(*pin_world));
            let s_center = to_pos2(camera.world_to_screen(*body_center));
            paint_current_clamp(painter, s_pin, 7.5, emerald);
            paint_direction_arrow(painter, s_pin, s_center, s_pin, 9.0, emerald);
            paint_probe_pill(
                painter,
                Pos2::new(sp.x + 14.0, sp.y - 22.0),
                &format!("I({name}:{pin_name})"),
                emerald,
                Color32::from_rgb(0x6e, 0xe7, 0xb7),
                font_size,
            );
        }
        ProbeTarget::PowerDevice {
            instance_idx,
            label,
            ..
        } => {
            let rose = Color32::from_rgb(0xf4, 0x3f, 0x5e);
            paint_instance_tint(painter, doc, resolver, *instance_idx, camera, rose);
            paint_probe_pill(
                painter,
                Pos2::new(sp.x + 14.0, sp.y - 22.0),
                label,
                rose,
                Color32::from_rgb(0xfd, 0xa4, 0xaf),
                font_size,
            );
        }
    }
}

/// Paint dual-wire highlights and differential `+`/`-` leads during a net-to-net probe drag.
pub(crate) fn paint_probe_diff_drag_overlay(
    painter: &egui::Painter,
    doc: &Document,
    conn: &UiConnectivityCache,
    drag: &ProbeDiffDrag,
    hovered_net_b: Option<&str>,
    camera: &Camera2d,
) {
    let font_size = scaled_badge_font_size(painter);
    let col_pos = Color32::from_rgb(0xef, 0x44, 0x44);
    let col_neg = Color32::from_rgb(0x38, 0xbd, 0xf8);
    let col_muted = Color32::from_rgb(0x94, 0xa3, 0xb8);

    paint_net_wires(painter, doc, conn, &drag.net_a, camera, col_pos);
    let s_start = to_pos2(camera.world_to_screen(drag.start_world));
    let s_curr = to_pos2(camera.world_to_screen(drag.current_world));
    paint_dashed_or_solid_segment(
        painter,
        s_start,
        s_curr,
        Stroke::new(1.8_f32, col_pos),
        Some(6.0),
        1.0,
    );
    paint_polarity_marker(painter, s_start, "+", col_pos, font_size);

    if let Some(nb) = hovered_net_b
        && !nb.eq_ignore_ascii_case(&drag.net_a)
    {
        paint_net_wires(painter, doc, conn, nb, camera, col_neg);
        paint_polarity_marker(painter, s_curr, "-", col_neg, font_size);
        paint_probe_pill(
            painter,
            Pos2::new(s_curr.x + 14.0, s_curr.y - 24.0),
            &format!("V({}) - V({nb})", drag.net_a),
            col_neg,
            Color32::from_rgb(0xba, 0xe6, 0xfd),
            font_size,
        );
    } else {
        paint_polarity_marker(painter, s_curr, "-", col_muted, font_size);
        paint_probe_pill(
            painter,
            Pos2::new(s_curr.x + 14.0, s_curr.y - 24.0),
            &format!("V({}) - ? (drag to ref net)", drag.net_a),
            col_pos,
            Color32::from_rgb(0xfe, 0xca, 0xca),
            font_size,
        );
    }
}

fn paint_net_wires(
    painter: &egui::Painter,
    doc: &Document,
    conn: &UiConnectivityCache,
    net_name: &str,
    camera: &Camera2d,
    color: Color32,
) {
    let Some(sch) = doc.as_schematic() else {
        return;
    };
    let glow = Stroke::new(4.0_f32, color.linear_multiply(0.45));
    let core = Stroke::new(2.0_f32, color);
    for (wire_idx_str, w_net) in &conn.wire_to_net {
        if w_net == net_name
            && let Ok(idx) = wire_idx_str.parse::<usize>()
            && let Some(wire) = sch.wires.get(idx)
        {
            let sa = to_pos2(camera.world_to_screen(wire.a));
            let sb = to_pos2(camera.world_to_screen(wire.b));
            painter.line_segment([sa, sb], glow);
            painter.line_segment([sa, sb], core);
        }
    }
}

fn paint_instance_tint(
    painter: &egui::Painter,
    doc: &Document,
    resolver: &dyn SymbolResolver,
    instance_idx: usize,
    camera: &Camera2d,
    color: Color32,
) {
    let Some(sch) = doc.as_schematic() else {
        return;
    };
    let Some(inst) = sch.instances.get(instance_idx) else {
        return;
    };
    let sym = inst
        .embedded_symbol
        .as_ref()
        .or_else(|| resolver.resolve_symbol(&inst.symbol));
    let Some(wb) = sym
        .and_then(|s| symbol_body_bounds(s).or_else(|| s.bounds()))
        .and_then(|b| b.transform(inst.pos, inst.rot, inst.flip))
        .or_else(|| BoundingBox::from_point(inst.pos).map(|b| b.pad(10.0)))
    else {
        return;
    };
    let Some(sb) = camera.world_to_screen_bounds(&wb) else {
        return;
    };
    let rect = Rect::from_min_max(to_pos2(sb.min), to_pos2(sb.max)).expand(4.0);
    painter.rect(
        rect,
        CornerRadius::same(4),
        color.linear_multiply(0.12),
        Stroke::new(1.5_f32, color),
        StrokeKind::Outside,
    );
}

fn paint_current_clamp(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    // Open circular clamp ring (270 degrees, gap facing upper-right) + inner center dot.
    let steps = 18usize;
    let start_angle = 0.35_f32;
    let sweep = std::f32::consts::TAU * 0.78;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let theta = start_angle + sweep * (i as f32) / (steps as f32);
        pts.push(Pos2::new(
            center.x + radius * theta.cos(),
            center.y + radius * theta.sin(),
        ));
    }
    painter.add(Shape::line(pts, Stroke::new(2.0_f32, color)));
    painter.circle_filled(center, 2.2, color);
}

fn paint_direction_arrow(
    painter: &egui::Painter,
    from: Pos2,
    to: Pos2,
    anchor: Pos2,
    offset_perp: f32,
    color: Color32,
) {
    let delta = to - from;
    let len = delta.length();
    let dir = if len > 1.0 {
        delta / len
    } else {
        Vec2::new(0.0, 1.0)
    };
    let perp = Vec2::new(-dir.y, dir.x);
    let mid = anchor + perp * offset_perp;
    let tail = mid - dir * 10.0;
    let tip = mid + dir * 10.0;
    let stroke = Stroke::new(1.8_f32, color);
    painter.line_segment([tail, tip], stroke);
    painter.line_segment([tip, tip - dir * 5.0 + perp * 3.5], stroke);
    painter.line_segment([tip, tip - dir * 5.0 - perp * 3.5], stroke);
}

fn paint_polarity_marker(
    painter: &egui::Painter,
    center: Pos2,
    symbol: &str,
    color: Color32,
    font_size: f32,
) {
    painter.circle_filled(
        center,
        8.0,
        Color32::from_rgba_unmultiplied(20, 24, 34, 235),
    );
    painter.circle_stroke(center, 8.0, Stroke::new(1.6_f32, color));
    painter.text(
        center,
        Align2::CENTER_CENTER,
        symbol,
        FontId::monospace(font_size),
        color,
    );
}

fn paint_probe_pill(
    painter: &egui::Painter,
    min_pos: Pos2,
    text: &str,
    border_col: Color32,
    text_col: Color32,
    font_size: f32,
) {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        FontId::monospace(font_size),
        Color32::WHITE,
    );
    let pad = Vec2::new(6.0, 3.0);
    let rect = Rect::from_min_size(min_pos, galley.size() + pad * 2.0);
    painter.rect(
        rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(24, 28, 38, 230),
        Stroke::new(1.0_f32, border_col),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, text_col);
}

#[cfg(test)]
mod tests {
    use lunarwave::expr::resolve_trace_signal;
    use lunarwave::{Plot, ScaleMode, Signal, SignalData, SignalKind};

    use lunarschem_core::{Pin, PinDirection, Point, Symbol};

    use super::{is_resistor, pin_current_expr, pins_power};

    /// The power that the formula gives for one operating point.
    fn power(pins: &[(&str, &str)], saved: &[(&str, f64)]) -> Result<f64, String> {
        let signals = saved.iter().map(|(name, value)| {
            let kind = if name.starts_with('v') {
                SignalKind::Voltage
            } else {
                SignalKind::Current
            };
            Signal::new_real(*name, kind, vec![*value])
        });
        let plot = Plot {
            title: String::new(),
            plot_name: "Operating Point".to_owned(),
            date: String::new(),
            x_index: 0,
            default_x_scale: ScaleMode::Linear,
            signals: signals.collect(),
            corner: None,
            source_points: None,
            downsampled: false,
            digital: Vec::new(),
        };
        let expr = pins_power("Q1", pins).ok_or("no formula")?;
        let signal = resolve_trace_signal(&plot, &expr).map_err(|e| format!("{expr}: {e}"))?;
        match signal.data {
            SignalData::Real(v) => v.first().copied().ok_or_else(|| "empty".to_owned()),
            _ => Err("not real".to_owned()),
        }
    }

    /// The currents are what ngspice saves for these devices. Ammeters at the pins gave the powers.
    #[test]
    fn power_is_what_the_device_takes_whatever_its_type() -> Result<(), String> {
        let fet = [("D", "d"), ("G", "g"), ("S", "s"), ("B", "b")];
        let cases = [
            // n-channel, 1 V on the drain and 0.1 V on the source.
            ("nmos", 1.0, 0.1, 3.61e-5, 3.61e-5 * 0.9),
            // p-channel with its source at 1.8 V: ngspice gives the drain current as positive.
            ("pmos", 1.0, 1.8, 6.5e-5, 6.5e-5 * 0.8),
            // Drain and source the other way around.
            ("nmos, reversed", 0.1, 1.0, -3.61e-5, 3.61e-5 * 0.9),
        ];
        for (what, d, s, id, expected) in cases {
            let saved = [
                ("v(d)", d),
                ("v(s)", s),
                ("i(@q1[id])", id),
                ("i(@q1[is])", 0.0),
            ];
            let found = power(&fet, &saved)?;
            assert!((found - expected).abs() < 1e-12, "{what}: {found}");
        }
        // The source of an n-channel device, or the drain of a p-channel one, on ground.
        let low_side = [("D", "d"), ("G", "g"), ("S", "GND"), ("B", "GND")];
        let found = power(&low_side, &[("v(d)", 1.0), ("i(@q1[id])", 2e-3)])?;
        assert!((found - 2e-3).abs() < 1e-12, "{found}");
        // A pnp with its emitter at 1.8 V, base at 1.15 V and collector on ground.
        let pnp = [("C", "0"), ("B", "b"), ("E", "e")];
        let saved = [
            ("v(b)", 1.15),
            ("v(e)", 1.8),
            ("i(@q1[ib])", -8.2e-8),
            ("i(@q1[ie])", 8.29e-6),
        ];
        let expected = 1.8 * 8.29e-6 - 1.15 * 8.2e-8;
        let found = power(&pnp, &saved)?;
        assert!((found - expected).abs() < 1e-12, "{found}");
        assert_eq!(
            pins_power("M1", &[("D", "0"), ("G", "g"), ("S", "0")]),
            None
        );
        Ok(())
    }

    /// SKY130 and GF180 list `M` first and IHP `P`: the sign follows the order, not the name.
    #[test]
    fn a_resistor_has_one_current_with_a_sign_for_each_end() {
        let symbol = |kind: &str, pins: &[&str]| {
            let mut sym = Symbol::default();
            sym.props.set("type", kind);
            sym.pins = pins
                .iter()
                .map(|name| Pin::new(*name, PinDirection::InOut, Point::new(0.0, 0.0)))
                .collect();
            sym
        };
        let sky = symbol("high_precision_poly_resistor", &["M", "P", "B"]);
        let ihp = symbol("res", &["P", "M"]);
        let fet = symbol("nmos", &["D", "G", "S", "B"]);
        for (sym, pin, expr) in [
            (&sky, 0, "i(R1)"),
            (&sky, 1, "-i(R1)"),
            (&sky, 2, "i(R1:B)"),
            (&ihp, 1, "-i(R1)"),
            (&fet, 1, "i(R1:G)"),
        ] {
            assert_eq!(pin_current_expr("R1", sym, pin), expr);
        }
        assert!(!is_resistor(&symbol("res", &["A", "B"])));
    }
}
