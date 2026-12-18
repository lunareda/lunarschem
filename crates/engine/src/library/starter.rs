// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in starter library: general-purpose diode, transistor, op-amp,
//! regulator and reference models written for this project, so a new user can
//! simulate a real circuit before importing any maker's model.
//!
//! The models live in one model file (`assets/starter/starter.lib`). Their
//! symbols are made from it at start-up by the same code that imports a
//! downloaded model file, so a starter part netlists exactly like an imported one
//! and carries its own model text (it works in the web app with no files).

use ferroschem_core::MemoryLibrary;
use ferroschem_format::native::parse_symbol;
use ferroschem_sim::extmodel::inspect_model_text;

use super::catalog::{CatalogEntry, LibraryInfo, LibraryKind};
use crate::simulation::ext_models::entry_symbol_text_with_builtin;

pub const STARTER_LIBRARY_NAME: &str = "starter";

/// Folder of the library tree that holds the starter parts.
pub const STARTER_PREFIX: &str = "starter/";

const STARTER_TEXT: &str = include_str!("../../assets/starter/starter.lib");

/// Catalog details for one starter part.
struct StarterPart {
    model: &'static str,
    category: &'static str,
    description: &'static str,
    keywords: &'static [&'static str],
    builtin_symbol: Option<&'static str>,
}

const PARTS: &[StarterPart] = &[
    StarterPart {
        model: "GEN_1N4148",
        category: "diodes",
        description: "Small-signal switching diode, 1N4148 class (100 V, 200 mA)",
        keywords: &["diode", "1n4148", "switching", "small signal", "signal"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_1N4007",
        category: "diodes",
        description: "General-purpose rectifier diode, 1N4007 class (1000 V, 1 A)",
        keywords: &["diode", "1n4007", "rectifier", "power", "bridge"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_1N5819",
        category: "diodes",
        description: "Schottky rectifier, 1N5819 class (40 V, 1 A)",
        keywords: &["diode", "1n5819", "schottky", "rectifier", "low drop"],
        builtin_symbol: Some("devices/schottky.sym"),
    },
    StarterPart {
        model: "GEN_ZENER_5V1",
        category: "diodes",
        description: "Zener diode, 5.1 V at 5 mA",
        keywords: &["diode", "zener", "5.1v", "clamp", "breakdown"],
        builtin_symbol: Some("devices/zener.sym"),
    },
    StarterPart {
        model: "GEN_ZENER_3V3",
        category: "diodes",
        description: "Zener diode, 3.3 V at 5 mA",
        keywords: &["diode", "zener", "3.3v", "clamp", "breakdown"],
        builtin_symbol: Some("devices/zener.sym"),
    },
    StarterPart {
        model: "GEN_ZENER_12V",
        category: "diodes",
        description: "Zener diode, 12 V at 5 mA",
        keywords: &["diode", "zener", "12v", "clamp", "breakdown"],
        builtin_symbol: Some("devices/zener.sym"),
    },
    StarterPart {
        model: "GEN_LED_RED",
        category: "diodes",
        description: "Red indicator LED (1.85 V at 10 mA)",
        keywords: &["diode", "led", "red", "indicator", "light"],
        builtin_symbol: Some("devices/led.sym"),
    },
    StarterPart {
        model: "GEN_LED_GREEN",
        category: "diodes",
        description: "Green indicator LED (2.15 V at 10 mA)",
        keywords: &["diode", "led", "green", "indicator", "light"],
        builtin_symbol: Some("devices/led.sym"),
    },
    StarterPart {
        model: "GEN_LED_BLUE",
        category: "diodes",
        description: "Blue indicator LED (2.9 V at 10 mA)",
        keywords: &["diode", "led", "blue", "indicator", "light"],
        builtin_symbol: Some("devices/led.sym"),
    },
    StarterPart {
        model: "GEN_2N3904",
        category: "transistors",
        description: "Small-signal NPN transistor, 2N3904 class (40 V, 200 mA)",
        keywords: &["npn", "bjt", "2n3904", "transistor", "bipolar"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_2N3906",
        category: "transistors",
        description: "Small-signal PNP transistor, 2N3906 class (40 V, 200 mA)",
        keywords: &["pnp", "bjt", "2n3906", "transistor", "bipolar"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_2N2222",
        category: "transistors",
        description: "General-purpose NPN transistor, 2N2222 class (40 V, 800 mA)",
        keywords: &["npn", "bjt", "2n2222", "transistor", "switch"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_JFET_N",
        category: "transistors",
        description: "General-purpose N-channel JFET (Vp = -2.2 V)",
        keywords: &["jfet", "njf", "transistor", "fet", "audio"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_2N7002",
        category: "transistors",
        description: "Small-signal N-channel MOSFET, 2N7002 class (60 V, 300 mA)",
        keywords: &["nmos", "mosfet", "2n7002", "n-channel", "switch"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_PMOS_50V",
        category: "transistors",
        description: "Small-signal P-channel MOSFET (-50 V, -130 mA)",
        keywords: &["pmos", "mosfet", "p-channel", "switch", "load switch"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_NMOS_100V",
        category: "transistors",
        description: "Power N-channel MOSFET (100 V, 30 A, 45 mohm)",
        keywords: &["nmos", "mosfet", "power", "n-channel", "switching"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_PMOS_POWER",
        category: "transistors",
        description: "Power P-channel MOSFET (-60 V, -20 A, 80 mohm)",
        keywords: &["pmos", "mosfet", "power", "p-channel", "high-side"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_SW_IDEAL",
        category: "passives",
        description: "Ideal voltage-controlled switch (Vt = 0.5 V, Ron = 0.5 ohm)",
        keywords: &["switch", "vswitch", "relay", "ideal"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_OPAMP_741",
        category: "op-amps",
        description: "General-purpose bipolar op-amp, 741 class (1 MHz, +/-5 to +/-18 V)",
        keywords: &["opamp", "op-amp", "741", "amplifier", "bipolar"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_OPAMP_358",
        category: "op-amps",
        description: "Single-supply op-amp, 358 class (1 MHz, 3 to 32 V, output to ground)",
        keywords: &["opamp", "op-amp", "358", "single supply", "amplifier"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_OPAMP_JFET",
        category: "op-amps",
        description: "JFET-input op-amp, 072 class (3 MHz, 13 V/us, picoamp bias)",
        keywords: &["opamp", "op-amp", "072", "jfet", "audio", "amplifier"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_OPAMP_RRIO",
        category: "op-amps",
        description: "Rail-to-rail CMOS op-amp (10 MHz, 1.8 to 5.5 V)",
        keywords: &["opamp", "op-amp", "rail-to-rail", "cmos", "low voltage"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_OPAMP_FAST",
        category: "op-amps",
        description: "High-speed op-amp (50 MHz GBW, 50 V/us slew)",
        keywords: &["opamp", "op-amp", "fast", "wideband", "video"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_COMP_393",
        category: "op-amps",
        description: "Open-collector comparator, 393 class (2 to 36 V)",
        keywords: &["comparator", "393", "open collector", "threshold"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_TIMER_555",
        category: "mixed-signal",
        description: "General-purpose 555 timer (astable / monostable / PWM)",
        keywords: &["555", "timer", "oscillator", "pwm", "astable"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_REG_ADJ",
        category: "power",
        description: "Adjustable positive linear regulator, 317 class (1.25 V reference, 1.5 A)",
        keywords: &["regulator", "317", "linear", "adjustable", "ldo", "supply"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_REG_5V",
        category: "power",
        description: "Fixed 5 V positive linear regulator, 7805 class (1.5 A)",
        keywords: &["regulator", "7805", "5v", "linear", "fixed", "supply"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_REG_3V3",
        category: "power",
        description: "Fixed 3.3 V positive LDO regulator (0.35 V dropout, 1 A)",
        keywords: &["regulator", "3.3v", "ldo", "linear", "fixed", "supply"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_REG_NEG5V",
        category: "power",
        description: "Fixed -5 V negative linear regulator, 7905 class (1.5 A)",
        keywords: &["regulator", "7905", "-5v", "negative", "linear", "supply"],
        builtin_symbol: None,
    },
    StarterPart {
        model: "GEN_REF_SHUNT",
        category: "power",
        description: "Adjustable shunt voltage reference, 431 class (2.495 V)",
        keywords: &["reference", "431", "shunt", "vref", "zener"],
        builtin_symbol: None,
    },
];

/// The starter library's model file, as shipped.
#[must_use]
pub fn starter_model_text() -> &'static str {
    STARTER_TEXT
}

/// Symbol id of starter model `model`, such as `starter/GEN_1N4148.sym`.
#[must_use]
pub fn starter_symbol_id(model: &str) -> String {
    format!("{STARTER_PREFIX}{model}.sym")
}

/// Add every starter part to `memory`; return its catalog entries, library
/// details and any problem making a symbol.
pub(super) fn add_starter_parts(
    memory: &mut MemoryLibrary,
) -> (Vec<CatalogEntry>, LibraryInfo, Vec<String>) {
    let mut entries = Vec::with_capacity(PARTS.len());
    let mut errors = Vec::new();
    match inspect_model_text("starter.lib", STARTER_TEXT) {
        Ok(summary) => {
            for part in PARTS {
                let Some(entry) = summary
                    .entries
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case(part.model))
                else {
                    errors.push(format!("{}: not in starter.lib", part.model));
                    continue;
                };
                let roles: Vec<_> = entry.pins.iter().map(|p| p.role).collect();
                let Some(fsym) = entry_symbol_text_with_builtin(
                    STARTER_TEXT,
                    &summary.entries,
                    entry,
                    &roles,
                    part.description,
                    part.builtin_symbol,
                ) else {
                    errors.push(format!("{}: no symbol for this kind of model", part.model));
                    continue;
                };
                let id = starter_symbol_id(part.model);
                match parse_symbol(&fsym) {
                    Ok(sym) => {
                        let device_type = sym.props.get("type").map(str::to_owned);
                        let pin_count = Some(sym.pins.len());
                        memory.insert_symbol(&id, sym);
                        entries.push(CatalogEntry {
                            id,
                            name: part.model.to_owned(),
                            library: STARTER_LIBRARY_NAME.to_owned(),
                            library_kind: LibraryKind::Builtin,
                            category: part.category.to_owned(),
                            device_type,
                            description: part.description.to_owned(),
                            keywords: part.keywords.iter().map(|s| (*s).to_owned()).collect(),
                            pin_count,
                        });
                    }
                    Err(err) => errors.push(format!("{id}: {err}")),
                }
            }
        }
        Err(err) => errors.push(format!("starter.lib: {err}")),
    }
    let info = LibraryInfo {
        name: STARTER_LIBRARY_NAME.to_owned(),
        kind: LibraryKind::Builtin,
        root_path: None,
        symbol_count: entries.len(),
        model_dirs: Vec::new(),
    };
    (entries, info, errors)
}

#[cfg(test)]
mod tests;
