// SPDX-License-Identifier: GPL-3.0-or-later
//! Symbols for imported models.
//!
//! A `.model` card reuses a built-in symbol (diode, transistor) with the model
//! name and the card itself attached as `device_model`, so the netlist carries the
//! card once however many instances use it. A `.subckt` gets a symbol of its own,
//! drawn from its pins: a triangle for op-amps and comparators, a box otherwise.
//! Its definition travels in `spice_sym_def` between the board-model markers, so
//! the netlist is self-contained (it works in the web app) and PDK corner switches
//! leave it alone. Pins keep the subcircuit's order, which `@pinlist` follows.

use std::fmt::Write as _;

use super::inspect::{ModelEntry, PartKind};
use super::pdk_mix::{BOARD_MODEL_BEGIN, BOARD_MODEL_END};
use super::pins::PinRole;

/// Width of a character of a pin name, at the size [`subckt_symbol`] writes them.
const PIN_CHAR_WIDTH: f64 = 3.8;

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Wrap model text in the board-model markers.
#[must_use]
pub fn wrap_board_model(text: &str) -> String {
    format!(
        "{BOARD_MODEL_BEGIN}\n{}\n{BOARD_MODEL_END}",
        text.trim_end()
    )
}

/// Turn a built-in primitive symbol into one for `.model` `name` of `device_type`:
/// its template names the model and `device_model` holds the card. Board MOSFET
/// models carry their own sizes, so the integrated-circuit `w`/`l` instance
/// parameters are dropped; a vertical power MOSFET (`VDMOS`) has no body pin.
#[must_use]
pub fn primitive_symbol(
    builtin_lsym: &str,
    name: &str,
    device_type: &str,
    model_card: &str,
    description: &str,
) -> String {
    let is_mos = builtin_lsym.contains("(prop \"type\" \"nmos\")")
        || builtin_lsym.contains("(prop \"type\" \"pmos\")");
    let three_pin = device_type.eq_ignore_ascii_case("vdmos");
    let mut out = String::new();
    for line in builtin_lsym.lines() {
        let t = line.trim_start();
        if t.starts_with("(prop \"template\"") {
            let template = t
                .trim_start_matches("(prop \"template\" \"")
                .trim_end_matches("\")")
                .split_whitespace()
                .filter(|w| !(is_mos && (w.starts_with("w=") || w.starts_with("l="))))
                .map(|w| {
                    if w.starts_with("model=") {
                        format!("model={name}")
                    } else {
                        w.to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            let _ = writeln!(out, "  (prop \"template\" \"{}\")", esc(&template));
            let _ = writeln!(
                out,
                "  (prop \"device_model\" \"{}\")",
                esc(&wrap_board_model(model_card))
            );
            continue;
        }
        if is_mos && t.starts_with("(prop \"format\"") {
            out.push_str("  (prop \"format\" \"@spiceprefix@name @pinlist @model m=@m\")\n");
            continue;
        }
        if is_mos && t.starts_with("(text \"@w/@l\"") {
            continue;
        }
        if three_pin
            && (t.starts_with("(pin \"b\"")
                || t.contains("(from 10 0) (to 20 0)")
                || t.contains("(from 5 0) (to 20 0)")
                || t.contains("(from 15 -5) (to 20 0)")
                || t.contains("(from 15 5) (to 20 0)"))
        {
            continue;
        }
        if t.starts_with("(prop \"description\"") {
            let _ = writeln!(out, "  (prop \"description\" \"{}\")", esc(description));
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Draw a symbol for subcircuit `entry` with `roles` (one per pin), carrying
/// `model_text` as its definition.
#[must_use]
pub fn subckt_symbol(
    entry: &ModelEntry,
    roles: &[PinRole],
    model_text: &str,
    description: &str,
) -> String {
    let triangle = matches!(entry.part_kind, PartKind::OpAmp | PartKind::Comparator);
    let mut out = String::new();
    out.push_str("(lunarschem_sym\n  (version 1)\n");
    out.push_str("  (prop \"type\" \"subcircuit\")\n");
    out.push_str("  (prop \"format\" \"@name @pinlist @model\")\n");
    let _ = writeln!(
        out,
        "  (prop \"template\" \"name=X1 model={}\")",
        esc(&entry.name)
    );
    let _ = writeln!(out, "  (prop \"description\" \"{}\")", esc(description));
    let _ = writeln!(
        out,
        "  (prop \"spice_sym_def\" \"{}\")",
        esc(&wrap_board_model(model_text))
    );

    // Sides: inputs left, outputs right, positive supply top, negative/ground bottom.
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    for (idx, pin) in entry.pins.iter().enumerate() {
        let role = roles.get(idx).copied().unwrap_or(PinRole::Unknown);
        match role {
            PinRole::InPlus
            | PinRole::InMinus
            | PinRole::RegIn
            | PinRole::Gate
            | PinRole::Base
            | PinRole::Anode
            | PinRole::Enable => left.push(idx),
            PinRole::Output | PinRole::Drain | PinRole::Collector | PinRole::Cathode => {
                right.push(idx)
            }
            PinRole::SupplyPos => top.push(idx),
            PinRole::SupplyNeg
            | PinRole::Ground
            | PinRole::Source
            | PinRole::Emitter
            | PinRole::Adjust => bottom.push(idx),
            PinRole::Unknown => {
                if left.len() <= right.len() {
                    left.push(idx)
                } else {
                    right.push(idx)
                }
            }
        }
        let _ = pin;
    }
    let rows = left.len().max(right.len()).max(1) as f64;
    let cols = top.len().max(bottom.len()).max(1) as f64;
    let half_h = (rows * 10.0 + 10.0).max(30.0);
    let half_w = (cols * 10.0 + 10.0).max(if triangle { 30.0 } else { 40.0 });
    let mut pins = vec![(0.0f64, 0.0f64, 0.0f64, 0.0f64); entry.pins.len()];
    let place = |list: &[usize], pins: &mut Vec<(f64, f64, f64, f64)>, side: u8| {
        let n = list.len() as f64;
        for (k, idx) in list.iter().enumerate() {
            let off = (k as f64 - (n - 1.0) / 2.0) * 20.0;
            let p = match side {
                0 => (-half_w - 20.0, off, -half_w, off),
                1 => (half_w + 20.0, off, half_w, off),
                2 => (
                    off,
                    -half_h - 20.0,
                    off,
                    if triangle { -half_h / 2.0 } else { -half_h },
                ),
                _ => (
                    off,
                    half_h + 20.0,
                    off,
                    if triangle { half_h / 2.0 } else { half_h },
                ),
            };
            if let Some(slot) = pins.get_mut(*idx) {
                *slot = p;
            }
        }
    };
    place(&left, &mut pins, 0);
    place(&right, &mut pins, 1);
    place(&top, &mut pins, 2);
    place(&bottom, &mut pins, 3);
    for (idx, pin) in entry.pins.iter().enumerate() {
        let Some((x, y, bx, by)) = pins.get(idx).copied() else {
            continue;
        };
        let dir = match roles.get(idx) {
            Some(PinRole::Output) => "out",
            Some(PinRole::InPlus | PinRole::InMinus | PinRole::RegIn) => "in",
            _ => "inout",
        };
        let _ = writeln!(
            out,
            "  (pin \"{}\" (dir {dir}) (at {x} {y}) (size 2.5 2.5) (prop \"pinnumber\" \"{}\"))",
            esc(&pin.name),
            idx + 1
        );
        let _ = writeln!(
            out,
            "  (line (layer symbol_body) (from {x} {y}) (to {bx} {by}))"
        );
        let label = match roles.get(idx) {
            Some(PinRole::InPlus) => "+".to_owned(),
            Some(PinRole::InMinus) => "-".to_owned(),
            _ => pin.name.clone(),
        };
        let (tx, ty) = (
            bx + if x < 0.0 && y.abs() < half_h {
                3.0
            } else if x > 0.0 && y.abs() < half_h {
                // Ends inside the box, however long the name is.
                -3.0 - PIN_CHAR_WIDTH * label.chars().count() as f64
            } else {
                2.0
            },
            by + if y < -half_h {
                2.0
            } else if y > half_h {
                -10.0
            } else {
                -4.0
            },
        );
        let _ = writeln!(
            out,
            "  (text \"{}\" (layer text) (at {tx} {ty}) (rot 0) (flip false) (scale 0.12 0.12))",
            esc(&label)
        );
    }
    if triangle {
        let _ = writeln!(
            out,
            "  (line (layer symbol_body) (from {} {}) (to {} 0))",
            -half_w, -half_h, half_w
        );
        let _ = writeln!(
            out,
            "  (line (layer symbol_body) (from {} 0) (to {} {}))",
            half_w, -half_w, half_h
        );
        let _ = writeln!(
            out,
            "  (line (layer symbol_body) (from {} {}) (to {} {}))",
            -half_w, half_h, -half_w, -half_h
        );
    } else {
        let _ = writeln!(
            out,
            "  (rect (layer symbol_body) (from {} {}) (to {} {}))",
            -half_w, -half_h, half_w, half_h
        );
    }
    // Beside the last pin at the bottom, whose line would run through the text.
    let model_x = bottom
        .iter()
        .filter_map(|idx| pins.get(*idx))
        .map(|(x, ..)| x + 4.0)
        .fold(-half_w, f64::max);
    let _ = writeln!(
        out,
        "  (text \"@name\" (layer text) (at {} {}) (rot 0) (flip false) (scale 0.2 0.2))",
        -half_w,
        -half_h - 14.0
    );
    let _ = writeln!(
        out,
        "  (text \"@model\" (layer text) (at {} {}) (rot 0) (flip false) (scale 0.18 0.18))",
        model_x,
        half_h + 4.0
    );
    out.push_str(")\n");
    out
}
