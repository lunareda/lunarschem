// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in Fundamental Component Library embedded as `.fsym` assets and parsed
//! lazily once per process via [`std::sync::OnceLock`].

use std::sync::OnceLock;

use ferroschem_core::MemoryLibrary;
use ferroschem_format::native::parse_symbol;

use super::catalog::{CatalogEntry, LibraryInfo, LibraryKind};

pub const FUNDAMENTALS_LIBRARY_NAME: &str = "fundamentals";

struct BuiltinSpec {
    id: &'static str,
    name: &'static str,
    category: &'static str,
    keywords: &'static [&'static str],
    fsym_text: &'static str,
}

const BUILTIN_SPECS: &[BuiltinSpec] = &[
    BuiltinSpec {
        id: "devices/res.sym",
        name: "res",
        category: "passives",
        keywords: &["resistor", "r", "ohm", "passive"],
        fsym_text: include_str!("../../assets/fundamentals/res.fsym"),
    },
    BuiltinSpec {
        id: "devices/capa.sym",
        name: "capa",
        category: "passives",
        keywords: &["capacitor", "cap", "c", "farad", "passive"],
        fsym_text: include_str!("../../assets/fundamentals/capa.fsym"),
    },
    BuiltinSpec {
        id: "devices/ind.sym",
        name: "ind",
        category: "passives",
        keywords: &["inductor", "coil", "l", "henry", "passive"],
        fsym_text: include_str!("../../assets/fundamentals/ind.fsym"),
    },
    BuiltinSpec {
        id: "devices/pot.sym",
        name: "pot",
        category: "passives",
        keywords: &["potentiometer", "trimmer", "divider", "resistor"],
        fsym_text: include_str!("../../assets/fundamentals/pot.fsym"),
    },
    BuiltinSpec {
        id: "devices/transformer.sym",
        name: "transformer",
        category: "passives",
        keywords: &["transformer", "coupled", "inductor", "winding"],
        fsym_text: include_str!("../../assets/fundamentals/transformer.fsym"),
    },
    BuiltinSpec {
        id: "devices/tline.sym",
        name: "tline",
        category: "passives",
        keywords: &["transmission", "line", "delay", "impedance", "tline"],
        fsym_text: include_str!("../../assets/fundamentals/tline.fsym"),
    },
    BuiltinSpec {
        id: "devices/vswitch.sym",
        name: "vswitch",
        category: "passives",
        keywords: &["switch", "relay", "voltage", "controlled"],
        fsym_text: include_str!("../../assets/fundamentals/vswitch.fsym"),
    },
    BuiltinSpec {
        id: "devices/vsource.sym",
        name: "vsource",
        category: "sources",
        keywords: &["voltage", "supply", "pulse", "sin", "ac", "dc"],
        fsym_text: include_str!("../../assets/fundamentals/vsource.fsym"),
    },
    BuiltinSpec {
        id: "devices/isource.sym",
        name: "isource",
        category: "sources",
        keywords: &["current", "bias", "dc", "ac", "pulse"],
        fsym_text: include_str!("../../assets/fundamentals/isource.fsym"),
    },
    BuiltinSpec {
        id: "devices/vcvs.sym",
        name: "vcvs",
        category: "sources",
        keywords: &["controlled", "dependent", "gain", "e"],
        fsym_text: include_str!("../../assets/fundamentals/vcvs.fsym"),
    },
    BuiltinSpec {
        id: "devices/vccs.sym",
        name: "vccs",
        category: "sources",
        keywords: &["transconductance", "gm", "controlled", "g"],
        fsym_text: include_str!("../../assets/fundamentals/vccs.fsym"),
    },
    BuiltinSpec {
        id: "devices/ccvs.sym",
        name: "ccvs",
        category: "sources",
        keywords: &["transresistance", "controlled", "h"],
        fsym_text: include_str!("../../assets/fundamentals/ccvs.fsym"),
    },
    BuiltinSpec {
        id: "devices/cccs.sym",
        name: "cccs",
        category: "sources",
        keywords: &["current", "gain", "controlled", "f"],
        fsym_text: include_str!("../../assets/fundamentals/cccs.fsym"),
    },
    BuiltinSpec {
        id: "devices/bsource.sym",
        name: "bsource",
        category: "sources",
        keywords: &["behavioral", "arbitrary", "expression", "b"],
        fsym_text: include_str!("../../assets/fundamentals/bsource.fsym"),
    },
    BuiltinSpec {
        id: "devices/bsource_diff.sym",
        name: "bsource_diff",
        category: "sources",
        keywords: &["behavioral", "differential", "amplifier", "gain", "b"],
        fsym_text: include_str!("../../assets/fundamentals/bsource_diff.fsym"),
    },
    BuiltinSpec {
        id: "devices/comparator_ideal.sym",
        name: "comparator_ideal",
        category: "sources",
        keywords: &["behavioral", "comparator", "tanh", "mixed-signal", "b"],
        fsym_text: include_str!("../../assets/fundamentals/comparator_ideal.fsym"),
    },
    BuiltinSpec {
        id: "devices/bsource_limiter.sym",
        name: "bsource_limiter",
        category: "sources",
        keywords: &["behavioral", "limiter", "tanh", "saturation", "clamp", "b"],
        fsym_text: include_str!("../../assets/fundamentals/bsource_limiter.fsym"),
    },
    BuiltinSpec {
        id: "devices/diode.sym",
        name: "diode",
        category: "actives",
        keywords: &["pn", "rectifier", "schottky", "semiconductor"],
        fsym_text: include_str!("../../assets/fundamentals/diode.fsym"),
    },
    BuiltinSpec {
        id: "devices/zener.sym",
        name: "zener",
        category: "actives",
        keywords: &["diode", "zener", "clamp", "reference"],
        fsym_text: include_str!("../../assets/fundamentals/zener.fsym"),
    },
    BuiltinSpec {
        id: "devices/schottky.sym",
        name: "schottky",
        category: "actives",
        keywords: &["diode", "schottky", "rectifier", "low-drop"],
        fsym_text: include_str!("../../assets/fundamentals/schottky.fsym"),
    },
    BuiltinSpec {
        id: "devices/led.sym",
        name: "led",
        category: "actives",
        keywords: &["diode", "led", "light", "indicator"],
        fsym_text: include_str!("../../assets/fundamentals/led.fsym"),
    },
    BuiltinSpec {
        id: "devices/npn.sym",
        name: "npn",
        category: "actives",
        keywords: &["bjt", "transistor", "bipolar"],
        fsym_text: include_str!("../../assets/fundamentals/npn.fsym"),
    },
    BuiltinSpec {
        id: "devices/pnp.sym",
        name: "pnp",
        category: "actives",
        keywords: &["bjt", "transistor", "bipolar"],
        fsym_text: include_str!("../../assets/fundamentals/pnp.fsym"),
    },
    BuiltinSpec {
        id: "devices/njfet.sym",
        name: "njfet",
        category: "actives",
        keywords: &["jfet", "njf", "fet", "transistor"],
        fsym_text: include_str!("../../assets/fundamentals/njfet.fsym"),
    },
    BuiltinSpec {
        id: "devices/pjfet.sym",
        name: "pjfet",
        category: "actives",
        keywords: &["jfet", "pjf", "fet", "transistor"],
        fsym_text: include_str!("../../assets/fundamentals/pjfet.fsym"),
    },
    BuiltinSpec {
        id: "devices/nmos.sym",
        name: "nmos",
        category: "actives",
        keywords: &["mosfet", "nfet", "fet", "cmos", "transistor"],
        fsym_text: include_str!("../../assets/fundamentals/nmos.fsym"),
    },
    BuiltinSpec {
        id: "devices/pmos.sym",
        name: "pmos",
        category: "actives",
        keywords: &["mosfet", "pfet", "fet", "cmos", "transistor"],
        fsym_text: include_str!("../../assets/fundamentals/pmos.fsym"),
    },
    BuiltinSpec {
        id: "devices/opamp_ideal.sym",
        name: "opamp_ideal",
        category: "actives",
        keywords: &["opamp", "amplifier", "operational", "differential"],
        fsym_text: include_str!("../../assets/fundamentals/opamp_ideal.fsym"),
    },
    BuiltinSpec {
        id: "devices/gnd.sym",
        name: "gnd",
        category: "ports",
        keywords: &["ground", "0", "vss", "reference", "global"],
        fsym_text: include_str!("../../assets/fundamentals/gnd.fsym"),
    },
    BuiltinSpec {
        id: "devices/vdd.sym",
        name: "vdd",
        category: "ports",
        keywords: &["power", "supply", "rail", "global"],
        fsym_text: include_str!("../../assets/fundamentals/vdd.fsym"),
    },
    BuiltinSpec {
        id: "devices/vss.sym",
        name: "vss",
        category: "ports",
        keywords: &["power", "supply", "vss", "negative", "global"],
        fsym_text: include_str!("../../assets/fundamentals/vss.fsym"),
    },
    BuiltinSpec {
        id: "devices/lab_pin.sym",
        name: "lab_pin",
        category: "ports",
        keywords: &["label", "net", "name", "wire"],
        fsym_text: include_str!("../../assets/fundamentals/lab_pin.fsym"),
    },
    BuiltinSpec {
        id: "devices/lab_wire.sym",
        name: "lab_wire",
        category: "ports",
        keywords: &["label", "net", "name", "wire"],
        fsym_text: include_str!("../../assets/fundamentals/lab_wire.fsym"),
    },
    BuiltinSpec {
        id: "devices/ipin.sym",
        name: "ipin",
        category: "ports",
        keywords: &["input", "port", "subcircuit", "pin"],
        fsym_text: include_str!("../../assets/fundamentals/ipin.fsym"),
    },
    BuiltinSpec {
        id: "devices/opin.sym",
        name: "opin",
        category: "ports",
        keywords: &["output", "port", "subcircuit", "pin"],
        fsym_text: include_str!("../../assets/fundamentals/opin.fsym"),
    },
    BuiltinSpec {
        id: "devices/iopin.sym",
        name: "iopin",
        category: "ports",
        keywords: &["inout", "bidirectional", "port", "subcircuit"],
        fsym_text: include_str!("../../assets/fundamentals/iopin.fsym"),
    },
    BuiltinSpec {
        id: "devices/noconn.sym",
        name: "noconn",
        category: "ports",
        keywords: &["nc", "unconnected", "floating", "dangling"],
        fsym_text: include_str!("../../assets/fundamentals/noconn.fsym"),
    },
    BuiltinSpec {
        id: "devices/bus_tap.sym",
        name: "bus_tap",
        category: "simulation",
        keywords: &["bus", "slice", "vector", "tap"],
        fsym_text: include_str!("../../assets/fundamentals/bus_tap.fsym"),
    },
    BuiltinSpec {
        id: "devices/ammeter.sym",
        name: "ammeter",
        category: "simulation",
        keywords: &["current", "probe", "sense", "measure"],
        fsym_text: include_str!("../../assets/fundamentals/ammeter.fsym"),
    },
    BuiltinSpec {
        id: "devices/spice_probe.sym",
        name: "spice_probe",
        category: "simulation",
        keywords: &["voltage", "probe", "save", "measure"],
        fsym_text: include_str!("../../assets/fundamentals/spice_probe.fsym"),
    },
    BuiltinSpec {
        id: "devices/vsource_arith.sym",
        name: "vsource_arith",
        category: "sources",
        keywords: &["behavioral", "arithmetic", "vsource", "e", "vol"],
        fsym_text: include_str!("../../assets/fundamentals/vsource_arith.fsym"),
    },
    BuiltinSpec {
        id: "devices/code_shown.sym",
        name: "code_shown",
        category: "simulation",
        keywords: &["spice", "directive", "tran", "ac", "op", "model", "lib"],
        fsym_text: include_str!("../../assets/fundamentals/code_shown.fsym"),
    },
    BuiltinSpec {
        id: "devices/code.sym",
        name: "code",
        category: "simulation",
        keywords: &["spice", "directive", "commands", "include"],
        fsym_text: include_str!("../../assets/fundamentals/code.fsym"),
    },
    BuiltinSpec {
        id: "devices/title.sym",
        name: "title",
        category: "simulation",
        keywords: &["titleblock", "banner", "annotation"],
        fsym_text: include_str!("../../assets/fundamentals/title.fsym"),
    },
    BuiltinSpec {
        id: "devices/launcher.sym",
        name: "launcher",
        category: "simulation",
        keywords: &["launcher", "annotation", "doc", "link"],
        fsym_text: include_str!("../../assets/fundamentals/launcher.fsym"),
    },
    BuiltinSpec {
        id: "digital/not.sym",
        name: "not",
        category: "digital",
        keywords: &["inverter", "not", "gate", "logic", "xspice"],
        fsym_text: include_str!("../../assets/fundamentals/digital/not.fsym"),
    },
    BuiltinSpec {
        id: "digital/and2.sym",
        name: "and2",
        category: "digital",
        keywords: &["and", "gate", "logic", "xspice"],
        fsym_text: include_str!("../../assets/fundamentals/digital/and2.fsym"),
    },
    BuiltinSpec {
        id: "digital/nand2.sym",
        name: "nand2",
        category: "digital",
        keywords: &["nand", "gate", "logic", "xspice"],
        fsym_text: include_str!("../../assets/fundamentals/digital/nand2.fsym"),
    },
    BuiltinSpec {
        id: "digital/or2.sym",
        name: "or2",
        category: "digital",
        keywords: &["or", "gate", "logic", "xspice"],
        fsym_text: include_str!("../../assets/fundamentals/digital/or2.fsym"),
    },
    BuiltinSpec {
        id: "digital/nor2.sym",
        name: "nor2",
        category: "digital",
        keywords: &["nor", "gate", "logic", "xspice"],
        fsym_text: include_str!("../../assets/fundamentals/digital/nor2.fsym"),
    },
    BuiltinSpec {
        id: "digital/xor2.sym",
        name: "xor2",
        category: "digital",
        keywords: &["xor", "gate", "logic", "xspice"],
        fsym_text: include_str!("../../assets/fundamentals/digital/xor2.fsym"),
    },
    BuiltinSpec {
        id: "digital/dff.sym",
        name: "dff",
        category: "digital",
        keywords: &["flip-flop", "dff", "register", "clock", "xspice"],
        fsym_text: include_str!("../../assets/fundamentals/digital/dff.fsym"),
    },
    BuiltinSpec {
        id: "digital/mux2.sym",
        name: "mux2",
        category: "digital",
        keywords: &["mux", "multiplexer", "selector", "logic", "xspice"],
        fsym_text: include_str!("../../assets/fundamentals/digital/mux2.fsym"),
    },
    BuiltinSpec {
        id: "digital/adc_bridge.sym",
        name: "adc_bridge",
        category: "digital",
        keywords: &["adc", "bridge", "mixed-signal", "threshold", "xspice"],
        fsym_text: include_str!("../../assets/fundamentals/digital/adc_bridge.fsym"),
    },
    BuiltinSpec {
        id: "digital/dac_bridge.sym",
        name: "dac_bridge",
        category: "digital",
        keywords: &["dac", "bridge", "mixed-signal", "driver", "xspice"],
        fsym_text: include_str!("../../assets/fundamentals/digital/dac_bridge.fsym"),
    },
];

/// Parsed process-wide Fundamental Component Library stored inside a [`OnceLock`].
#[derive(Debug)]
pub struct BuiltinFundamentals {
    pub memory: MemoryLibrary,
    pub entries: Vec<CatalogEntry>,
    pub info: LibraryInfo,
    /// Starter library parts (general component models), held in `memory` too.
    pub starter_entries: Vec<CatalogEntry>,
    pub starter_info: LibraryInfo,
    pub parse_errors: Vec<String>,
}

static BUILTIN_FUNDAMENTALS: OnceLock<BuiltinFundamentals> = OnceLock::new();

/// The `.fsym` text of built-in symbol `id`, such as `devices/npn.sym`.
#[must_use]
pub fn builtin_fsym_text(id: &str) -> Option<&'static str> {
    BUILTIN_SPECS
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.fsym_text)
}

/// Return the lazily parsed process-wide Fundamental Component Library.
#[must_use]
pub fn builtin_fundamentals() -> &'static BuiltinFundamentals {
    BUILTIN_FUNDAMENTALS.get_or_init(build_builtin_fundamentals)
}

fn build_builtin_fundamentals() -> BuiltinFundamentals {
    let mut memory = MemoryLibrary::new();
    let mut entries = Vec::with_capacity(BUILTIN_SPECS.len());
    let mut parse_errors = Vec::new();

    for spec in BUILTIN_SPECS {
        match parse_symbol(spec.fsym_text) {
            Ok(sym) => {
                let device_type = sym.props.get("type").map(str::to_owned);
                let description = sym.props.get("description").unwrap_or("").to_owned();
                let pin_count = Some(sym.pins.len());
                memory.insert_symbol(spec.id, sym);
                entries.push(CatalogEntry {
                    id: spec.id.to_owned(),
                    name: spec.name.to_owned(),
                    library: FUNDAMENTALS_LIBRARY_NAME.to_owned(),
                    library_kind: LibraryKind::Builtin,
                    category: spec.category.to_owned(),
                    device_type,
                    description,
                    keywords: spec.keywords.iter().map(|s| (*s).to_owned()).collect(),
                    pin_count,
                });
            }
            Err(err) => {
                parse_errors.push(format!("{}: {err}", spec.id));
            }
        }
    }

    let (starter_entries, starter_info, starter_errors) =
        super::starter::add_starter_parts(&mut memory);
    parse_errors.extend(starter_errors);

    let info = LibraryInfo {
        name: FUNDAMENTALS_LIBRARY_NAME.to_owned(),
        kind: LibraryKind::Builtin,
        root_path: None,
        symbol_count: entries.len(),
        model_dirs: Vec::new(),
    };

    BuiltinFundamentals {
        memory,
        entries,
        info,
        starter_entries,
        starter_info,
        parse_errors,
    }
}

#[cfg(test)]
mod tests;
