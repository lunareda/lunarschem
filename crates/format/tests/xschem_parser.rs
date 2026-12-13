// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_format::xschem::parser` through the public API.

use ferroschem_core::{LayerRole, PinDirection, Point, Rotation};
use ferroschem_format::xschem::parser::{parse_document, parse_schematic, parse_symbol};
use ferroschem_format::{FormatError, ParseLimits};

#[test]
fn parses_real_res_sym_into_first_class_pins_and_semantic_layers() -> Result<(), FormatError> {
    let res_sym = r#"v {xschem version=3.4.8RC file_version=1.2
* Copyright (C) 1998-2026 Stefan Frederik Schippers
}
G {}
K {type=resistor
format="@name @pinlist @value m=@m"
template="name=R1
value=1k
footprint=1206
device=resistor
m=1"
}
V {}
S {}
F {}
E {}
L 4 0 20 0 30 {}
L 4 0 20 7.5 17.5 {}
B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout propag=1 pinnumber=1 goto=1}
B 5 -2.5 27.5 2.5 32.5 {name=M dir=inout propag=0 pinnumber=2 goto=0}
T {@#0:pinnumber} -10 -26.25 0 1 0.2 0.2 {layer=13}
T {@#0:net_name} 10 -28.75 0 0 0.15 0.15 {layer=15 hide=instance}
T {@name} 15 -18.75 0 0 0.2 0.2 {}
T {@spice_get_current} -10 5 0 1 0.2 0.2 {layer=17}
"#;

    let sym = parse_symbol(res_sym)?;
    assert_eq!(
        sym.comment,
        "* Copyright (C) 1998-2026 Stefan Frederik Schippers\n"
    );
    assert_eq!(sym.props.get("type"), Some("resistor"));
    assert_eq!(sym.graphics.lines.len(), 2);
    assert_eq!(sym.graphics.lines[0].layer, LayerRole::SymbolBody);
    assert!(sym.graphics.rects.is_empty());

    // Layer-5 boxes became first-class Pins!
    assert_eq!(sym.pins.len(), 2);
    assert_eq!(sym.pins[0].name, "P");
    assert_eq!(sym.pins[0].dir, PinDirection::InOut);
    assert_eq!(sym.pins[0].pos, Point::new(0.0, -30.0));
    assert_eq!(sym.pins[0].size, Point::new(5.0, 5.0));
    assert_eq!(sym.pins[0].props.get("pinnumber"), Some("1"));
    assert_eq!(sym.pins[0].props.get("propag"), Some("1"));
    assert_eq!(
        sym.pins[0].bounds(),
        (Point::new(-2.5, -32.5), Point::new(2.5, -27.5))
    );

    // Text layers were extracted from `layer=` properties into `LayerRole`
    assert_eq!(sym.graphics.texts.len(), 4);
    assert_eq!(sym.graphics.texts[0].layer, LayerRole::PinAnnotation);
    assert!(sym.graphics.texts[0].props.is_empty());
    assert_eq!(sym.graphics.texts[1].layer, LayerRole::NetAnnotation);
    assert_eq!(sym.graphics.texts[1].props.get("hide"), Some("instance"));
    assert_eq!(sym.graphics.texts[2].layer, LayerRole::Text);
    assert_eq!(sym.graphics.texts[3].layer, LayerRole::SimAnnotation);
    Ok(())
}

#[test]
fn parses_polygons_arcs_wires_instances_and_embedded_symbols() -> Result<(), FormatError> {
    let sch_text = r#"v {xschem version=3.4.4 file_version=1.2}
G {}
K {}
V {}
S {.tran 1n 100n}
E {}
A 4 0 0 15 270 360 {}
P 4 4 20 30 13.75 13.75 3.75 23.75 20 30 {fill=true}
N 440 -160 440 -100 {lab=P1}
C {res.sym} 190 -380 3 1 {name=Rbx value=3.723}
[
v {xschem version=3.4.4 file_version=1.2}
K {type=resistor}
G {}
V {}
S {}
E {}
L 4 0 -30 0 30 {}
B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}
]
"#;

    let doc = parse_document(sch_text)?;
    let Some(sch) = doc.as_schematic() else {
        return Err(FormatError::Syntax("expected schematic".into()));
    };

    assert_eq!(sch.netlist_blocks.get("spice"), Some(".tran 1n 100n"));
    assert_eq!(sch.graphics.arcs.len(), 1);
    assert_eq!(sch.graphics.arcs[0].radius, 15.0);
    assert_eq!(sch.graphics.polygons.len(), 1);
    assert_eq!(sch.graphics.polygons[0].points.len(), 4);
    assert_eq!(sch.wires.len(), 1);
    assert_eq!(sch.wires[0].label(), Some("P1"));
    assert_eq!(sch.instances.len(), 1);
    assert_eq!(sch.instances[0].symbol, "res.sym");
    assert_eq!(sch.instances[0].rot, Rotation::Deg270);
    assert!(sch.instances[0].flip);
    assert_eq!(sch.instances[0].instance_name(), Some("Rbx"));

    let Some(embedded) = &sch.instances[0].embedded_symbol else {
        return Err(FormatError::Syntax("expected embedded symbol".into()));
    };
    assert_eq!(embedded.props.get("type"), Some("resistor"));
    assert_eq!(embedded.pins.len(), 1);
    assert_eq!(embedded.pins[0].name, "P");
    Ok(())
}

#[test]
fn rejects_malformed_or_hostile_records_without_panicking() {
    assert!(parse_schematic("L 4 0 20 0 not_a_float {}").is_err());
    assert!(parse_schematic("L 4 0 20 0 NaN {}").is_err());
    assert!(parse_schematic("C {res.sym} 0 0 9 0 {}").is_err());
    assert!(parse_schematic("C {res.sym} 0 0 0 2 {}").is_err());
    assert!(parse_schematic("P 4 99999999 0 0 {}").is_err());
    assert!(parse_schematic("[\nv {}\n]").is_err());
    assert!(parse_schematic("C {res.sym} 0 0 0 0 {}\n[\nv {}").is_err());

    let mut deeply_nested = String::new();
    for _ in 0..=ParseLimits::DEFAULT.max_nesting_depth {
        deeply_nested.push_str("C {sub.sym} 0 0 0 0 {}\n[\n");
    }
    assert_eq!(
        parse_schematic(&deeply_nested),
        Err(FormatError::InputTooLarge {
            size: ParseLimits::DEFAULT.max_nesting_depth + 1,
            max: ParseLimits::DEFAULT.max_nesting_depth,
        })
    );
}

#[test]
fn parses_apache_header_quotes_and_stray_trailing_property_quote() -> Result<(), FormatError> {
    let sch_text = r#"v {xschem version=3.4.8RC file_version=1.3
* Licensed under the Apache License, Version 2.0 (the "License");
* distributed under the License is distributed on an "AS IS" BASIS,
}
G {}
K {}
V {}
S {}
F {}
E {}
C {simulator_commands_shown.sym} 1120 -970 0 0 {name=Simulator
simulator=xyce
value="
.op
"
"}
"#;
    let sch = parse_schematic(sch_text)?;
    assert!(sch.comment.contains(r#""AS IS""#));
    assert_eq!(sch.instances.len(), 1);
    assert_eq!(sch.instances[0].instance_name(), Some("Simulator"));
    assert_eq!(sch.instances[0].props.get("value"), Some("\n.op\n"));
    Ok(())
}

#[test]
fn skips_notes_typed_into_a_file_but_not_other_files() -> Result<(), FormatError> {
    let text = "v {xschem version=3.4.7 file_version=1.2}\n* a note {of two\nlines}\n}\n\
                    The supply is here.\nN 0 0 10 0 {lab=A}\n";
    let sch = parse_schematic(text)?;
    assert_eq!(sch.wires.len(), 1);
    // Labels on wires in such a file are notes, also after saving it.
    assert!(sch.wire_labels_cached);
    let again = parse_schematic(&ferroschem_format::xschem::write_schematic(&sch))?;
    assert_eq!(again, sch);
    // The header FerroSchem writes, which an early 3.4.8 of xschem also wrote: labels stay
    // labels, as the developer decided for the 17 downloaded files of this kind.
    let ours =
        parse_schematic("v {xschem version=3.4.8RC file_version=1.2}\nN 0 0 10 0 {lab=A}\n")?;
    assert!(!ours.wire_labels_cached);
    // Files of the first version leave `.sym` off, and the version we save does not.
    let old = parse_schematic("V {}\nC {devices/ipin} 0 0 0 0 {name=p1 lab=A}\n")?;
    assert_eq!(old.instances[0].symbol, "devices/ipin.sym");
    assert!(parse_schematic("* not a schematic\n").is_err());
    assert!(parse_schematic("v {xschem version=3.4.7}\nN 0 0 x 0 {}\n").is_err());
    Ok(())
}

#[test]
fn preserves_raw_verbatim_vhdl_directive_blocks_on_round_trip() -> Result<(), FormatError> {
    let sch_text = "v {xschem version=3.4.8}\n\
G {}\nK {}\nV {}\nS {}\nE {}\n\
C {use.sym} 360 -130 0 0 {library ieee;\n  use ieee.std_logic_1164.all;}\n\
C {arch_declarations.sym} 750 -630 0 0 {constant RAM_DEPTH :integer := 2**dim;\nsignal data : std_logic_vector(width-1 downto 0);}\n";
    let sch = parse_schematic(sch_text)?;
    assert_eq!(sch.instances.len(), 2);
    assert!(sch.instances[0].props.is_empty());
    assert_eq!(
        sch.instances[0].raw_text.as_deref(),
        Some("library ieee;\n  use ieee.std_logic_1164.all;")
    );
    assert_eq!(
        sch.instances[1].raw_text.as_deref(),
        Some(
            "constant RAM_DEPTH :integer := 2**dim;\nsignal data : std_logic_vector(width-1 downto 0);"
        )
    );
    let rewritten = ferroschem_format::xschem::write_schematic(&sch);
    let reparsed = parse_schematic(&rewritten)?;
    assert_eq!(sch, reparsed);
    Ok(())
}

#[test]
fn parses_legacy_pinless_g_type_subcircuit_symbol_without_k_record() -> Result<(), FormatError> {
    let sym_text = "\
v {xschem version=2.9.8 file_version=1.2}
G {type=subcircuit
format=\"@name @pinlist @symname\"
template=\"name=x1\"
}
L 4 -130 -10 130 -10 {}
";
    let sym = parse_symbol(sym_text)?;
    assert_eq!(sym.props.get("type"), Some("subcircuit"));
    assert_eq!(sym.props.get("format"), Some("@name @pinlist @symname"));
    assert!(sym.pins.is_empty());
    assert!(sym.netlist_blocks.get("vhdl").is_none());
    Ok(())
}
