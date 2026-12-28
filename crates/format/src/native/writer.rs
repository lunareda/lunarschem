// SPDX-License-Identifier: GPL-3.0-or-later
//! Writer serializing LunarSchem's canonical [`core`] domain model into
//! native `.lsym` / `.lsch` S-expression text.
//!
//! Each electrical or graphic primitive is emitted on a single indented line
//! inside `(lunarschem_sym ...)` or `(lunarschem_sch ...)` so schematic changes
//! produce clean line-by-line `git diff`s.

use std::fmt::Write;

use lunarschem_core::{
    Arc, Document, Graphics, Instance, LayerRole, Pin, Point, Polygon, Properties, Schematic,
    Symbol, Text, Wire,
};

use super::NATIVE_FORMAT_VERSION;
use super::s_exp::{is_bare_atom, write_quoted};

/// Serialize a canonical [`Symbol`] into native `.lsym` S-expression text.
#[must_use]
pub fn write_symbol(sym: &Symbol) -> String {
    let mut out = String::new();
    write_symbol_form(&mut out, sym, true);
    out
}

/// Serialize a canonical [`Schematic`] into native `.lsch` S-expression text.
#[must_use]
pub fn write_schematic(sch: &Schematic) -> String {
    let mut out = String::new();
    out.push_str("(lunarschem_sch\n  (version ");
    out.push_str(NATIVE_FORMAT_VERSION);
    out.push_str(")\n");

    write_metadata_children(
        &mut out,
        &sch.comment,
        &sch.props,
        &sch.netlist_blocks,
        true,
    );
    if sch.wire_labels_cached {
        out.push_str("  (wire_labels \"cached\")\n");
    }
    for wire in &sch.wires {
        out.push_str("  ");
        write_wire(&mut out, wire);
        out.push('\n');
    }
    for inst in &sch.instances {
        out.push_str("  ");
        write_instance(&mut out, inst);
        out.push('\n');
    }
    write_graphics_children(&mut out, &sch.graphics, true);

    out.push_str(")\n");
    out
}

/// Serialize a canonical [`Document`] into native `.lsch` or `.lsym` text.
#[must_use]
pub fn write_document(doc: &Document) -> String {
    match doc {
        Document::Schematic(sch) => write_schematic(sch),
        Document::Symbol(sym) => write_symbol(sym),
    }
}

fn norm(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

fn push_sep(out: &mut String, multiline: bool) {
    if multiline {
        out.push_str("\n  ");
    } else {
        out.push(' ');
    }
}

fn write_symbol_form(out: &mut String, sym: &Symbol, multiline: bool) {
    out.push_str("(lunarschem_sym");
    push_sep(out, multiline);
    let _ = write!(out, "(version {NATIVE_FORMAT_VERSION})");

    write_metadata_children(
        out,
        &sym.comment,
        &sym.props,
        &sym.netlist_blocks,
        multiline,
    );
    for pin in &sym.pins {
        push_sep(out, multiline);
        write_pin(out, pin);
    }
    if multiline {
        out.push('\n');
    }
    write_graphics_children(out, &sym.graphics, multiline);

    out.push_str(if multiline { ")\n" } else { ")" });
}

fn write_metadata_children(
    out: &mut String,
    comment: &str,
    props: &Properties,
    netlist_blocks: &Properties,
    multiline: bool,
) {
    if !comment.is_empty() {
        push_sep(out, multiline);
        out.push_str("(comment ");
        write_quoted(out, comment);
        out.push(')');
    }
    for (k, v) in props.iter() {
        push_sep(out, multiline);
        write_tagged_kv(out, "prop", k, v);
    }
    for (k, v) in netlist_blocks.iter() {
        push_sep(out, multiline);
        write_tagged_kv(out, "netlist_block", k, v);
    }
}

fn write_tagged_kv(out: &mut String, tag: &str, key: &str, value: &str) {
    out.push('(');
    out.push_str(tag);
    out.push(' ');
    write_quoted(out, key);
    out.push(' ');
    write_quoted(out, value);
    out.push(')');
}

fn write_inline_props(out: &mut String, props: &Properties) {
    for (k, v) in props.iter() {
        out.push(' ');
        write_tagged_kv(out, "prop", k, v);
    }
}

fn write_layer_clause(out: &mut String, role: LayerRole) {
    out.push_str(" (layer ");
    match role {
        LayerRole::Wire => out.push_str("wire"),
        LayerRole::Text => out.push_str("text"),
        LayerRole::SymbolBody => out.push_str("symbol_body"),
        LayerRole::Pin => out.push_str("pin"),
        LayerRole::PinAnnotation => out.push_str("pin_annotation"),
        LayerRole::NetAnnotation => out.push_str("net_annotation"),
        LayerRole::SimAnnotation => out.push_str("sim_annotation"),
        LayerRole::Custom(n) => {
            let _ = write!(out, "(custom {n})");
        }
    }
    out.push(')');
}

fn write_pin(out: &mut String, pin: &Pin) {
    out.push_str("(pin ");
    write_quoted(out, &pin.name);
    out.push_str(" (dir ");
    write_quoted_if_needed(out, pin.dir.as_str());
    let _ = write!(
        out,
        ") (at {} {}) (size {} {})",
        norm(pin.pos.x),
        norm(pin.pos.y),
        norm(pin.size.x),
        norm(pin.size.y)
    );
    write_inline_props(out, &pin.props);
    out.push(')');
}

fn write_quoted_if_needed(out: &mut String, value: &str) {
    if is_bare_atom(value) {
        out.push_str(value);
    } else {
        write_quoted(out, value);
    }
}

fn write_wire(out: &mut String, wire: &Wire) {
    let _ = write!(
        out,
        "(wire (from {} {}) (to {} {})",
        norm(wire.a.x),
        norm(wire.a.y),
        norm(wire.b.x),
        norm(wire.b.y)
    );
    write_inline_props(out, &wire.props);
    out.push(')');
}

fn write_instance(out: &mut String, inst: &Instance) {
    out.push_str("(instance ");
    write_quoted(out, &inst.symbol);
    let _ = write!(
        out,
        " (at {} {}) (rot {}) (flip {})",
        norm(inst.pos.x),
        norm(inst.pos.y),
        inst.rot.degrees(),
        inst.flip
    );
    write_inline_props(out, &inst.props);
    for (&idx, &offset) in &inst.label_offsets {
        if offset.x.abs() > 1e-9 || offset.y.abs() > 1e-9 {
            let _ = write!(
                out,
                " (label_offset {idx} {} {})",
                norm(offset.x),
                norm(offset.y)
            );
        }
    }
    for &idx in &inst.hidden_labels {
        let _ = write!(out, " (hidden_label {idx})");
    }
    if let Some(raw) = &inst.raw_text {
        out.push_str(" (raw ");
        write_quoted(out, raw);
        out.push(')');
    }
    if let Some(embedded) = &inst.embedded_symbol {
        out.push_str(" (embedded_sym ");
        write_symbol_form(out, embedded, false);
        out.push(')');
    }
    out.push(')');
}

fn write_graphics_children(out: &mut String, graphics: &Graphics, multiline: bool) {
    for line in &graphics.lines {
        emit_graphic_child(out, multiline, |buf| {
            write_two_point_shape(buf, "line", line.layer, line.a, line.b, &line.props);
        });
    }
    for rect in &graphics.rects {
        emit_graphic_child(out, multiline, |buf| {
            write_two_point_shape(buf, "rect", rect.layer, rect.a, rect.b, &rect.props);
        });
    }
    for arc in &graphics.arcs {
        emit_graphic_child(out, multiline, |buf| write_arc(buf, arc));
    }
    for polygon in &graphics.polygons {
        emit_graphic_child(out, multiline, |buf| write_polygon(buf, polygon));
    }
    for text in &graphics.texts {
        emit_graphic_child(out, multiline, |buf| write_text(buf, text));
    }
}

fn emit_graphic_child(out: &mut String, multiline: bool, writer: impl FnOnce(&mut String)) {
    if multiline {
        out.push_str("  ");
    } else {
        out.push(' ');
    }
    writer(out);
    if multiline {
        out.push('\n');
    }
}

fn write_two_point_shape(
    out: &mut String,
    tag: &str,
    layer: LayerRole,
    a: Point,
    b: Point,
    props: &Properties,
) {
    out.push('(');
    out.push_str(tag);
    write_layer_clause(out, layer);
    let _ = write!(
        out,
        " (from {} {}) (to {} {})",
        norm(a.x),
        norm(a.y),
        norm(b.x),
        norm(b.y)
    );
    write_inline_props(out, props);
    out.push(')');
}

fn write_arc(out: &mut String, arc: &Arc) {
    out.push_str("(arc");
    write_layer_clause(out, arc.layer);
    let _ = write!(
        out,
        " (center {} {}) (radius {}) (start {}) (sweep {})",
        norm(arc.center.x),
        norm(arc.center.y),
        norm(arc.radius),
        norm(arc.start_angle),
        norm(arc.arc_angle)
    );
    write_inline_props(out, &arc.props);
    out.push(')');
}

fn write_polygon(out: &mut String, poly: &Polygon) {
    out.push_str("(polygon");
    write_layer_clause(out, poly.layer);
    out.push_str(" (pts");
    for pt in &poly.points {
        let _ = write!(out, " (pt {} {})", norm(pt.x), norm(pt.y));
    }
    out.push(')');
    write_inline_props(out, &poly.props);
    out.push(')');
}

fn write_text(out: &mut String, text: &Text) {
    out.push_str("(text ");
    write_quoted(out, &text.text);
    write_layer_clause(out, text.layer);
    let _ = write!(
        out,
        " (at {} {}) (rot {}) (flip {}) (scale {} {})",
        norm(text.pos.x),
        norm(text.pos.y),
        text.rot.degrees(),
        text.flip,
        norm(text.xscale),
        norm(text.yscale)
    );
    write_inline_props(out, &text.props);
    out.push(')');
}
