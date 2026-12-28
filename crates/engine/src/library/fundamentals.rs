// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in Fundamental Component Library embedded as `.lsym` assets and parsed
//! lazily once per process via [`std::sync::OnceLock`].

use std::sync::OnceLock;

use lunarschem_core::MemoryLibrary;
use lunarschem_format::native::parse_symbol;

use super::catalog::{CatalogEntry, LibraryInfo, LibraryKind};

pub const FUNDAMENTALS_LIBRARY_NAME: &str = "fundamentals";

struct BuiltinSpec {
    id: &'static str,
    name: &'static str,
    category: &'static str,
    keywords: &'static [&'static str],
    lsym_text: &'static str,
}

const BUILTIN_SPECS: &[BuiltinSpec] = &[
    BuiltinSpec {
        id: "devices/res.sym",
        name: "res",
        category: "passives",
        keywords: &["resistor", "r", "ohm", "passive"],
        lsym_text: include_str!("../../assets/fundamentals/res.lsym"),
    },
    BuiltinSpec {
        id: "devices/capa.sym",
        name: "capa",
        category: "passives",
        keywords: &["capacitor", "cap", "c", "farad", "passive"],
        lsym_text: include_str!("../../assets/fundamentals/capa.lsym"),
    },
    BuiltinSpec {
        id: "devices/ind.sym",
        name: "ind",
        category: "passives",
        keywords: &["inductor", "coil", "l", "henry", "passive"],
        lsym_text: include_str!("../../assets/fundamentals/ind.lsym"),
    },
    BuiltinSpec {
        id: "devices/pot.sym",
        name: "pot",
        category: "passives",
        keywords: &["potentiometer", "trimmer", "divider", "resistor"],
        lsym_text: include_str!("../../assets/fundamentals/pot.lsym"),
    },
    BuiltinSpec {
        id: "devices/transformer.sym",
        name: "transformer",
        category: "passives",
        keywords: &["transformer", "coupled", "inductor", "winding"],
        lsym_text: include_str!("../../assets/fundamentals/transformer.lsym"),
    },
    BuiltinSpec {
        id: "devices/tline.sym",
        name: "tline",
        category: "passives",
        keywords: &["transmission", "line", "delay", "impedance", "tline"],
        lsym_text: include_str!("../../assets/fundamentals/tline.lsym"),
    },
    BuiltinSpec {
        id: "devices/vswitch.sym",
        name: "vswitch",
        category: "passives",
        keywords: &["switch", "relay", "voltage", "controlled"],
        lsym_text: include_str!("../../assets/fundamentals/vswitch.lsym"),
    },
    BuiltinSpec {
        id: "devices/vsource.sym",
        name: "vsource",
        category: "sources",
        keywords: &["voltage", "supply", "pulse", "sin", "ac", "dc"],
        lsym_text: include_str!("../../assets/fundamentals/vsource.lsym"),
    },
    BuiltinSpec {
        id: "devices/isource.sym",
        name: "isource",
        category: "sources",
        keywords: &["current", "bias", "dc", "ac", "pulse"],
        lsym_text: include_str!("../../assets/fundamentals/isource.lsym"),
    },
    BuiltinSpec {
        id: "devices/vcvs.sym",
        name: "vcvs",
        category: "sources",
        keywords: &["controlled", "dependent", "gain", "e"],
        lsym_text: include_str!("../../assets/fundamentals/vcvs.lsym"),
    },
    BuiltinSpec {
        id: "devices/vccs.sym",
        name: "vccs",
        category: "sources",
        keywords: &["transconductance", "gm", "controlled", "g"],
        lsym_text: include_str!("../../assets/fundamentals/vccs.lsym"),
    },
    BuiltinSpec {
        id: "devices/ccvs.sym",
        name: "ccvs",
        category: "sources",
        keywords: &["transresistance", "controlled", "h"],
        lsym_text: include_str!("../../assets/fundamentals/ccvs.lsym"),
    },
    BuiltinSpec {
        id: "devices/cccs.sym",
        name: "cccs",
        category: "sources",
        keywords: &["current", "gain", "controlled", "f"],
        lsym_text: include_str!("../../assets/fundamentals/cccs.lsym"),
    },
    BuiltinSpec {
        id: "devices/bsource.sym",
        name: "bsource",
        category: "sources",
        keywords: &["behavioral", "arbitrary", "expression", "b"],
        lsym_text: include_str!("../../assets/fundamentals/bsource.lsym"),
    },
    BuiltinSpec {
        id: "devices/bsource_diff.sym",
        name: "bsource_diff",
        category: "sources",
        keywords: &["behavioral", "differential", "amplifier", "gain", "b"],
        lsym_text: include_str!("../../assets/fundamentals/bsource_diff.lsym"),
    },
    BuiltinSpec {
        id: "devices/comparator_ideal.sym",
        name: "comparator_ideal",
        category: "sources",
        keywords: &["behavioral", "comparator", "tanh", "mixed-signal", "b"],
        lsym_text: include_str!("../../assets/fundamentals/comparator_ideal.lsym"),
    },
    BuiltinSpec {
        id: "devices/bsource_limiter.sym",
        name: "bsource_limiter",
        category: "sources",
        keywords: &["behavioral", "limiter", "tanh", "saturation", "clamp", "b"],
        lsym_text: include_str!("../../assets/fundamentals/bsource_limiter.lsym"),
    },
    BuiltinSpec {
        id: "devices/diode.sym",
        name: "diode",
        category: "actives",
        keywords: &["pn", "rectifier", "schottky", "semiconductor"],
        lsym_text: include_str!("../../assets/fundamentals/diode.lsym"),
    },
    BuiltinSpec {
        id: "devices/zener.sym",
        name: "zener",
        category: "actives",
        keywords: &["diode", "zener", "clamp", "reference"],
        lsym_text: include_str!("../../assets/fundamentals/zener.lsym"),
    },
    BuiltinSpec {
        id: "devices/schottky.sym",
        name: "schottky",
        category: "actives",
        keywords: &["diode", "schottky", "rectifier", "low-drop"],
        lsym_text: include_str!("../../assets/fundamentals/schottky.lsym"),
    },
    BuiltinSpec {
        id: "devices/led.sym",
        name: "led",
        category: "actives",
        keywords: &["diode", "led", "light", "indicator"],
        lsym_text: include_str!("../../assets/fundamentals/led.lsym"),
    },
    BuiltinSpec {
        id: "devices/npn.sym",
        name: "npn",
        category: "actives",
        keywords: &["bjt", "transistor", "bipolar"],
        lsym_text: include_str!("../../assets/fundamentals/npn.lsym"),
    },
    BuiltinSpec {
        id: "devices/pnp.sym",
        name: "pnp",
        category: "actives",
        keywords: &["bjt", "transistor", "bipolar"],
        lsym_text: include_str!("../../assets/fundamentals/pnp.lsym"),
    },
    BuiltinSpec {
        id: "devices/njfet.sym",
        name: "njfet",
        category: "actives",
        keywords: &["jfet", "njf", "fet", "transistor"],
        lsym_text: include_str!("../../assets/fundamentals/njfet.lsym"),
    },
    BuiltinSpec {
        id: "devices/pjfet.sym",
        name: "pjfet",
        category: "actives",
        keywords: &["jfet", "pjf", "fet", "transistor"],
        lsym_text: include_str!("../../assets/fundamentals/pjfet.lsym"),
    },
    BuiltinSpec {
        id: "devices/nmos.sym",
        name: "nmos",
        category: "actives",
        keywords: &["mosfet", "nfet", "fet", "cmos", "transistor"],
        lsym_text: include_str!("../../assets/fundamentals/nmos.lsym"),
    },
    BuiltinSpec {
        id: "devices/pmos.sym",
        name: "pmos",
        category: "actives",
        keywords: &["mosfet", "pfet", "fet", "cmos", "transistor"],
        lsym_text: include_str!("../../assets/fundamentals/pmos.lsym"),
    },
    BuiltinSpec {
        id: "devices/opamp_ideal.sym",
        name: "opamp_ideal",
        category: "actives",
        keywords: &["opamp", "amplifier", "operational", "differential"],
        lsym_text: include_str!("../../assets/fundamentals/opamp_ideal.lsym"),
    },
    BuiltinSpec {
        id: "devices/gnd.sym",
        name: "gnd",
        category: "ports",
        keywords: &["ground", "0", "vss", "reference", "global"],
        lsym_text: include_str!("../../assets/fundamentals/gnd.lsym"),
    },
    BuiltinSpec {
        id: "devices/vdd.sym",
        name: "vdd",
        category: "ports",
        keywords: &["power", "supply", "rail", "global"],
        lsym_text: include_str!("../../assets/fundamentals/vdd.lsym"),
    },
    BuiltinSpec {
        id: "devices/vss.sym",
        name: "vss",
        category: "ports",
        keywords: &["power", "supply", "vss", "negative", "global"],
        lsym_text: include_str!("../../assets/fundamentals/vss.lsym"),
    },
    BuiltinSpec {
        id: "devices/lab_pin.sym",
        name: "lab_pin",
        category: "ports",
        keywords: &["label", "net", "name", "wire"],
        lsym_text: include_str!("../../assets/fundamentals/lab_pin.lsym"),
    },
    BuiltinSpec {
        id: "devices/lab_wire.sym",
        name: "lab_wire",
        category: "ports",
        keywords: &["label", "net", "name", "wire"],
        lsym_text: include_str!("../../assets/fundamentals/lab_wire.lsym"),
    },
    BuiltinSpec {
        id: "devices/ipin.sym",
        name: "ipin",
        category: "ports",
        keywords: &["input", "port", "subcircuit", "pin"],
        lsym_text: include_str!("../../assets/fundamentals/ipin.lsym"),
    },
    BuiltinSpec {
        id: "devices/opin.sym",
        name: "opin",
        category: "ports",
        keywords: &["output", "port", "subcircuit", "pin"],
        lsym_text: include_str!("../../assets/fundamentals/opin.lsym"),
    },
    BuiltinSpec {
        id: "devices/iopin.sym",
        name: "iopin",
        category: "ports",
        keywords: &["inout", "bidirectional", "port", "subcircuit"],
        lsym_text: include_str!("../../assets/fundamentals/iopin.lsym"),
    },
    BuiltinSpec {
        id: "devices/noconn.sym",
        name: "noconn",
        category: "ports",
        keywords: &["nc", "unconnected", "floating", "dangling"],
        lsym_text: include_str!("../../assets/fundamentals/noconn.lsym"),
    },
    BuiltinSpec {
        id: "devices/bus_tap.sym",
        name: "bus_tap",
        category: "simulation",
        keywords: &["bus", "slice", "vector", "tap"],
        lsym_text: include_str!("../../assets/fundamentals/bus_tap.lsym"),
    },
    BuiltinSpec {
        id: "devices/ammeter.sym",
        name: "ammeter",
        category: "simulation",
        keywords: &["current", "probe", "sense", "measure"],
        lsym_text: include_str!("../../assets/fundamentals/ammeter.lsym"),
    },
    BuiltinSpec {
        id: "devices/spice_probe.sym",
        name: "spice_probe",
        category: "simulation",
        keywords: &["voltage", "probe", "save", "measure"],
        lsym_text: include_str!("../../assets/fundamentals/spice_probe.lsym"),
    },
    BuiltinSpec {
        id: "devices/vsource_arith.sym",
        name: "vsource_arith",
        category: "sources",
        keywords: &["behavioral", "arithmetic", "vsource", "e", "vol"],
        lsym_text: include_str!("../../assets/fundamentals/vsource_arith.lsym"),
    },
    BuiltinSpec {
        id: "devices/code_shown.sym",
        name: "code_shown",
        category: "simulation",
        keywords: &["spice", "directive", "tran", "ac", "op", "model", "lib"],
        lsym_text: include_str!("../../assets/fundamentals/code_shown.lsym"),
    },
    BuiltinSpec {
        id: "devices/code.sym",
        name: "code",
        category: "simulation",
        keywords: &["spice", "directive", "commands", "include"],
        lsym_text: include_str!("../../assets/fundamentals/code.lsym"),
    },
    BuiltinSpec {
        id: "devices/title.sym",
        name: "title",
        category: "simulation",
        keywords: &["titleblock", "banner", "annotation"],
        lsym_text: include_str!("../../assets/fundamentals/title.lsym"),
    },
    BuiltinSpec {
        id: "devices/launcher.sym",
        name: "launcher",
        category: "simulation",
        keywords: &["launcher", "annotation", "doc", "link"],
        lsym_text: include_str!("../../assets/fundamentals/launcher.lsym"),
    },
    BuiltinSpec {
        id: "digital/not.sym",
        name: "not",
        category: "digital",
        keywords: &["inverter", "not", "gate", "logic", "xspice"],
        lsym_text: include_str!("../../assets/fundamentals/digital/not.lsym"),
    },
    BuiltinSpec {
        id: "digital/and2.sym",
        name: "and2",
        category: "digital",
        keywords: &["and", "gate", "logic", "xspice"],
        lsym_text: include_str!("../../assets/fundamentals/digital/and2.lsym"),
    },
    BuiltinSpec {
        id: "digital/nand2.sym",
        name: "nand2",
        category: "digital",
        keywords: &["nand", "gate", "logic", "xspice"],
        lsym_text: include_str!("../../assets/fundamentals/digital/nand2.lsym"),
    },
    BuiltinSpec {
        id: "digital/or2.sym",
        name: "or2",
        category: "digital",
        keywords: &["or", "gate", "logic", "xspice"],
        lsym_text: include_str!("../../assets/fundamentals/digital/or2.lsym"),
    },
    BuiltinSpec {
        id: "digital/nor2.sym",
        name: "nor2",
        category: "digital",
        keywords: &["nor", "gate", "logic", "xspice"],
        lsym_text: include_str!("../../assets/fundamentals/digital/nor2.lsym"),
    },
    BuiltinSpec {
        id: "digital/xor2.sym",
        name: "xor2",
        category: "digital",
        keywords: &["xor", "gate", "logic", "xspice"],
        lsym_text: include_str!("../../assets/fundamentals/digital/xor2.lsym"),
    },
    BuiltinSpec {
        id: "digital/dff.sym",
        name: "dff",
        category: "digital",
        keywords: &["flip-flop", "dff", "register", "clock", "xspice"],
        lsym_text: include_str!("../../assets/fundamentals/digital/dff.lsym"),
    },
    BuiltinSpec {
        id: "digital/mux2.sym",
        name: "mux2",
        category: "digital",
        keywords: &["mux", "multiplexer", "selector", "logic", "xspice"],
        lsym_text: include_str!("../../assets/fundamentals/digital/mux2.lsym"),
    },
    BuiltinSpec {
        id: "digital/adc_bridge.sym",
        name: "adc_bridge",
        category: "digital",
        keywords: &["adc", "bridge", "mixed-signal", "threshold", "xspice"],
        lsym_text: include_str!("../../assets/fundamentals/digital/adc_bridge.lsym"),
    },
    BuiltinSpec {
        id: "digital/dac_bridge.sym",
        name: "dac_bridge",
        category: "digital",
        keywords: &["dac", "bridge", "mixed-signal", "driver", "xspice"],
        lsym_text: include_str!("../../assets/fundamentals/digital/dac_bridge.lsym"),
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

/// The `.lsym` text of built-in symbol `id`, such as `devices/npn.sym`.
#[must_use]
pub fn builtin_lsym_text(id: &str) -> Option<&'static str> {
    BUILTIN_SPECS
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.lsym_text)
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
        match parse_symbol(spec.lsym_text) {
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

    parse_errors.extend(super::xschem_parts::add_xschem_parts(&mut memory));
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
