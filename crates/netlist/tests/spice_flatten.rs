// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_netlist::spice_flatten` through the public API.

use lunarschem_netlist::NetlistError;
use lunarschem_netlist::spice_flatten::flatten_spice_netlist;

#[test]
fn flattens_nested_hierarchy_ports_params_globals_and_preserves_external_subckts()
-> Result<(), NetlistError> {
    let hier = "\
** sch_path: top.sch
**.subckt top OUT IN
*.opin OUT
*.ipin IN
X1 IN MID stage RVAL=4.7k
X2 MID OUT stage
V1 IN 0 DC 1.8
.save v(IN)
**.ends

* expanding   symbol:  stage.sym # of pins=2
** sch_path: stage.sch
.subckt stage A Y RVAL=2k
*.ipin A
*.opin Y
R1 A N1 RVAL m=1
C1 N1 GND 1p
Xcore N1 Y VDD GND ext_pdk_buf W=1
.save v(N1)
Vmeas N1 N2 0
.save i(vmeas)
.ends
.GLOBAL GND
.GLOBAL VDD
.op
.end
";
    let flat = flatten_spice_netlist(hier, "top", false)?;
    assert!(flat.contains("** top flat netlist"));
    assert!(!flat.contains(".subckt stage"));
    assert!(!flat.contains("X1 IN MID stage"));
    assert!(flat.contains("R1_X1 IN X1_N1 4.7k m=1"));
    assert!(flat.contains("R1_X2 MID X2_N1 2k m=1"));
    assert!(flat.contains("C1_X1 X1_N1 GND 1p"));
    assert!(flat.contains("Xcore_X1 X1_N1 MID VDD GND ext_pdk_buf W=1"));
    assert!(flat.contains("Xcore_X2 X2_N1 OUT VDD GND ext_pdk_buf W=1"));
    assert!(flat.contains(".save v(X1_N1)"));
    assert!(flat.contains(".save i(vmeas_X1)"));
    assert!(flat.contains(".GLOBAL GND"));
    assert!(flat.contains(".GLOBAL VDD"));
    assert!(flat.contains(".op"));
    assert!(flat.ends_with(".end\n"));
    Ok(())
}

#[test]
fn flattens_behavioral_e_source_with_node_substitution_and_detects_cycles()
-> Result<(), NetlistError> {
    let hier = "\
** sch_path: top.sch
**.subckt top
X1 IN OUT amp GAIN=5
**.ends

.subckt amp A Y GAIN=2
E1 Y 0 VOL=' GAIN * V(A) '
.ends
.end
";
    let flat = flatten_spice_netlist(hier, "top", false)?;
    assert!(flat.contains("E1_X1 OUT 0 VOL=' 5 * V(IN) '"));

    let cyclic = "\
** sch_path: top.sch
**.subckt top
Xa A B cell_a
**.ends
.subckt cell_a P Q
Xb P Q cell_a
.ends
.end
";
    let err = flatten_spice_netlist(cyclic, "top", false);
    assert!(matches!(err, Err(NetlistError::SubcircuitCycle { .. })));
    Ok(())
}

#[test]
fn every_kind_of_element_gets_the_names_of_its_own_instance() -> Result<(), NetlistError> {
    let inside = [
        ("J1 a b OUT jmod", "J1_X1 X1_a X1_b OUT jmod"),
        ("T1 a 0 OUT 0 Z0=50", "T1_X1 X1_a 0 OUT 0 Z0=50"),
        ("W1 a b Vs wmod", "W1_X1 X1_a X1_b Vs_X1 wmod"),
        ("K1 L1 L2 0.9", "K1_X1 L1_X1 L2_X1 0.9"),
        ("Q1 a b OUT qmod 2", "Q1_X1 X1_a X1_b OUT qmod 2"),
        ("Q2 a b OUT sub qmod", "Q2_X1 X1_a X1_b OUT X1_sub qmod"),
        ("Q3 a b OUT sub 2N2222", "Q3_X1 X1_a X1_b OUT X1_sub 2N2222"),
        ("E1 a 0 b c 5", "E1_X1 X1_a 0 X1_b X1_c 5"),
        (
            "E2 a 0 and(2) b 0 c 0 1 2",
            "E2_X1 X1_a 0 and(2) X1_b 0 X1_c 0 1 2",
        ),
        (
            "G1 a 0 pwl(1) b 0 0 0 1 1",
            "G1_X1 X1_a 0 pwl(1) X1_b 0 0 0 1 1",
        ),
        (
            "E3 a 0 vol='v(b)*i(Vs)'",
            "E3_X1 X1_a 0 vol='v(X1_b)*i(Vs_X1)'",
        ),
        (
            "H1 a 0 poly(2) Vs Vt 0 1",
            "H1_X1 X1_a 0 poly(2) Vs_X1 Vt_X1 0 1",
        ),
        (
            "A1 [a ~D[1]] %vd(b OUT) null amod",
            "A1_X1 [X1_a ~X1_D[1]] %vd(X1_b OUT) null amod",
        ),
    ];
    let lines: Vec<&str> = inside.iter().map(|(line, _)| *line).collect();
    let text = format!(
        "**.subckt top\nX1 Y sub1\n**.ends\n.subckt sub1 OUT\n{}\n.ends\n.end\n",
        lines.join("\n")
    );
    let flat = flatten_spice_netlist(&text, "top", false)?;
    for (_, expected) in inside {
        let expected = expected.replace("OUT", "Y");
        assert!(flat.lines().any(|l| l == expected), "{expected}\n{flat}");
    }
    Ok(())
}

/// Values in expressions, parameters called like a function, and names that other things have.
#[test]
fn parameters_and_names_of_an_instance_stay_its_own() -> Result<(), NetlistError> {
    let text = "\
**.subckt top
X1 IN amp params: RVAL={2+1} v=1.8 G = 5
R1 IN X1_mid 1k
R2_X1 X1_mid 0 1k
**.ends
.subckt amp A params: RVAL=1 v=1 G=1
.param half={RVAL/2}
R1 A mid {RVAL*2}
R2 mid 0 half
B1 mid 0 v={v(mid)*v+i(R2)*G}
E1 mid 0 VALUE = {v(A)*G}
D1 mid 0 dio
.model dio D(is=G)
.ic v(mid)=0
.ends
.end
";
    let flat = flatten_spice_netlist(text, "top", false)?;
    for line in [
        "R1 IN X1_mid 1k",
        "R1_X1 IN X1_mid_2 {(2+1)*2}",
        "R2_X1_2 X1_mid_2 0 {(2+1)/2}",
        "B1_X1 X1_mid_2 0 v={v(X1_mid_2)*1.8+i(R2_X1_2)*5}",
        "E1_X1 X1_mid_2 0 VALUE = {v(IN)*5}",
        "D1_X1 X1_mid_2 0 dio_X1",
        ".model dio_X1 D(is=5)",
        ".ic v(X1_mid_2)=0",
    ] {
        assert!(flat.lines().any(|l| l == line), "{line}\n{flat}");
    }
    Ok(())
}
