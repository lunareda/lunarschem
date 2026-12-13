// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_netlist::spice_flatten` through the public API.

use ferroschem_netlist::NetlistError;
use ferroschem_netlist::spice_flatten::flatten_spice_netlist;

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
