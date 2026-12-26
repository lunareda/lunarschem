// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 LunarSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! Xschem `.sym` and `.sch` ASCII record writer.
//!
//! Clean-room Rust port of the record serialization in xschem's `src/save.c`
//! (`write_xschem_file`, `save_embedded_symbol`, `save_line`, `save_box`,
//! `save_arc`, `save_polygon`, `save_text`, `save_wire`, `save_inst`), GPL-2.0-or-later.

use std::fmt::Write;

use lunarschem_core::{
    Document, Graphics, Instance, LayerRole, Pin, Properties, Schematic, Symbol,
};

use crate::xschem::parser::{LABELS_KEY, holds_text};
use crate::xschem::{format_properties, layer_to_xschem, write_braced_string};

/// The header of files whose wire labels name nets. xschem itself writes `file_version=1.3`.
const XSCHEM_HEADER_PREFIX: &str = "xschem version=3.4.8RC file_version=1.2";
/// The header of files whose wire labels are only xschem's notes.
const XSCHEM_CACHED_LABELS_HEADER: &str = "xschem version=3.4.8RC file_version=1.3";

/// Normalize `-0.0` to `0.0` so serialized coordinates never emit `-0`.
#[inline]
const fn norm(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

fn write_headers(
    out: &mut String,
    header: &str,
    comment: &str,
    props: &Properties,
    netlist_blocks: &Properties,
) {
    let version_payload = if comment.is_empty() {
        write_braced_string(header)
    } else {
        write_braced_string(&format!("{header}\n{comment}"))
    };
    let _ = writeln!(out, "v {version_payload}");
    let _ = writeln!(
        out,
        "G {}",
        write_braced_string(netlist_blocks.get("vhdl").unwrap_or(""))
    );
    let _ = writeln!(out, "K {}", write_braced_string(&format_properties(props)));
    let _ = writeln!(
        out,
        "V {}",
        write_braced_string(netlist_blocks.get("verilog").unwrap_or(""))
    );
    let _ = writeln!(
        out,
        "S {}",
        write_braced_string(netlist_blocks.get("spice").unwrap_or(""))
    );
    let _ = writeln!(
        out,
        "F {}",
        write_braced_string(netlist_blocks.get("spectre").unwrap_or("")) // brand-check: allow (xschem format key)
    );
    let _ = writeln!(
        out,
        "E {}",
        write_braced_string(netlist_blocks.get("tedax").unwrap_or(""))
    );
}

fn write_pin(out: &mut String, pin: &Pin) {
    let (min_pt, max_pt) = pin.bounds();
    let mut pin_props = Properties::new();
    if !pin.name.is_empty() {
        pin_props.set("name", pin.name.as_str());
    }
    pin_props.set("dir", pin.dir.as_str());
    for (k, v) in pin.props.iter() {
        pin_props.set(k, v);
    }

    let _ = writeln!(
        out,
        "B 5 {} {} {} {} {}",
        norm(min_pt.x),
        norm(min_pt.y),
        norm(max_pt.x),
        norm(max_pt.y),
        write_braced_string(&format_properties(&pin_props))
    );
}

fn write_graphics(out: &mut String, graphics: &Graphics, pins: &[Pin]) {
    for line in &graphics.lines {
        let _ = writeln!(
            out,
            "L {} {} {} {} {} {}",
            layer_to_xschem(line.layer),
            norm(line.a.x),
            norm(line.a.y),
            norm(line.b.x),
            norm(line.b.y),
            write_braced_string(&format_properties(&line.props))
        );
    }

    for pin in pins {
        write_pin(out, pin);
    }

    for rect in &graphics.rects {
        let _ = writeln!(
            out,
            "B {} {} {} {} {} {}",
            layer_to_xschem(rect.layer),
            norm(rect.a.x),
            norm(rect.a.y),
            norm(rect.b.x),
            norm(rect.b.y),
            write_braced_string(&format_properties(&rect.props))
        );
    }

    for arc in &graphics.arcs {
        let _ = writeln!(
            out,
            "A {} {} {} {} {} {} {}",
            layer_to_xschem(arc.layer),
            norm(arc.center.x),
            norm(arc.center.y),
            norm(arc.radius),
            norm(arc.start_angle),
            norm(arc.arc_angle),
            write_braced_string(&format_properties(&arc.props))
        );
    }

    for poly in &graphics.polygons {
        let _ = write!(
            out,
            "P {} {}",
            layer_to_xschem(poly.layer),
            poly.points.len()
        );
        for pt in &poly.points {
            let _ = write!(out, " {} {}", norm(pt.x), norm(pt.y));
        }
        let _ = writeln!(
            out,
            " {}",
            write_braced_string(&format_properties(&poly.props))
        );
    }

    for text in &graphics.texts {
        let mut text_props = Properties::new();
        if text.layer != LayerRole::Text {
            text_props.set("layer", layer_to_xschem(text.layer).to_string());
        }
        for (k, v) in text.props.iter() {
            text_props.set(k, v);
        }

        let _ = writeln!(
            out,
            "T {} {} {} {} {} {} {} {}",
            write_braced_string(&text.text),
            norm(text.pos.x),
            norm(text.pos.y),
            text.rot.quarter_turns(),
            u8::from(text.flip),
            norm(text.xscale),
            norm(text.yscale),
            write_braced_string(&format_properties(&text_props))
        );
    }
}

/// Serialize a canonical [`Symbol`] into xschem `.sym` ASCII format.
#[must_use]
pub fn write_symbol(sym: &Symbol) -> String {
    let mut out = String::new();
    write_headers(
        &mut out,
        XSCHEM_HEADER_PREFIX,
        &sym.comment,
        &sym.props,
        &sym.netlist_blocks,
    );
    write_graphics(&mut out, &sym.graphics, &sym.pins);
    out
}

/// The properties of `inst`, and the labels moved or hidden on it.
fn instance_properties(inst: &Instance) -> String {
    let moved = inst.label_offsets.iter();
    let moved = moved.map(|(index, by)| format!("{index}:{},{}", norm(by.x), norm(by.y)));
    let hidden = inst.hidden_labels.iter();
    let hidden = hidden.map(|index| format!("{index}:hidden"));
    let labels: Vec<String> = moved.chain(hidden).collect();
    if labels.is_empty() {
        return format_properties(&inst.props);
    }
    let mut props = inst.props.clone();
    props.set(LABELS_KEY, labels.join(" "));
    format_properties(&props)
}

/// Serialize a canonical [`Schematic`] into xschem `.sch` ASCII format.
#[must_use]
pub fn write_schematic(sch: &Schematic) -> String {
    let mut out = String::new();
    let header = if sch.wire_labels_cached {
        XSCHEM_CACHED_LABELS_HEADER
    } else {
        XSCHEM_HEADER_PREFIX
    };
    write_headers(
        &mut out,
        header,
        &sch.comment,
        &sch.props,
        &sch.netlist_blocks,
    );
    write_graphics(&mut out, &sch.graphics, &[]);

    for wire in &sch.wires {
        let _ = writeln!(
            out,
            "N {} {} {} {} {}",
            norm(wire.a.x),
            norm(wire.a.y),
            norm(wire.b.x),
            norm(wire.b.y),
            write_braced_string(&format_properties(&wire.props))
        );
    }

    for inst in &sch.instances {
        let text = inst.props.get("value").filter(|_| holds_text(&inst.symbol));
        let prop_str = match inst.raw_text.as_deref().or(text) {
            Some(raw) => write_braced_string(raw),
            None => write_braced_string(&instance_properties(inst)),
        };
        let _ = writeln!(
            out,
            "C {} {} {} {} {} {}",
            write_braced_string(&inst.symbol),
            norm(inst.pos.x),
            norm(inst.pos.y),
            inst.rot.quarter_turns(),
            u8::from(inst.flip),
            prop_str
        );
        if let Some(embedded) = &inst.embedded_symbol {
            let _ = writeln!(out, "[");
            out.push_str(&write_symbol(embedded));
            let _ = writeln!(out, "]");
        }
    }

    out
}

/// Serialize a canonical [`Document`] (either [`Schematic`] or [`Symbol`]) into
/// xschem ASCII format.
#[must_use]
pub fn write_document(doc: &Document) -> String {
    match doc {
        Document::Schematic(sch) => write_schematic(sch),
        Document::Symbol(sym) => write_symbol(sym),
    }
}
