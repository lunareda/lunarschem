// SPDX-License-Identifier: GPL-3.0-or-later
//! Cross-crate `format + netlist` integration tests against `reference/xschem` fixtures.

use lunarschem_core::{MemoryLibrary, PinDirection};
use lunarschem_netlist::{
    GlobalKind, SpiceOptions, VerilogOptions, VhdlOptions, extract_connectivity, generate_spice,
    generate_verilog, generate_vhdl, map_pin_bus_to_instances,
};

#[test]
fn extracts_connectivity_on_parsed_rc_lowpass_and_xschem_cmos_inv()
-> Result<(), Box<dyn std::error::Error>> {
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol(
        "devices/ipin.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=ipin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/opin.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=opin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/gnd.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=l1 lab=0\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/res.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/capa.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=capacitor template=\"name=C1 value=1p\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=p dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=m dir=inout}\n",
        )?,
    );

    let rc_sch = lunarschem_format::parse_schematic(
        "v {xschem version=3.4.8}\n\
         N 0 0 40 0 {lab=VIN}\n\
         N 100 0 180 0 {lab=VOUT}\n\
         N 140 0 140 40 {lab=#net1}\n\
         N 140 100 140 140 {lab=0}\n\
         C {devices/ipin.sym} 0 0 0 0 {name=p1 lab=VIN}\n\
         C {devices/res.sym} 70 0 1 0 {name=R1 value=10k}\n\
         C {devices/capa.sym} 140 70 0 0 {name=C1 value=1n}\n\
         C {devices/opin.sym} 180 0 0 0 {name=p2 lab=VOUT}\n\
         C {devices/gnd.sym} 140 140 0 0 {name=g1}\n",
    )?;

    let rc_graph = extract_connectivity(&rc_sch, &lib)?;
    assert!(rc_graph.diagnostics.is_empty());
    assert_eq!(rc_graph.net_names(), vec!["0", "VIN", "VOUT"]);
    assert_eq!(rc_graph.net_for_wire(2), Some("VOUT"));
    assert_eq!(rc_graph.net_for_pin(1, 1), Some("VIN")); // R1.M at (40,0)
    assert_eq!(rc_graph.net_for_pin(1, 0), Some("VOUT")); // R1.P at (100,0)
    assert_eq!(rc_graph.net_for_pin(2, 0), Some("VOUT")); // C1.p at (140,40)
    assert_eq!(rc_graph.net_for_pin(2, 1), Some("0")); // C1.m at (140,100)
    assert_eq!(
        rc_graph.net("0").and_then(|n| n.global_kind),
        Some(GlobalKind::Ground)
    );
    assert_eq!(rc_graph.ports.len(), 2);
    assert_eq!(rc_graph.ports[0].direction, PinDirection::In);
    assert_eq!(rc_graph.ports[1].direction, PinDirection::Out);

    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cmos_path = repo_root.join("reference/xschem/xschem_library/examples/cmos_inv.sch");
    if cmos_path.exists() {
        let devices_dir = repo_root.join("reference/xschem/xschem_library/devices");
        let mut xschem_lib = MemoryLibrary::new();
        for sym_file in [
            "opin.sym",
            "ipin.sym",
            "vdd.sym",
            "lab_pin.sym",
            "pmos4.sym",
            "nmos4.sym",
            "title.sym",
            "res.sym",
            "ammeter.sym",
        ] {
            let text = std::fs::read_to_string(devices_dir.join(sym_file))?;
            let sym = lunarschem_format::parse_symbol(&text)?;
            xschem_lib.insert_symbol(format!("devices/{sym_file}"), sym);
        }

        let cmos_text = std::fs::read_to_string(&cmos_path)?;
        let cmos_sch = lunarschem_format::parse_schematic(&cmos_text)?;
        let graph = extract_connectivity(&cmos_sch, &xschem_lib)?;

        assert!(
            graph.diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            graph.diagnostics
        );
        assert_eq!(
            graph.net_names(),
            vec!["0", "A", "D", "VDD", "Z", "net1", "net2"]
        );
        assert_eq!(graph.ports.len(), 2);
        assert!(
            graph
                .ports
                .iter()
                .any(|p| p.name == "A" && p.direction == PinDirection::In)
        );
        assert!(
            graph
                .ports
                .iter()
                .any(|p| p.name == "Z" && p.direction == PinDirection::Out)
        );
        assert_eq!(
            graph.net("VDD").and_then(|n| n.global_kind),
            Some(GlobalKind::Global)
        );
    }

    Ok(())
}

#[test]
fn extracts_bus_taps_and_vectorized_instances_from_parsed_schematics()
-> Result<(), Box<dyn std::error::Error>> {
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol(
        "devices/bus_tap.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.6}\nK {type=bus_tap template=\"name=l1 lab=[0]\"}\n\
             B 5 9.375 -10.625 10.625 -9.375 {name=tap dir=inout}\n\
             B 5 -0.625 -0.625 0.625 0.625 {name=bus dir=inout}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/res.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k\"}\n\
             B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\n\
             B 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/gnd.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=l1 lab=0\"}\n\
             B 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
        )?,
    );

    let sch = lunarschem_format::parse_schematic(
        "v {xschem version=3.4.8}\n\
         N 0 0 120 0 {bus=true lab=DATA[7:0]}\n\
         N 60 10 60 50 {}\n\
         C {devices/bus_tap.sym} 50 0 1 0 {name=t1 lab=[3:0]}\n\
         C {devices/res.sym} 60 80 0 0 {name=R1[3:0] value=1k}\n\
         C {devices/gnd.sym} 60 110 0 0 {name=g1}\n",
    )?;

    let graph = extract_connectivity(&sch, &lib)?;
    assert!(graph.diagnostics.is_empty());
    assert_eq!(graph.net_for_wire(0), Some("DATA[7:0]"));
    assert_eq!(graph.net_for_wire(1), Some("DATA[3:0]"));
    assert_eq!(graph.net("DATA[7:0]").map(|n| n.bus_width), Some(8));
    assert_eq!(graph.net("DATA[3:0]").map(|n| n.bus_width), Some(4));
    assert_eq!(graph.net_for_pin(1, 0), Some("DATA[3:0]"));
    assert_eq!(graph.net_for_pin(1, 1), Some("0"));

    let mapped_p = map_pin_bus_to_instances("R1[3:0]", "P", "DATA[3:0]")?;
    assert_eq!(mapped_p[0].instance_name, "R1[3]");
    assert_eq!(mapped_p[0].signals, vec!["DATA[3]"]);
    assert_eq!(mapped_p[3].instance_name, "R1[0]");
    assert_eq!(mapped_p[3].signals, vec!["DATA[0]"]);

    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bus_path = repo_root.join("reference/xschem/xschem_library/examples/test_bus_tap.sch");
    if bus_path.exists() {
        let devices_dir = repo_root.join("reference/xschem/xschem_library/devices");
        let mut xschem_lib = MemoryLibrary::new();
        for sym_file in ["lab_pin.sym", "bus_tap.sym", "res.sym", "title.sym"] {
            let text = std::fs::read_to_string(devices_dir.join(sym_file))?;
            xschem_lib.insert_symbol(
                format!("devices/{sym_file}"),
                lunarschem_format::parse_symbol(&text)?,
            );
        }

        let bus_sch = lunarschem_format::parse_schematic(&std::fs::read_to_string(&bus_path)?)?;
        let bus_graph = extract_connectivity(&bus_sch, &xschem_lib)?;
        assert!(
            !bus_graph.has_shorts(),
            "unexpected shorts: {:?}",
            bus_graph.diagnostics
        );
        assert_eq!(bus_graph.net("DATA[15:0]").map(|n| n.bus_width), Some(16));
        assert_eq!(bus_graph.net("DATA[7:4]").map(|n| n.bus_width), Some(4));
        assert_eq!(bus_graph.net("DATA[11:8]").map(|n| n.bus_width), Some(4));
        assert_eq!(bus_graph.net("DATA[3:0]").map(|n| n.bus_width), Some(4));
        assert_eq!(bus_graph.net("DATA[15:12]").map(|n| n.bus_width), Some(4));
        assert_eq!(bus_graph.net("DIN[15..0]").map(|n| n.bus_width), Some(16));
        assert_eq!(bus_graph.net("DIN0").map(|n| n.bus_width), Some(1));
        assert_eq!(bus_graph.net("DIN[4..1]").map(|n| n.bus_width), Some(4));
        assert_eq!(bus_graph.net("ADD[3:0]").map(|n| n.bus_width), Some(4));
        assert_eq!(bus_graph.net("DOUT[15:0]").map(|n| n.bus_width), Some(16));
        assert_eq!(bus_graph.net("DOUT[7:1]").map(|n| n.bus_width), Some(7));
        assert_eq!(bus_graph.net("DOUT[15:8]").map(|n| n.bus_width), Some(8));
    }

    Ok(())
}

#[test]
fn generates_spice_netlists_for_parsed_hierarchy_and_xschem_cmos_inv()
-> Result<(), Box<dyn std::error::Error>> {
    let mut lib = MemoryLibrary::new();
    lib.insert_symbol(
        "devices/vsource.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=vsource format=\"@name @pinlist @value@savecurrent\" template=\"name=V1 value=3 savecurrent=false\"}\n\
             B 5 -2.5 -32.5 2.5 -27.5 {name=p dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=m dir=inout}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/res.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\n\
             B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/gnd.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=l1 lab=0\"}\n\
             B 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/vdd.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=label global=true template=\"name=l1 lab=VDD\"}\n\
             B 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/ipin.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=ipin format=\"*.ipin @lab\" template=\"name=p1 lab=xxx\"}\n\
             B 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/opin.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=opin format=\"*.opin @lab\" template=\"name=p1 lab=xxx\"}\n\
             B 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n",
        )?,
    );
    lib.insert_symbol(
        "devices/code.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=netlist_commands format=\"\n@value\n\" template=\"name=s1 only_toplevel=false value=\"}\n",
        )?,
    );
    lib.insert_symbol(
        "inv.sym",
        lunarschem_format::parse_symbol(
            "v {xschem version=3.4.8}\nK {type=subcircuit format=\"@name @pinlist @symname RVAL=@RVAL\" template=\"name=X1 RVAL=1k\"}\n\
             B 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in}\nB 5 17.5 -2.5 22.5 2.5 {name=Z dir=out}\n",
        )?,
    );
    lib.insert_schematic(
        "inv.sch",
        lunarschem_format::parse_schematic(
            "v {xschem version=3.4.8}\n\
             N 0 0 0 10 {lab=A}\nN 0 70 0 80 {lab=Z}\nN 50 0 80 0 {}\n\
             C {devices/ipin.sym} 0 0 0 0 {name=p1 lab=A}\n\
             C {devices/opin.sym} 0 80 0 0 {name=p2 lab=Z}\n\
             C {devices/res.sym} 0 40 0 0 {name=R1 value=RVAL}\n\
             C {devices/vdd.sym} 50 0 0 0 {name=v1}\n",
        )?,
    );

    let top = lunarschem_format::parse_schematic(
        "v {xschem version=3.4.8}\n\
         N 0 0 40 0 {lab=IN}\nN 80 0 120 0 {lab=OUT}\nN 0 60 20 60 {}\n\
         C {devices/vsource.sym} 0 30 0 0 {name=V1 value=\"DC 1.2\"}\n\
         C {devices/gnd.sym} 0 60 0 0 {name=g1}\n\
         C {inv.sym} 60 0 0 0 {name=X1 RVAL=3.3k}\n\
         C {devices/code.sym} 0 200 0 0 {name=s1 place=end value=\".tran 1n 5n\"}\n",
    )?;

    let sp = generate_spice(
        &top,
        &lib,
        &SpiceOptions {
            top_name: "top.sch".into(),
            ..SpiceOptions::default()
        },
    )?;
    assert!(sp.text.contains("V1 IN 0 DC 1.2"));
    assert!(sp.text.contains("X1 IN OUT inv RVAL=3.3k"));
    assert!(sp.text.contains(".subckt inv A Z RVAL=1k"));
    assert!(sp.text.contains("R1 A Z RVAL m=1"));
    assert!(sp.text.contains(".GLOBAL VDD"));
    assert!(sp.text.contains(".tran 1n 5n"));
    assert!(sp.text.ends_with(".end\n"));

    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cmos_path = repo_root.join("reference/xschem/xschem_library/examples/cmos_inv.sch");
    if cmos_path.exists() {
        let devices_dir = repo_root.join("reference/xschem/xschem_library/devices");
        let mut xschem_lib = MemoryLibrary::new();
        for sym_file in [
            "opin.sym",
            "ipin.sym",
            "vdd.sym",
            "lab_pin.sym",
            "pmos4.sym",
            "nmos4.sym",
            "title.sym",
            "res.sym",
            "ammeter.sym",
        ] {
            let text = std::fs::read_to_string(devices_dir.join(sym_file))?;
            xschem_lib.insert_symbol(
                format!("devices/{sym_file}"),
                lunarschem_format::parse_symbol(&text)?,
            );
        }

        let cmos_sch = lunarschem_format::parse_schematic(&std::fs::read_to_string(&cmos_path)?)?;
        let flat = generate_spice(
            &cmos_sch,
            &xschem_lib,
            &SpiceOptions {
                top_name: "cmos_inv.sch".into(),
                ..SpiceOptions::default()
            },
        )?;
        assert!(flat.diagnostics.is_empty(), "{:?}", flat.diagnostics);
        assert!(flat.text.contains("*.opin Z"));
        assert!(flat.text.contains("*.ipin A"));
        assert!(flat.text.contains("M2 net1 A VDD VDD p w=WP l=LLP m=1"));
        assert!(flat.text.contains("M1 D A 0 0 n w=WN l=LLN m=1"));
        assert!(flat.text.contains("R1 net2 D 10 m=1"));
        assert!(flat.text.contains("V1 net1 D 0"));
        assert!(flat.text.contains("Vmeas net2 Z 0"));
        assert!(flat.text.contains(".save i(vmeas)"));
        assert!(flat.text.contains(".GLOBAL VDD"));
        assert!(!flat.text.contains("title"));
        assert!(flat.text.ends_with(".end\n"));

        let sub = generate_spice(
            &cmos_sch,
            &xschem_lib,
            &SpiceOptions {
                top_name: "cmos_inv.sch".into(),
                top_is_subckt: true,
                ..SpiceOptions::default()
            },
        )?;
        assert!(sub.text.contains(".subckt cmos_inv Z A"));
        assert!(sub.text.contains("*.PININFO Z:O A:I"));
        assert!(sub.text.contains(".ends\n"));
        assert!(!sub.text.ends_with(".end\n"));
    }

    let binto7seg_path = repo_root.join("reference/xschem/xschem_library/binto7seg/top.sch");
    if binto7seg_path.exists() {
        let binto_dir = repo_root.join("reference/xschem/xschem_library/binto7seg");
        let devices_dir = repo_root.join("reference/xschem/xschem_library/devices");
        let mut xlib = MemoryLibrary::new();
        for dir in [&devices_dir, &binto_dir] {
            for entry in std::fs::read_dir(dir)? {
                let path = entry?.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.ends_with(".sym") {
                    let sym = lunarschem_format::parse_symbol(&std::fs::read_to_string(&path)?)?;
                    xlib.insert_symbol(name, sym);
                } else if name.ends_with(".sch") {
                    let sch = lunarschem_format::parse_schematic(&std::fs::read_to_string(&path)?)?;
                    xlib.insert_schematic(name, sch);
                }
            }
        }
        let top_sch =
            lunarschem_format::parse_schematic(&std::fs::read_to_string(&binto7seg_path)?)?;
        let verilog = generate_verilog(
            &top_sch,
            &xlib,
            &VerilogOptions {
                top_name: "top".into(),
                verilog_2001: true,
                ..VerilogOptions::default()
            },
        )?;
        assert_eq!(
            verilog.modules,
            vec!["top", "sevenseg", "sevenseg012", "bcd"]
        );
        assert!(verilog.text.contains("`timescale 1ns / 1ps"));
        assert!(verilog.text.contains("output reg [6:0] oseg2,"));
        assert!(
            verilog
                .text
                .contains("sevenseg\nx1 (\n .oseg( oseg1t ),\n .ibcd( bcd1 )\n);")
        );
    }

    let ram_tb_path = repo_root.join("reference/xschem/xschem_library/logic/ram_tb.sch");
    if ram_tb_path.exists() {
        let logic_dir = repo_root.join("reference/xschem/xschem_library/logic");
        let devices_dir = repo_root.join("reference/xschem/xschem_library/devices");
        let mut xlib = MemoryLibrary::new();
        for dir in [&devices_dir, &logic_dir] {
            for entry in std::fs::read_dir(dir)? {
                let path = entry?.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.ends_with(".sym") {
                    let sym = lunarschem_format::parse_symbol(&std::fs::read_to_string(&path)?)?;
                    xlib.insert_symbol(name, sym);
                } else if name.ends_with(".sch") {
                    let sch = lunarschem_format::parse_schematic(&std::fs::read_to_string(&path)?)?;
                    xlib.insert_schematic(name, sch);
                }
            }
        }
        let ram_tb = lunarschem_format::parse_schematic(&std::fs::read_to_string(&ram_tb_path)?)?;
        let vhdl = generate_vhdl(
            &ram_tb,
            &xlib,
            &VhdlOptions {
                top_name: "ram_tb".into(),
                ..VhdlOptions::default()
            },
        )?;
        assert_eq!(vhdl.entities, vec!["ram_tb", "ram"]);
        assert!(vhdl.text.contains("entity ram_tb is"));
        assert!(vhdl.text.contains("entity ram is"));
        assert!(
            vhdl.text
                .to_ascii_lowercase()
                .contains("use ieee.std_logic_1164.all;")
        );
        assert!(vhdl.text.contains("architecture arch_ram of ram is"));
    }

    Ok(())
}

#[test]
fn materializes_tcl_generator_symbols_for_netlist_and_render()
-> Result<(), Box<dyn std::error::Error>> {
    let repo_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .ok_or("missing repo root")?
        .to_path_buf();
    let gen_sch_path =
        repo_root.join("reference/xschem/xschem_library/generators/test_generators.sch");
    if !gen_sch_path.exists() {
        return Ok(());
    }
    let tier_tcl = std::fs::read_to_string(
        repo_root.join("reference/xschem/xschem_library/generators/tier.tcl"),
    )?;
    let res_tcl = std::fs::read_to_string(
        repo_root.join("reference/xschem/xschem_library/generators/res.tcl"),
    )?;
    let lab_show = std::fs::read_to_string(
        repo_root.join("reference/xschem/xschem_library/devices/lab_show.sym"),
    )?;
    let sch_text = std::fs::read_to_string(&gen_sch_path)?;

    let mut session = lunarschem_engine::Session::new();
    session.execute(
        "lib.register_symbol",
        &serde_json::json!({ "name": "lab_show.sym", "text": lab_show }),
    )?;
    session.execute(
        "lib.register_generator",
        &serde_json::json!({ "name": "tier.tcl", "text": tier_tcl }),
    )?;
    session.execute(
        "lib.register_generator",
        &serde_json::json!({ "name": "res.tcl", "text": res_tcl }),
    )?;
    session.execute(
        "doc.load",
        &serde_json::json!({ "name": "test_generators.sch", "text": sch_text }),
    )?;

    let net = session.execute("netlist.spice", &serde_json::json!({}))?;
    let spice = net
        .get("spice")
        .and_then(|v| v.as_str())
        .ok_or("missing spice")?;
    assert!(spice.contains("R1 VDD VSS 1k m=1"), "got:\n{spice}");
    assert!(spice.contains("R2 VDD net1 100 m=1"), "got:\n{spice}");
    assert!(
        spice.contains("* shorted: R3 VDD <--> VDD 0.1"),
        "got:\n{spice}"
    );
    assert_eq!(
        net.get("diagnostics")
            .and_then(|v| v.as_array())
            .map(Vec::len),
        Some(0)
    );

    let svg = session.execute("view.render", &serde_json::json!({ "format": "svg" }))?;
    assert!(
        svg.get("svg")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.contains("<svg"))
    );
    Ok(())
}

#[test]
fn library_provider_loads_subcircuits_and_builtin_launcher_resolves()
-> Result<(), Box<dyn std::error::Error>> {
    use lunarschem_engine::{CatalogEntry, LibraryInfo, LibraryKind, LibraryProvider};
    use std::sync::Arc;

    #[derive(Debug)]
    struct MockSubcktProvider {
        libs: Vec<LibraryInfo>,
        entries: Vec<CatalogEntry>,
        sym_text: String,
        sch_text: String,
    }

    impl LibraryProvider for MockSubcktProvider {
        fn libraries(&self) -> &[LibraryInfo] {
            &self.libs
        }
        fn entries(&self) -> &[CatalogEntry] {
            &self.entries
        }
        fn load_symbol(
            &self,
            symbol_ref: &str,
        ) -> Result<Option<(String, lunarschem_core::Symbol)>, String> {
            if symbol_ref.ends_with("sub_block.sym") || symbol_ref == "sub_block" {
                Ok(Some((
                    "sub_block.sym".to_owned(),
                    lunarschem_format::parse_symbol(&self.sym_text).map_err(|e| e.to_string())?,
                )))
            } else {
                Ok(None)
            }
        }
        fn load_schematic(
            &self,
            schematic_ref: &str,
        ) -> Result<Option<(String, lunarschem_core::Schematic)>, String> {
            if schematic_ref.ends_with("sub_block.sch") || schematic_ref == "sub_block" {
                Ok(Some((
                    "sub_block.sch".to_owned(),
                    lunarschem_format::parse_schematic(&self.sch_text)
                        .map_err(|e| e.to_string())?,
                )))
            } else {
                Ok(None)
            }
        }
    }

    let sub_sym = r#"v {xschem version=3.4.8 file_version=1.2}
K {type=subcircuit
format="@name @pinlist @symname"
template="name=X1"}
B 5 -42.5 -2.5 -37.5 2.5 {name=A dir=in}
B 5 37.5 -2.5 42.5 2.5 {name=Y dir=out}
L 4 -40 0 -20 0 {}
L 4 20 0 40 0 {}
"#;
    let sub_sch = r#"v {xschem version=3.4.8 file_version=1.2}
C {devices/ipin.sym} -40 0 0 0 {name=pA lab=A}
C {devices/opin.sym} 40 0 0 0 {name=pY lab=Y}
C {devices/res.sym} 0 0 1 0 {name=R1 value=1k m=1}
N -40 0 -30 0 {lab=A}
N 30 0 40 0 {lab=Y}
"#;
    let top_sch = r#"v {xschem version=3.4.8 file_version=1.2}
C {devices/launcher.sym} -100 -80 0 0 {name=h1 descr="Docs"}
C {sub_block.sym} 0 0 0 0 {name=X1}
C {devices/vsource.sym} -80 40 0 0 {name=V1 value="dc 1"}
N -80 10 -40 0 {lab=VIN}
N -80 70 -80 90 {lab=0}
C {devices/gnd.sym} -80 90 0 0 {name=g1 lab=0}
N 40 0 80 0 {lab=VOUT}
"#;

    let mut session = lunarschem_engine::Session::new();
    let provider = Arc::new(MockSubcktProvider {
        libs: vec![LibraryInfo {
            name: "mock".to_owned(),
            kind: LibraryKind::User,
            root_path: None,
            symbol_count: 1,
            model_dirs: Vec::new(),
        }],
        entries: Vec::new(),
        sym_text: sub_sym.to_owned(),
        sch_text: sub_sch.to_owned(),
    });
    session.set_library_provider(Some(provider));
    session.execute(
        "doc.load",
        &serde_json::json!({ "name": "top.sch", "text": top_sch }),
    )?;

    // The first thing that an agent asks for: the library's part has its pins already.
    let parts = session.execute("doc.instances", &serde_json::json!({}))?;
    let block = parts
        .as_array()
        .and_then(|all| all.iter().find(|p| p["name"] == "X1"));
    let pins = block.and_then(|p| p["pins"].as_array()).map(Vec::len);
    assert_eq!(pins, Some(2));

    let net = session.execute("netlist.spice", &serde_json::json!({}))?;
    let spice = net["spice"].as_str().ok_or("missing spice")?;
    assert!(spice.contains(".subckt sub_block A Y"), "got:\n{spice}");
    assert!(spice.contains("X1 VIN VOUT sub_block"), "got:\n{spice}");
    assert_eq!(
        net["diagnostics"].as_array().map(Vec::len),
        Some(0),
        "unexpected diagnostics: {:?}",
        net["diagnostics"]
    );

    let descended = session.execute("hier.descend", &serde_json::json!({ "instance": "X1" }))?;
    assert_eq!(descended["depth"], serde_json::json!(1));
    assert_eq!(descended["document"], serde_json::json!("sub_block.sch"));
    session.execute("hier.ascend", &serde_json::json!({}))?;
    Ok(())
}
