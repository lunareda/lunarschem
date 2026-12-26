// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_netlist::bus` through the public API.

use lunarschem_netlist::NetlistError;
use lunarschem_netlist::bus::{
    InstanceBusPin, MAX_BUS_WIDTH, derive_bus_tap_label, expand_label, map_pin_bus_to_instances,
};

#[test]
fn expands_scalars_ranges_steps_repeats_and_nobracket_forms() -> Result<(), NetlistError> {
    assert!(expand_label("   ")?.is_empty());
    assert_eq!(expand_label("0")?.items, vec!["0"]);
    assert_eq!(expand_label("VDD")?.items, vec!["VDD"]);

    let desc = expand_label("A[3:0]")?;
    assert!(desc.is_bus());
    assert_eq!(desc.width(), 4);
    assert_eq!(desc.items, vec!["A[3]", "A[2]", "A[1]", "A[0]"]);
    assert_eq!(desc.as_comma_string(), "A[3],A[2],A[1],A[0]");

    assert_eq!(
        expand_label("A[0:3]")?.items,
        vec!["A[0]", "A[1]", "A[2]", "A[3]"]
    );
    assert_eq!(
        expand_label("A[7:0:2]")?.items,
        vec!["A[7]", "A[5]", "A[3]", "A[1]"]
    );
    assert_eq!(
        expand_label("A[0:6:2]")?.items,
        vec!["A[0]", "A[2]", "A[4]", "A[6]"]
    );
    assert_eq!(
        expand_label("A[1:0:4:2]")?.items,
        vec!["A[1]", "A[0]", "A[5]", "A[4]"]
    );
    assert_eq!(
        expand_label("A[7:4,1,0]")?.items,
        vec!["A[7]", "A[6]", "A[5]", "A[4]", "A[1]", "A[0]"]
    );

    assert_eq!(expand_label("A[3..0]")?.items, vec!["A3", "A2", "A1", "A0"]);
    assert_eq!(
        expand_label("A[1..0..4..2]_B")?.items,
        vec!["A1_B", "A0_B", "A5_B", "A4_B"]
    );
    assert_eq!(expand_label("A[1:0]_N")?.items, vec!["A[1]_N", "A[0]_N"]);
    assert_eq!(expand_label("A[N]")?.items, vec!["A[N]"]);
    Ok(())
}

#[test]
fn expands_concatenation_and_prefix_vs_postfix_multipliers() -> Result<(), NetlistError> {
    assert_eq!(
        expand_label("CK , S1, ADD[3:0],ENAB")?.items,
        vec!["CK", "S1", "ADD[3]", "ADD[2]", "ADD[1]", "ADD[0]", "ENAB"]
    );
    assert_eq!(
        expand_label("4*VDD")?.items,
        vec!["VDD", "VDD", "VDD", "VDD"]
    );
    assert_eq!(expand_label("2*(A,B)")?.items, vec!["A", "B", "A", "B"]);
    assert_eq!(expand_label("(A,B)*2")?.items, vec!["A", "A", "B", "B"]);
    assert_eq!(
        expand_label("A[1:0]*2")?.items,
        vec!["A[1]", "A[1]", "A[0]", "A[0]"]
    );
    assert_eq!(
        expand_label("2*A[1:0]*2")?.items,
        vec![
            "A[1]", "A[1]", "A[0]", "A[0]", "A[1]", "A[1]", "A[0]", "A[0]"
        ]
    );
    assert!(expand_label("0*A")?.is_empty());
    assert!(expand_label("A*0")?.is_empty());
    Ok(())
}

#[test]
fn rejects_hostile_widths_deep_parens_and_syntax_errors() {
    assert!(matches!(
        expand_label("A[0:999999999]"),
        Err(NetlistError::LimitExceeded {
            limit: MAX_BUS_WIDTH,
            ..
        })
    ));
    assert!(matches!(
        expand_label("10000*VDD"),
        Err(NetlistError::LimitExceeded {
            limit: MAX_BUS_WIDTH,
            ..
        })
    ));

    let deep = format!("{}A{}", "(".repeat(40), ")".repeat(40));
    assert!(matches!(
        expand_label(&deep),
        Err(NetlistError::BusSyntax { .. })
    ));

    for bad in [
        "A[3:0:0]",
        "A[3:]",
        "A[]",
        "(A,B",
        "A,",
        "2*",
        "A*bad",
        "A[1:0,2..3]",
    ] {
        assert!(
            matches!(expand_label(bad), Err(NetlistError::BusSyntax { .. })),
            "expected BusSyntax for `{bad}`"
        );
    }
}

#[test]
fn derives_bus_tap_labels_matching_xschem_rules() {
    assert_eq!(
        derive_bus_tap_label("DATA[15:0]", "[7:4]").as_deref(),
        Some("DATA[7:4]")
    );
    assert_eq!(
        derive_bus_tap_label("CK , S1, ADD[3:0],ENAB", "[3:0]").as_deref(),
        Some("ADD[3:0]")
    );
    assert_eq!(
        derive_bus_tap_label("DIN[15..0]", "0").as_deref(),
        Some("DIN0")
    );
    assert_eq!(
        derive_bus_tap_label("CK , S1, ADD[3:0],ENAB", "S1").as_deref(),
        Some("S1")
    );
    assert_eq!(derive_bus_tap_label("DATA[15:0]", "#net1"), None);
}

#[test]
fn maps_vectorized_instances_pins_and_detects_width_mismatch() -> Result<(), NetlistError> {
    let one_to_one = map_pin_bus_to_instances("R5[3:0]", "P", "DATA[3:0]")?;
    assert_eq!(
        one_to_one,
        vec![
            InstanceBusPin {
                instance_name: "R5[3]".into(),
                signals: vec!["DATA[3]".into()],
            },
            InstanceBusPin {
                instance_name: "R5[2]".into(),
                signals: vec!["DATA[2]".into()],
            },
            InstanceBusPin {
                instance_name: "R5[1]".into(),
                signals: vec!["DATA[1]".into()],
            },
            InstanceBusPin {
                instance_name: "R5[0]".into(),
                signals: vec!["DATA[0]".into()],
            },
        ]
    );

    let scalar_broadcast = map_pin_bus_to_instances("R5[3:0]", "M", "0")?;
    assert_eq!(scalar_broadcast.len(), 4);
    assert!(scalar_broadcast.iter().all(|e| e.signals == vec!["0"]));

    let multi_pin_broadcast = map_pin_bus_to_instances("X[1:0]", "D[1:0]", "BUS[1:0]")?;
    assert_eq!(multi_pin_broadcast[0].signals, vec!["BUS[1]", "BUS[0]"]);
    assert_eq!(multi_pin_broadcast[1].signals, vec!["BUS[1]", "BUS[0]"]);

    assert!(matches!(
        map_pin_bus_to_instances("R5[3:0]", "P", "DATA[2:0]"),
        Err(NetlistError::BusWidthMismatch {
            expected: 4,
            actual: 3,
            ..
        })
    ));

    let modulo_array = map_pin_bus_to_instances("C3[255:0]", "p", "NET[31:0]")?;
    assert_eq!(modulo_array.len(), 256);
    assert_eq!(modulo_array[0].instance_name, "C3[255]");
    assert_eq!(modulo_array[0].signals, vec!["NET[31]"]);
    assert_eq!(modulo_array[31].signals, vec!["NET[0]"]);
    assert_eq!(modulo_array[32].signals, vec!["NET[31]"]);
    assert_eq!(modulo_array[255].instance_name, "C3[0]");
    assert_eq!(modulo_array[255].signals, vec!["NET[0]"]);

    let multi_pin_modulo = map_pin_bus_to_instances("X[3:0]", "D[1:0]", "B[3:0]")?;
    assert_eq!(multi_pin_modulo.len(), 4);
    assert_eq!(multi_pin_modulo[0].signals, vec!["B[3]", "B[2]"]);
    assert_eq!(multi_pin_modulo[1].signals, vec!["B[1]", "B[0]"]);
    assert_eq!(multi_pin_modulo[2].signals, vec!["B[3]", "B[2]"]);
    assert_eq!(multi_pin_modulo[3].signals, vec!["B[1]", "B[0]"]);
    Ok(())
}
