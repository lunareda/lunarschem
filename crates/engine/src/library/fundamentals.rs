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
];

/// Parsed process-wide Fundamental Component Library stored inside a [`OnceLock`].
#[derive(Debug)]
pub struct BuiltinFundamentals {
    pub memory: MemoryLibrary,
    pub entries: Vec<CatalogEntry>,
    pub info: LibraryInfo,
    pub parse_errors: Vec<String>,
}

static BUILTIN_FUNDAMENTALS: OnceLock<BuiltinFundamentals> = OnceLock::new();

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
        parse_errors,
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_core::SymbolResolver;
    use ferroschem_format::xschem;
    use ferroschem_render::HasBounds;

    use super::*;

    #[test]
    fn parses_all_builtin_fundamentals_with_bounds_and_xschem_roundtrip() -> Result<(), String> {
        let builtins = builtin_fundamentals();
        assert!(
            builtins.parse_errors.is_empty(),
            "builtin parse errors: {:?}",
            builtins.parse_errors
        );
        assert_eq!(builtins.entries.len(), 35);
        assert_eq!(builtins.memory.symbol_count(), 35);

        for entry in &builtins.entries {
            let sym = builtins
                .memory
                .resolve_symbol(&entry.id)
                .ok_or_else(|| format!("registered symbol `{}` must resolve", entry.id))?;
            assert!(
                sym.bounds().is_some(),
                "symbol `{}` should have non-empty bounds",
                entry.id
            );
            let xschem_text = xschem::write_symbol(sym);
            let reparsed = xschem::parse_symbol(&xschem_text)
                .map_err(|e| format!("failed xschem round-trip for {}: {e}", entry.id))?;
            assert_eq!(reparsed.pins.len(), sym.pins.len());
        }
        Ok(())
    }
}
