// SPDX-License-Identifier: GPL-3.0-or-later
//! A schematic symbol (`.lsym`) for a Verilog module or VHDL entity.
//!
//! Inputs go on the left, outputs on the right and inouts along the bottom.
//! Buses become bus pins such as `d[7:0]`. The symbol says where its code
//! lives (`hdl_module`, `hdl_sources`), so a run can compile it and Descend can
//! open it. It has no `format`, so the netlisters write it as an instance of the
//! module of the same name as the file (`counter.lsym` for `module counter`).

use std::fmt::Write as _;

use lunarschem_core::file_list_entry;

use crate::{HdlError, HdlLanguage, HdlModule, PortDir};

/// Grid step between pins.
const STEP: i64 = 20;
/// Length of a pin's stub outside the body.
const STUB: i64 = 20;

/// The symbol for `module`, read from `sources` (project-relative paths). `supplies` are pins that its layout
/// has and its code has not: they are no part of what is simulated.
///
/// Fails for a port that cannot be a pin: a bus whose width depends on something
/// the header reader could not work out, or a VHDL port of a type that is not a
/// logic type.
pub fn generate_hdl_lsym(
    module: &HdlModule,
    sources: &[&str],
    supplies: &[String],
) -> Result<String, HdlError> {
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut bottom = Vec::new();
    for port in &module.ports {
        if !port.is_logic {
            return Err(HdlError::Invalid(format!(
                "port `{}` of `{}` is a {}, which has no schematic pin",
                port.name, module.name, port.ty
            )));
        }
        let pin = match (&port.range_text, port.range) {
            (None, _) => port.name.clone(),
            (Some(_), Some(range)) => format!("{}[{}:{}]", port.name, range.left, range.right),
            (Some(text), None) => {
                return Err(HdlError::Invalid(format!(
                    "the width of port `{}` ({text}) could not be worked out; give the \
                     parameters it uses a default value",
                    port.name
                )));
            }
        };
        match port.dir {
            PortDir::In => left.push(pin),
            PortDir::Out => right.push(pin),
            PortDir::InOut => bottom.push(pin),
        }
    }

    let code_pins = bottom.len();
    bottom.extend_from_slice(supplies);

    let longest = module
        .ports
        .iter()
        .map(|p| p.name.len() + p.range_text.as_ref().map_or(0, |r| r.len() + 2))
        .max()
        .unwrap_or(0);
    let longest = i64::try_from(longest).unwrap_or(i64::MAX / 16).min(40);
    // The names along the bottom stand side by side, so the pins are as far apart as the longest.
    let bottom_name = bottom.iter().map(|pin| pin.len()).max().unwrap_or(0);
    let bottom_name = i64::try_from(bottom_name).unwrap_or(40).min(40) * 6 + 4;
    let bottom_step = round_up(bottom_name, STEP).max(STEP);
    let bottom_count = i64::try_from(bottom.len()).unwrap_or(0);
    // Room for a label on each side, rounded up to the grid.
    let half_w = round_up(longest.saturating_mul(6).saturating_add(30), 10)
        .max(round_up(
            (bottom_count - 1).max(0) * bottom_step / 2 + bottom_name.max(20),
            10,
        ))
        .max(40);
    let rows = i64::try_from(left.len().max(right.len()).max(1)).unwrap_or(1);
    let half_h = round_up(rows * STEP / 2 + 10, 10).max(30);

    let mut out = String::new();
    out.push_str("(lunarschem_sym\n  (version 1)\n");
    prop(&mut out, "type", "hdl");
    let mut template = vec!["name=U1".to_owned()];
    template.extend(
        module
            .params
            .iter()
            .filter(|p| !p.default.trim().is_empty())
            .map(|p| format!("{}={}", p.name, p.default.trim())),
    );
    prop(&mut out, "template", &template.join(" "));
    prop(&mut out, "hdl_module", &module.name);
    let language = match module.language {
        HdlLanguage::Verilog => "verilog",
        HdlLanguage::SystemVerilog => "systemverilog",
        HdlLanguage::Vhdl => "vhdl",
    };
    prop(&mut out, "hdl_language", language);
    let sources = sources.iter().map(|path| file_list_entry(path));
    let sources: Vec<String> = sources.collect();
    prop(&mut out, "hdl_sources", &sources.join(" "));
    prop(&mut out, "hdl_line", &module.line.to_string());
    let kind = if module.language == HdlLanguage::Vhdl {
        "VHDL entity"
    } else {
        "Verilog module"
    };
    prop(&mut out, "description", &format!("{kind} {}", module.name));

    let mut lines = String::new();
    let mut labels = String::new();
    for (index, pin) in left.iter().enumerate() {
        let y = row_y(index, left.len());
        pin_line(&mut out, pin, "in", -half_w - STUB, y);
        let _ = writeln!(
            lines,
            "  (line (layer symbol_body) (from {} {y}) (to {} {y}))",
            -half_w - STUB,
            -half_w
        );
        label(&mut labels, pin, -half_w + 4, y - 6, false);
    }
    for (index, pin) in right.iter().enumerate() {
        let y = row_y(index, right.len());
        pin_line(&mut out, pin, "out", half_w + STUB, y);
        let _ = writeln!(
            lines,
            "  (line (layer symbol_body) (from {half_w} {y}) (to {} {y}))",
            half_w + STUB
        );
        label(&mut labels, pin, half_w - 4, y - 6, true);
    }
    for (index, pin) in bottom.iter().enumerate() {
        let x = row_y(index, bottom.len()) * bottom_step / STEP;
        if index < code_pins {
            pin_line(&mut out, pin, "inout", x, half_h + STUB);
        } else {
            let _ = writeln!(
                out,
                "  (pin \"{}\" (dir inout) (at {x} {}) (size 2.5 2.5) (prop \"verilog_ignore\" \"true\") (prop \"vhdl_ignore\" \"true\"))",
                escape(pin),
                half_h + STUB
            );
        }
        let _ = writeln!(
            lines,
            "  (line (layer symbol_body) (from {x} {half_h}) (to {x} {}))",
            half_h + STUB
        );
        label(&mut labels, pin, x + 2, half_h - 14, false);
    }
    let _ = writeln!(
        out,
        "  (rect (layer symbol_body) (from {} {}) (to {half_w} {half_h}))",
        -half_w, -half_h
    );
    out.push_str(&lines);
    out.push_str(&labels);
    let _ = writeln!(
        out,
        "  (text \"@name\" (layer text) (at {} {}) (rot 0) (flip false) (scale 0.2 0.2))",
        -half_w,
        -half_h - 14
    );
    let _ = writeln!(
        out,
        "  (text \"{}\" (layer text) (at {} {}) (rot 0) (flip false) (scale 0.2 0.2))",
        escape(&module.name),
        -half_w,
        half_h + 4
    );
    out.push_str(")\n");
    Ok(out)
}

/// The `.lsym` file name for `module`: the netlisters name the instance's module after it.
#[must_use]
pub fn hdl_symbol_file_name(module: &str) -> String {
    format!("{module}.lsym")
}

fn round_up(value: i64, step: i64) -> i64 {
    value.saturating_add(step - 1) / step * step
}

/// Where row `index` of `count` sits, centred on 0.
fn row_y(index: usize, count: usize) -> i64 {
    let index = i64::try_from(index).unwrap_or(0);
    let count = i64::try_from(count).unwrap_or(1);
    (index * 2 - (count - 1)) * STEP / 2
}

fn prop(out: &mut String, key: &str, value: &str) {
    let _ = writeln!(out, "  (prop \"{key}\" \"{}\")", escape(value));
}

fn pin_line(out: &mut String, name: &str, dir: &str, x: i64, y: i64) {
    let _ = writeln!(
        out,
        "  (pin \"{}\" (dir {dir}) (at {x} {y}) (size 2.5 2.5))",
        escape(name)
    );
}

fn label(out: &mut String, text: &str, x: i64, y: i64, flip: bool) {
    let _ = writeln!(
        out,
        "  (text \"{}\" (layer symbol_body) (at {x} {y}) (rot 0) (flip {flip}) (scale 0.15 0.15))",
        escape(text)
    );
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests;
