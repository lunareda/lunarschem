// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts of xschem's `devices` library that LunarSchem offers under another name or not at all, so that
//! a design drawn in xschem opens and runs. They are not in the parts browser.
//!
//! Only names, pins and netlist lines are xschem's: a design needs those to mean the same. The drawings
//! are LunarSchem's own. A part that is missing here ends a netlist with an error. It may be added when
//! its line is known to be the same as xschem's, or when it surely adds nothing to a SPICE netlist.

use std::fmt::Write as _;

use lunarschem_core::{MemoryLibrary, Pin, PinDirection, Point, SymbolResolver};
use lunarschem_format::native::parse_symbol;

/// A name and what it does in a VHDL or Verilog netlist: its `type`.
type Silent = (&'static str, &'static str);

/// Parts that add nothing to a SPICE netlist: they show a value, hold VHDL or Verilog code, or are the
/// outline of a connector. A part whose pins share a name is none of them, as it joins their nets.
const SILENT: &[Silent] = &[
    ("arch_declarations", "arch_declarations"),
    ("architecture", "architecture"),
    ("attributes", "attributes"),
    ("bindkeys_cheatsheet", "logo"),
    ("bus_connect_nolab", "show_label"),
    ("conn_14x1", "connector"),
    ("conn_3x1", "connector"),
    ("conn_4x1", "connector"),
    ("conn_6x1", "connector"),
    ("conn_8x1", "connector"),
    ("connector", "connector"),
    ("device_param_probe", "probe"),
    ("generic_pin", "generic"),
    ("jumper", "jumper"),
    ("lab_show", "show_label"),
    ("ngspice_get_expr", "probe"),
    ("ngspice_get_value", "probe"),
    ("ngspice_probe", "probe"),
    ("package", "package"),
    ("package_not_shown", "package"),
    ("port_attributes", "port_attributes"),
    ("scope", "scope"),
    ("scope2", "scope"),
    ("scope_ammeter", "scope"),
    ("title-2", "logo"),
    ("title-3", "logo"),
    ("use", "use"),
    ("verilog_preprocessor", "verilog_preprocessor"),
    ("verilog_timescale", "timescale"),
];

/// A part with a line in the netlist.
struct Part {
    name: &'static str,
    /// The part of LunarSchem whose drawing it takes; a box with its name otherwise.
    drawn_as: Option<&'static str>,
    kind: &'static str,
    format: &'static str,
    template: &'static str,
    /// In the order of the netlist line.
    pins: &'static [(&'static str, f64, f64)],
    /// Another property of the symbol.
    more: Option<(&'static str, &'static str)>,
}

const COMMANDS: &str = "name=s1 only_toplevel=false value=\"* SPICE directive\"";
const COMMANDS_FOR: &str =
    "name=COMMANDS simulator=ngspice only_toplevel=false value=\"* SPICE directive\"";
const MOS: &str = "@spiceprefix@name @pinlist @model w=@w l=@l @extra m=@m";
const MOS3: &str = "@name @pinlist @model m=@m";
const MOS_SUBSTRATE: &str = "@name @pinlist @substrate @model w=@w l=@l m=@m";
const NMOS_PINS: &[(&str, f64, f64)] = &[
    ("d", 20.0, -30.0),
    ("g", -20.0, 0.0),
    ("s", 20.0, 30.0),
    ("b", 20.0, 0.0),
];
const NMOS3_PINS: &[(&str, f64, f64)] = &[("d", 20.0, -30.0), ("g", -20.0, 0.0), ("s", 20.0, 30.0)];
const PMOS_PINS: &[(&str, f64, f64)] = &[
    ("d", 20.0, 30.0),
    ("g", -20.0, 0.0),
    ("s", 20.0, -30.0),
    ("b", 20.0, 0.0),
];
const PMOS3_PINS: &[(&str, f64, f64)] = &[("d", 20.0, 30.0), ("g", -20.0, 0.0), ("s", 20.0, -30.0)];
const TWO_PINS: &[(&str, f64, f64)] = &[("p", 0.0, -30.0), ("m", 0.0, 30.0)];

const fn part(
    name: &'static str,
    drawn_as: Option<&'static str>,
    kind: &'static str,
    format: &'static str,
    template: &'static str,
    pins: &'static [(&'static str, f64, f64)],
) -> Part {
    Part {
        name,
        drawn_as,
        kind,
        format,
        template,
        pins,
        more: None,
    }
}

const fn with(part: Part, key: &'static str, value: &'static str) -> Part {
    Part {
        more: Some((key, value)),
        ..part
    }
}

const CODE: Option<&str> = Some("code");
const CODE_SHOWN: Option<&str> = Some("code_shown");
const NMOS: Option<&str> = Some("nmos");
const PMOS: Option<&str> = Some("pmos");
const COMMAND: &str = "netlist_commands";

#[rustfmt::skip]
const PARTS: &[Part] = &[
    part("simulator_commands", CODE, COMMAND, "@value", COMMANDS_FOR, &[]),
    part("simulator_commands_shown", CODE_SHOWN, COMMAND, "@value", COMMANDS_FOR, &[]),
    part("netlist", CODE_SHOWN, COMMAND, "@value", COMMANDS, &[]),
    part("netlist_not_shown", CODE, COMMAND, "@value", COMMANDS, &[]),
    with(part("netlist_at_end", CODE_SHOWN, COMMAND, "@value", COMMANDS, &[]), "place", "end"),
    with(part("netlist_not_shown_at_end", CODE, COMMAND, "@value", COMMANDS, &[]), "place", "end"),
    part("param", None, "spice_parameters", ".param @value", "name=s1 value=\"w=10u\"", &[]),
    part("param_agauss", None, "spice_parameters", ".param @param = agauss(@value , @sigma , 1)",
        "name=s1 sigma=1u param=W value=10u", &[]),
    part("ic", None, "ic", ".IC V(@#0:net_name )=@value", "name=ic1 value=0", &[("p", 0.0, 0.0)]),
    part("k", None, "coupler", "@name @L1 @L2 @K", "name=K1 K=0.9 L1=L1 L2=L2", &[]),
    part("parax_cap", None, "parax_cap", "@name @pinlist @gnd @value m=@m", "name=C1 gnd=0 value=4f m=1",
        &[("p", 0.0, -10.0)]),
    part("spice_probe_vdiff", None, "probe", ".save v( @@p ) v( @@m )", "name=p1",
        &[("p", 0.0, -20.0), ("m", 0.0, 20.0)]),
    part("asrc", Some("bsource"), "source", "@name @pinlist @function", "name=B1 function=\"v=tanh(v(1))\"",
        TWO_PINS),
    part("capa-2", Some("capa"), "polarized_capacitor", "@name @pinlist @value m=@m", "name=C1 m=1 value=1p",
        TWO_PINS),
    part("connect", Some("res"), "resistor", "@name @pinlist 0.01 m=@m", "name=R1 m=1", TWO_PINS),
    part("res_ac", Some("res"), "resistor", "@name @pinlist @value ac=@ac m=@m", "name=R1 value=1k ac=1k m=1",
        &[("P", 0.0, -30.0), ("M", 0.0, 30.0)]),
    part("sqwsource", Some("vsource"), "vsource",
        "@name @pinlist pulse 0 @vhi '0.495/ @freq ' '0.01/@freq ' '0.01/@freq ' '0.49/@freq ' '1/@freq '",
        "name=V1 vhi=3 freq=1e6", TWO_PINS),
    part("delay_line", None, "transmission_line", "@name @pinlist z0=@z0 td=@td", "name=T1 z0=50 td=10n",
        &[("nap", -80.0, -10.0), ("nam", -80.0, 10.0), ("nbp", 80.0, -10.0), ("nbm", 80.0, 10.0)]),
    part("switch_ngspice", None, "switch", "@name @@P @@M @@CP @@CM @model",
        "name=S1 model=SW1 device_model=\".MODEL SW1 SW VT=0.9 VH=0.01 RON=0.01 ROFF=10G\"",
        &[("CP", -40.0, 0.0), ("P", 0.0, -30.0), ("M", 0.0, 30.0), ("CM", -40.0, 20.0)]),
    part("nmos4", NMOS, "nmos", MOS, "name=M1 model=nmos w=5u l=0.18u del=0 m=1", NMOS_PINS),
    part("pmos4", PMOS, "pmos", MOS, "name=M1 model=pmos w=5u l=0.18u del=0 m=1", PMOS_PINS),
    part("nmos4_depl", NMOS, "nmos", MOS, "name=M1 model=nmos_depl w=5u l=0.18u del=0 m=1", NMOS_PINS),
    part("rnmos4", NMOS, "nmos", MOS, "name=M1 model=nmos w=5u l=0.18u del=0 m=1", NMOS_PINS),
    part("nmos3", NMOS, "nmos", MOS3, "name=X1 model=irf540 m=1", NMOS3_PINS),
    part("pmos3", PMOS, "pmos", MOS3, "name=X1 model=irf5305 m=1", PMOS3_PINS),
    part("nmos-sub", NMOS, "nmos", MOS_SUBSTRATE, "name=M1 model=nmos substrate=VSS w=5u l=0.18u m=1", NMOS3_PINS),
    part("pmos-sub", PMOS, "pmos", MOS_SUBSTRATE, "name=M1 model=pmos substrate=VCC w=5u l=0.18u m=1", PMOS3_PINS),
];

/// Whether the file name of `reference` is that of one of these parts.
pub(super) fn is_xschem_part(reference: &str) -> bool {
    let file = reference.trim().rsplit(['/', '\\']).next().unwrap_or("");
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    SILENT.iter().any(|(name, _)| *name == stem) || PARTS.iter().any(|part| part.name == stem)
}

/// Whether a cell of the user's may well have the name of the part `reference`. The others are names
/// that only designs from xschem have.
pub(super) fn may_be_a_cell(reference: &str) -> bool {
    let only_xschem = ["simulator_commands", "ngspice_", "title-", "bindkeys_"];
    is_xschem_part(reference) && !only_xschem.iter().any(|name| reference.contains(name))
}

/// The template and the line in a Verilog netlist of the two silent parts that have one.
fn verilog_line(kind: &str) -> Option<(&'static str, &'static str)> {
    match kind {
        "timescale" => Some((
            "name=s1 timestep=100ps precision=100ps",
            "`timescale @timestep / @precision",
        )),
        "verilog_preprocessor" => Some(("name=s1 string=\"\"", "@string")),
        _ => None,
    }
}

/// A box around `pins` with `label` in it.
fn boxed(label: &str, pins: &[(&str, f64, f64)]) -> String {
    let (mut x, mut y) = (30.0_f64, 10.0_f64);
    for (_, px, py) in pins {
        x = x.max(px.abs() - 10.0);
        y = y.max(py.abs() - 10.0);
    }
    let mut text = format!(
        "(lunarschem_sym\n  (version 1)\n  (rect (layer symbol_body) (from {} {}) (to {x} {y}))\n",
        -x, -y
    );
    for (_, px, py) in pins {
        let _ = writeln!(
            text,
            "  (line (layer symbol_body) (from {px} {py}) (to {} {}))",
            px.clamp(-x, x),
            py.clamp(-y, y)
        );
    }
    let _ = writeln!(
        text,
        "  (text \"{label}\" (layer text) (at {} -4) (rot 0) (flip false) (scale 0.16 0.16))\n)",
        4.0 - x
    );
    text
}

/// Add the parts to `memory`, which has the built-in ones already. Returns what could not be read.
pub(super) fn add_xschem_parts(memory: &mut MemoryLibrary) -> Vec<String> {
    let mut errors = Vec::new();
    for (name, kind) in SILENT {
        match parse_symbol(&boxed(name, &[])) {
            Ok(mut symbol) => {
                symbol.props.set("type", *kind);
                if let Some((template, line)) = verilog_line(kind) {
                    symbol.props.set("template", template);
                    symbol.props.set("verilog_format", line);
                } else {
                    symbol.props.set("template", "name=l1");
                }
                symbol.props.set("spice_ignore", "true");
                memory.insert_symbol(format!("devices/{name}.sym"), symbol);
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    for part in PARTS {
        let base = part.drawn_as.and_then(|base| {
            memory
                .resolve_symbol(&format!("devices/{base}.sym"))
                .cloned()
        });
        let symbol = match base {
            Some(symbol) => Ok(symbol),
            None => parse_symbol(&boxed(part.name, part.pins)),
        };
        let mut symbol = match symbol {
            Ok(symbol) => symbol,
            Err(e) => {
                errors.push(format!("{}: {e}", part.name));
                continue;
            }
        };
        symbol.props = lunarschem_core::Properties::default();
        symbol.props.set("type", part.kind);
        symbol.props.set("format", part.format);
        symbol.props.set("template", part.template);
        if let Some((key, value)) = part.more {
            symbol.props.set(key, value);
        }
        symbol.pins = part
            .pins
            .iter()
            .map(|(name, x, y)| Pin::new(*name, PinDirection::InOut, Point::new(*x, *y)))
            .collect();
        memory.insert_symbol(format!("devices/{}.sym", part.name), symbol);
    }
    errors
}

#[cfg(test)]
pub(super) const fn count() -> usize {
    SILENT.len() + PARTS.len()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;

    /// The lines were compared with xschem's own netlists. What it would have to leave out, or put in
    /// for a cell of the user's, stays an error.
    #[test]
    fn xschem_parts_write_their_line_or_nothing() -> Result<(), Box<dyn std::error::Error>> {
        let memory = &crate::builtin_fundamentals().memory;
        for (name, _) in super::SILENT {
            assert!(memory.contains_symbol_path(&format!("devices/{name}.sym")));
        }
        let mut s = Session::new();
        s.execute(
            "doc.load",
            &json!({ "text": "v {xschem version=3.4.8}\n\
                N 20 -30 100 -30 {lab=D}\nN -20 0 -100 0 {lab=G}\nN 20 30 100 30 {lab=S}\nN 20 0 100 0 {lab=B}\n\
                C {devices/nmos4.sym} 0 0 0 0 {name=M1 model=n1 w=2u l=1u m=1}\n\
                C {devices/ngspice_probe.sym} 100 -30 0 0 {name=r1}\n\
                C {lab_show.sym} -100 0 0 0 {name=l1}\n\
                C {devices/param.sym} 0 300 0 0 {name=s1 value=\"vdd=1.8\"}\n\
                C {connector.sym} 0 350 0 0 {name=x3}\n\
                C {devices/scope.sym} 0 380 0 0 {name=l2}\n\
                C {title-3.sym} 0 390 0 0 {name=l3}\n\
                C {devices/short.sym} 0 400 0 0 {name=x1}\n\
                C {mylib/connect.sym} 0 500 0 0 {name=x2}\n" }),
        )?;
        let out = s.execute("netlist.spice", &json!({}))?;
        let text = out["spice"].as_str().unwrap_or_default();
        assert!(text.contains("M1 D G S B n1 w=2u l=1u"), "{text}");
        assert!(text.contains(".param vdd=1.8"), "{text}");
        assert_eq!(
            text.lines().filter(|l| !l.starts_with(['*', '.'])).count(),
            1,
            "{text}"
        );
        let left_out = out["diagnostics"].to_string();
        assert_eq!(left_out.matches("instance_name").count(), 2, "{left_out}");
        // A bare name may be that of a missing cell, which is said.
        assert_eq!(left_out.matches("StandIn").count(), 2, "{left_out}");
        assert!(left_out.contains(r#""part":"devices/connector.sym""#));
        assert!(left_out.contains(r#""symbol":"lab_show.sym""#));
        assert!(left_out.contains("short.sym") && left_out.contains("mylib/connect.sym"));
        Ok(())
    }
}
