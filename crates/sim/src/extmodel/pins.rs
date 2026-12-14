// SPDX-License-Identifier: GPL-3.0-or-later
//! Pin names and descriptions of a `.subckt`.
//!
//! Vendor files often draw the pin order as a ladder of `|` marks in the comment
//! block above `.subckt`:
//!
//! ```text
//! * connections:   non-inverting input
//! *                | inverting input
//! *                | | positive power supply
//! *                | | | negative power supply
//! *                | | | | output
//! *                | | | | |
//! .subckt amp      1 2 3 4 5
//! ```
//!
//! [`describe_pins`] reads that ladder (or plain names like `IN+`, `VCC`, `OUT`)
//! and gives each pin a [`PinRole`], which symbol matching uses. The user always
//! confirms the order before a symbol is drawn.

use serde::{Deserialize, Serialize};

use super::inspect::PinInfo;
use super::lines::CommentLine;

/// What a pin most likely does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinRole {
    InPlus,
    InMinus,
    SupplyPos,
    SupplyNeg,
    Output,
    /// A regulator's input.
    RegIn,
    Ground,
    Adjust,
    Enable,
    Anode,
    Cathode,
    Gate,
    Drain,
    Source,
    Base,
    Collector,
    Emitter,
    Unknown,
}

/// Give each pin its description from the comment ladder and a role.
#[must_use]
pub fn describe_pins(
    pins: &[String],
    comments: &[CommentLine],
    subckt_line: usize,
) -> Vec<PinInfo> {
    let ladder = read_ladder(comments, subckt_line);
    let use_ladder = ladder.len() == pins.len();
    pins.iter()
        .enumerate()
        .map(|(idx, name)| {
            let description = if use_ladder {
                ladder.get(idx).cloned()
            } else {
                None
            };
            let role = description
                .as_deref()
                .map(role_from_text)
                .filter(|r| *r != PinRole::Unknown)
                .unwrap_or_else(|| role_from_name(name));
            PinInfo {
                name: name.clone(),
                description,
                role,
            }
        })
        .collect()
}

/// Labels of a `|` ladder in the comments right above `subckt_line`, in pin order.
fn read_ladder(comments: &[CommentLine], subckt_line: usize) -> Vec<String> {
    // The block of comment lines that ends just before the `.subckt` (gaps of
    // blank lines are allowed, other cards are not: comments carry line numbers).
    let mut block: Vec<&CommentLine> = Vec::new();
    let mut expect = subckt_line;
    for c in comments.iter().rev().filter(|c| c.line < subckt_line) {
        if expect.saturating_sub(c.line) > 3 || block.len() >= 30 {
            break;
        }
        block.push(c);
        expect = c.line;
    }
    block.reverse();
    let mut labels = Vec::new();
    let mut started = false;
    // The first label of a ladder often stands alone, with no bar to its left:
    // keep the last bar-free line in case the next line starts the bars.
    let mut first_label: Option<String> = None;
    for c in block {
        let text = c.text.trim_end();
        let bars = text.matches('|').count();
        let label = text.rsplit('|').next().unwrap_or("").trim();
        // Drop a leading `:` or `- ` separator, but keep the sign of `-Vcc`.
        let label = label.trim_start_matches(':').trim();
        let label = label.strip_prefix("- ").unwrap_or(label).trim();
        if !started {
            let lower = text.to_ascii_lowercase();
            if (lower.contains("connection") || lower.contains("pin"))
                && bars == 0
                && !label.is_empty()
            {
                // "connections:  non-inverting input" carries the first label.
                if let Some((_, after)) = text.split_once(':') {
                    let first = after.trim();
                    if !first.is_empty() {
                        labels.push(first.to_owned());
                        started = true;
                    }
                }
                continue;
            }
            if bars == 0 {
                first_label = (!label.is_empty()).then(|| label.to_owned());
                continue;
            }
            started = true;
            if bars == 1 {
                if let Some(first) = first_label.take() {
                    labels.push(first);
                }
            }
        }
        if label.is_empty() || bars == 0 {
            continue;
        }
        if bars == labels.len() {
            labels.push(label.to_owned());
        }
    }
    labels
}

fn role_from_text(text: &str) -> PinRole {
    let t = text.to_ascii_lowercase();
    let has = |w: &str| t.contains(w);
    if has("non-inverting")
        || has("noninverting")
        || has("non inverting")
        || has("+in")
        || has("in+")
    {
        PinRole::InPlus
    } else if has("inverting") || has("-in") || has("in-") {
        PinRole::InMinus
    } else if has("-vcc") || has("vcc-") || has("-vs") || has("vs-") || has("-supply") {
        PinRole::SupplyNeg
    } else if (has("positive") && (has("supply") || has("power") || has("rail")))
        || has("vcc")
        || has("vdd")
        || has("v+")
    {
        PinRole::SupplyPos
    } else if (has("negative") && (has("supply") || has("power") || has("rail")))
        || has("vee")
        || has("vss")
        || has("v-")
    {
        PinRole::SupplyNeg
    } else if has("ground") || has("gnd") {
        PinRole::Ground
    } else if has("output") {
        PinRole::Output
    } else if has("input") {
        PinRole::RegIn
    } else if has("adjust") || has("feedback") {
        PinRole::Adjust
    } else if has("enable") || has("shutdown") {
        PinRole::Enable
    } else if has("anode") {
        PinRole::Anode
    } else if has("cathode") {
        PinRole::Cathode
    } else {
        PinRole::Unknown
    }
}

fn role_from_name(name: &str) -> PinRole {
    let lower = name.to_ascii_lowercase();
    // Multi-unit parts number their pins by unit (`1in+`, `2out`): the first unit
    // is the one tested, the others are left unconnected.
    let n = match lower.as_bytes() {
        [b'1', rest @ ..] if rest.first().is_some_and(u8::is_ascii_alphabetic) => {
            lower.get(1..).unwrap_or("").to_owned()
        }
        [d, rest @ ..]
            if d.is_ascii_digit() && rest.first().is_some_and(u8::is_ascii_alphabetic) =>
        {
            return PinRole::Unknown;
        }
        _ => lower,
    };
    match n.as_str() {
        "vcc+" | "vdd+" => return PinRole::SupplyPos,
        "vcc-" | "vee-" | "vdd-" => return PinRole::SupplyNeg,
        _ => {}
    }
    match n.as_str() {
        "inp" | "in+" | "+in" | "ninv" | "non_inv" | "vinp" | "inplus" | "plus" | "vp" | "ip" => {
            PinRole::InPlus
        }
        "inn" | "in-" | "-in" | "inv" | "vinn" | "inminus" | "minus" | "vn" | "im" => {
            PinRole::InMinus
        }
        "vcc" | "vdd" | "v+" | "vpos" | "vs+" | "avdd" | "pvdd" => PinRole::SupplyPos,
        "vee" | "vss" | "v-" | "vneg" | "vs-" => PinRole::SupplyNeg,
        "out" | "vout" | "output" | "o" => PinRole::Output,
        "in" | "vin" | "input" => PinRole::RegIn,
        "gnd" | "0" | "agnd" | "com" | "common" => PinRole::Ground,
        "adj" | "fb" | "feedback" | "ref" => PinRole::Adjust,
        "en" | "enable" | "shdn" | "on" => PinRole::Enable,
        "a" | "anode" => PinRole::Anode,
        "k" | "c_k" | "cathode" => PinRole::Cathode,
        "g" | "gate" => PinRole::Gate,
        "d" | "drain" => PinRole::Drain,
        "s" | "source" => PinRole::Source,
        "b" | "base" => PinRole::Base,
        "c" | "collector" => PinRole::Collector,
        "e" | "emitter" => PinRole::Emitter,
        _ => PinRole::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extmodel::lines::split_logical;

    #[test]
    fn reads_a_pin_ladder_and_plain_names() {
        let text = "* connections:   non-inverting input\n*                | inverting input\n*                | | positive power supply\n*                | | | negative power supply\n*                | | | | output\n*                | | | | |\n.subckt amp 1 2 3 4 5\n.ends\n";
        let split = split_logical(text);
        let pins: Vec<String> = ["1", "2", "3", "4", "5"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let d = describe_pins(&pins, &split.comments, 7);
        let roles: Vec<PinRole> = d.iter().map(|p| p.role).collect();
        assert_eq!(
            roles,
            vec![
                PinRole::InPlus,
                PinRole::InMinus,
                PinRole::SupplyPos,
                PinRole::SupplyNeg,
                PinRole::Output
            ]
        );
        assert_eq!(d[0].description.as_deref(), Some("non-inverting input"));

        let names: Vec<String> = ["IN+", "IN-", "VCC", "VEE", "OUT"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let plain = describe_pins(&names, &[], 1);
        assert_eq!(plain[2].role, PinRole::SupplyPos);
        assert_eq!(plain[4].role, PinRole::Output);
    }
}
