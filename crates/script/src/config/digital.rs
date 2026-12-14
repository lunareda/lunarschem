// SPDX-License-Identifier: GPL-3.0-or-later
//! The `[digital]` section of `ferroschem.toml`: Verilog and VHDL sources, the simulator and
//! language standard, and the logic families used where analog and digital nets meet.
//!
//! ```toml
//! [digital]
//! simulator = "icarus"            # or "verilator"; VHDL files always use "ghdl"
//! standard = "2005"               # "2001", "2005", "2012"
//! vhdl_standard = "08"            # "93", "02", "08"
//! sources = ["rtl/*.v", "rtl/*.vhd"]
//! include_dirs = ["rtl/include"]
//! defines = { WIDTH = "8" }
//! dump = "fst"                    # or "vcd"
//! default_testbench = "tb_counter"
//!
//! [digital.families.core]
//! supply = 1.8
//! input_low = 0.9
//! input_high = 0.9
//! rise = "50p"
//! fall = "50p"
//!
//! [[digital.connect_rules]]          # converters on these nets take this family's levels
//! name = "io"
//! family = "io33"
//! nets = ["pad*", "io_*"]
//! direction = "inout"                # "in", "out", "inout"; leave out for any
//! ```
//!
//! Values are kept as text, as the file gives them, and checked where they are used, so a
//! number written as `1.8` or `"1.8"` and a SPICE value such as `"50p"` all read the same.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

/// The `[digital]` section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DigitalConfig {
    pub simulator: Option<String>,
    #[serde(deserialize_with = "text_or_number")]
    pub standard: Option<String>,
    #[serde(deserialize_with = "text_or_number")]
    pub vhdl_standard: Option<String>,
    pub sources: Vec<String>,
    pub include_dirs: Vec<String>,
    pub defines: BTreeMap<String, String>,
    pub dump: Option<String>,
    pub default_testbench: Option<String>,
    pub families: BTreeMap<String, LogicFamilyConfig>,
    /// Which family a converter takes, by net and pin direction; the first match wins.
    pub connect_rules: Vec<ConnectRuleConfig>,
}

/// One `[[digital.connect_rules]]` entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectRuleConfig {
    pub name: String,
    pub family: String,
    pub nets: Vec<String>,
    /// `in`, `out` or `inout`, seen from the block; empty for any.
    pub direction: String,
}

/// Logic levels for one family, used by the converters between analog and digital nets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogicFamilyConfig {
    #[serde(deserialize_with = "text_or_number")]
    pub supply: Option<String>,
    #[serde(deserialize_with = "text_or_number")]
    pub input_low: Option<String>,
    #[serde(deserialize_with = "text_or_number")]
    pub input_high: Option<String>,
    #[serde(deserialize_with = "text_or_number")]
    pub rise: Option<String>,
    #[serde(deserialize_with = "text_or_number")]
    pub fall: Option<String>,
}

impl DigitalConfig {
    /// Layer `overlay` on top of `self`: set values win, lists gain new entries, and a
    /// family named in both takes the overlay's values field by field.
    pub fn merge_overlay(&mut self, overlay: Self) {
        set_if_some(&mut self.simulator, overlay.simulator);
        set_if_some(&mut self.standard, overlay.standard);
        set_if_some(&mut self.vhdl_standard, overlay.vhdl_standard);
        super::project::extend_unique(&mut self.sources, overlay.sources);
        super::project::extend_unique(&mut self.include_dirs, overlay.include_dirs);
        self.defines.extend(overlay.defines);
        set_if_some(&mut self.dump, overlay.dump);
        set_if_some(&mut self.default_testbench, overlay.default_testbench);
        for rule in overlay.connect_rules {
            if let Some(same) = self.connect_rules.iter_mut().find(|r| r.name == rule.name) {
                *same = rule;
            } else {
                self.connect_rules.push(rule);
            }
        }
        for (name, family) in overlay.families {
            let base = self.families.entry(name).or_default();
            set_if_some(&mut base.supply, family.supply);
            set_if_some(&mut base.input_low, family.input_low);
            set_if_some(&mut base.input_high, family.input_high);
            set_if_some(&mut base.rise, family.rise);
            set_if_some(&mut base.fall, family.fall);
        }
    }
}

fn set_if_some(dst: &mut Option<String>, src: Option<String>) {
    if src.is_some() {
        *dst = src;
    }
}

/// Read a value written either as text or as a TOML number.
pub(crate) fn text_or_number<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Text(String),
        Int(i64),
        Float(f64),
    }
    Ok(match Option::<Raw>::deserialize(deserializer)? {
        None => None,
        Some(Raw::Text(text)) => Some(text),
        Some(Raw::Int(value)) => Some(value.to_string()),
        Some(Raw::Float(value)) => Some(value.to_string()),
    })
}
