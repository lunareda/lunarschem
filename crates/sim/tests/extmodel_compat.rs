// SPDX-License-Identifier: GPL-3.0-or-later
//! Fixes from the compatibility round on real model files: example circuits left
//! in a file, nested and local definitions, other dialects' operators, XSPICE
//! ports, pin ladders, bias for thin-oxide transistors and plain failure causes.
use lunarschem_sim::extmodel::testbench::{build_testbench, judge};
use lunarschem_sim::extmodel::{PartKind, PinRole, apply_conversions, inspect_model_text};

type R = Result<(), Box<dyn std::error::Error>>;

fn active_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('*'))
        .map(str::to_ascii_lowercase)
        .collect()
}

#[test]
fn example_circuit_is_dropped_and_single_logic_operators_are_doubled() -> R {
    let text = "\
.subckt sense a b y
B1 y 0 V={ (V(a) > 1 | V(b) > 1) ? 1 : 0 }
E1 z 0 VALUE={ IF(V(a) > 0.5 & V(b) > 0.5, 1, 0) }
R1 z 0 1k
.ends sense
* test circuit left in the file
X1 1 2 3 sense
V1 1 0 DC 2
.end
";
    let c = apply_conversions(text, &[], false)?;
    let lines = active_lines(&c.text);
    assert!(!lines.iter().any(|l| l.starts_with("x1 ")), "{}", c.text);
    assert!(!lines.iter().any(|l| l.starts_with("v1 ")), "{}", c.text);
    assert!(
        lines.iter().any(|l| l.starts_with("r1 ")),
        "local device kept"
    );
    assert!(c.text.contains("> 1 || V(b)"), "{}", c.text);
    assert!(c.text.contains("> 0.5 && V(b)"), "{}", c.text);
    let codes: Vec<&str> = c.applied.iter().map(|a| a.code.as_str()).collect();
    assert!(codes.contains(&"example_circuit"));
    assert!(codes.contains(&"logical_operator"));
    Ok(())
}

#[test]
fn nested_subcircuits_and_local_models_are_not_entries_or_missing() -> R {
    let text = "\
.subckt outer a b
.subckt inner x y
R1 x y 1k
.ends inner
Xi a m inner
D1 m b DLOCAL
.model DLOCAL D(IS=1e-14)
.ends outer
";
    let s = inspect_model_text("nested.lib", text)?;
    let names: Vec<&str> = s.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["outer"]);
    assert!(
        s.entries[0].missing.is_empty(),
        "{:?}",
        s.entries[0].missing
    );
    assert_eq!(s.entries[0].end_line, Some(8));
    Ok(())
}

#[test]
fn missing_models_reach_the_cells_that_call_them() -> R {
    let text = "\
.subckt cell a b
M1 a b 0 0 nfet W=1u L=1u
.ends cell
.subckt top a b
X1 a b cell
.ends top
.subckt hbt c b e
Q1 c b e 0 dt hmod 2
.model hmod npn(bf=100)
.ends hbt
";
    let s = inspect_model_text("cells.lib", text)?;
    let missing = |n: &str| {
        s.entries
            .iter()
            .find(|e| e.name == n)
            .map(|e| e.missing.clone())
            .unwrap_or_default()
    };
    assert_eq!(missing("cell"), ["nfet"]);
    assert_eq!(missing("top"), ["nfet"]);
    // Substrate and thermal nodes before the model name are not model names.
    assert!(missing("hbt").is_empty(), "{:?}", missing("hbt"));
    Ok(())
}

#[test]
fn xspice_ports_and_gate_sources_are_not_unknown_functions() -> R {
    let text = "\
.subckt logic a b y
E1 y 0 nand(2) a 0 b 0 (0.5, 0) (2.8, 3.3)
A1 %vd(a b) %v(q) amp
.model amp gain(gain=2)
.ends logic
";
    let s = inspect_model_text("logic.lib", text)?;
    assert!(
        !s.issues.iter().any(|i| i.code == "unknown_function"),
        "{:?}",
        s.issues
    );
    apply_conversions(text, &[], false)?;
    Ok(())
}

#[test]
fn pin_ladders_signs_and_multi_unit_names_give_the_right_roles() -> R {
    let ladder = "\
* Node assignments
*      noninverting input
*      |  inverting input
*      |  |  output
*      |  |  |  +Vcc
*      |  |  |  |  -Vcc
*      |  |  |  |  |
.subckt cfa 3 2 6 7 4
R1 3 2 1meg
.ends
";
    let s = inspect_model_text("cfa.lib", ladder)?;
    let roles: Vec<PinRole> = s.entries[0].pins.iter().map(|p| p.role).collect();
    assert_eq!(
        roles,
        [
            PinRole::InPlus,
            PinRole::InMinus,
            PinRole::Output,
            PinRole::SupplyPos,
            PinRole::SupplyNeg
        ]
    );
    let dual = ".subckt dual 1out 1in- 1in+ vcc- 2in+ 2in- 2out vcc+\nR1 1out 1in- 1k\n.ends\n";
    let s = inspect_model_text("dual.lib", dual)?;
    let e = &s.entries[0];
    let roles: Vec<PinRole> = e.pins.iter().map(|p| p.role).collect();
    assert_eq!(
        roles,
        [
            PinRole::Output,
            PinRole::InMinus,
            PinRole::InPlus,
            PinRole::SupplyNeg,
            PinRole::Unknown,
            PinRole::Unknown,
            PinRole::Unknown,
            PinRole::SupplyPos
        ]
    );
    assert_eq!(e.part_kind, PartKind::OpAmp);
    Ok(())
}

#[test]
fn logic_cells_are_not_taken_for_regulators() -> R {
    let text = ".subckt inverter in out vdd vss\nR1 in out 1k\n.ends\n.subckt lin7805 in out gnd\nR1 in out 1k\n.ends\n";
    let s = inspect_model_text("cells.lib", text)?;
    assert_eq!(s.entries[0].part_kind, PartKind::Other);
    assert_eq!(s.entries[1].part_kind, PartKind::Regulator);
    Ok(())
}

#[test]
fn thin_oxide_transistors_are_tested_at_their_own_voltage() -> R {
    let text = ".model n45 nmos(level=54 version=4.5 toxe=1.25e-9 vth0=0.47)\n";
    let s = inspect_model_text("n45.pm", text)?;
    let bench = build_testbench(&s.entries[0], text, None)?;
    assert!(bench.deck.contains("W=1u L=0.1u"), "{}", bench.deck);
    assert!(bench.deck.contains(".dc VGS 0 1 "), "{}", bench.deck);
    let thick = ".model pwr nmos(level=3 vto=2 kp=20)\n";
    let s = inspect_model_text("pwr.mod", thick)?;
    let bench = build_testbench(&s.entries[0], thick, None)?;
    assert!(bench.deck.contains(".dc VGS 0 10 "), "{}", bench.deck);
    Ok(())
}

#[test]
fn simulator_messages_become_plain_causes() -> R {
    let text = ".model d1 D(IS=1e-14)\n";
    let s = inspect_model_text("d.mod", text)?;
    let bench = build_testbench(&s.entries[0], text, None)?;
    let v = judge(
        &bench,
        None,
        "Undefined parameter [vt]\nwarning, can't find model 'nch' from line\nERROR: fatal error in ngspice, exit(1)",
    );
    assert!(!v.passed);
    assert!(
        v.causes.iter().any(|c| c.contains("`vt`")),
        "{:?}",
        v.causes
    );
    assert!(
        v.causes.iter().any(|c| c.contains("`nch`")),
        "{:?}",
        v.causes
    );
    Ok(())
}

#[test]
fn p_channel_vertical_mosfet_and_reference_pin_are_recognised() -> R {
    let text = "\
.model PV VDMOS(pchan VTO=-2 KP=1)
.model NV VDMOS(VTO=2 KP=1)
* Adjustable shunt voltage reference
.subckt SHUNT K A REF
R1 K A 1k
.ends
";
    let s = inspect_model_text("parts.lib", text)?;
    let kind = |name: &str| {
        s.entries
            .iter()
            .find(|e| e.name == name)
            .map(|e| e.part_kind)
    };
    assert_eq!(kind("PV"), Some(PartKind::Pmos));
    assert_eq!(kind("NV"), Some(PartKind::Nmos));
    assert_eq!(kind("SHUNT"), Some(PartKind::Reference));
    let shunt = s
        .entries
        .iter()
        .find(|e| e.name == "SHUNT")
        .ok_or("shunt")?;
    let roles: Vec<PinRole> = shunt.pins.iter().map(|p| p.role).collect();
    assert_eq!(roles, [PinRole::Cathode, PinRole::Anode, PinRole::Adjust]);
    Ok(())
}
