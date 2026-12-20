// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_script::project` through the public API.

use ferroschem_script::project::ProjectConfig;

#[test]
fn round_trips_ferroschem_toml_and_applies_overlay_precedence() {
    let mut base = ProjectConfig::default();
    base.project.start_window = Some("sky130_tests/top.sch".into());
    base.pdk
        .vars
        .insert("SKYWATER_MODELS".into(), "/old/models".into());
    base.libraries.search_paths.push("/pdk/xschem".into());
    base.libraries
        .dir_colors
        .insert("sky130_fd_pr$".into(), "blue".into());

    let toml_text = r#"
[project]
name = "sky130-bandgap"
start_window = "tb_bandgap.fsch"

[pdk]
name = "sky130A"

[pdk.vars]
SKYWATER_MODELS = "/home/designer/pdks/sky130A/libs.tech/ngspice"

[libraries]
search_paths = ["./libs", "/pdk/xschem"]

[netlist]
local_netlist_dir = true
bus_replacement_char = "<>"

[sim]
extra_options = ["option klu"]
"#;
    let Ok(overlay) = ProjectConfig::from_toml(toml_text) else {
        assert!(ProjectConfig::from_toml(toml_text).is_ok());
        return;
    };
    base.merge_overlay(overlay);

    assert_eq!(base.project.name.as_deref(), Some("sky130-bandgap"));
    assert_eq!(
        base.project.start_window.as_deref(),
        Some("tb_bandgap.fsch")
    );
    assert_eq!(
        base.pdk.vars.get("SKYWATER_MODELS").map(String::as_str),
        Some("/home/designer/pdks/sky130A/libs.tech/ngspice")
    );
    assert_eq!(base.libraries.search_paths, vec!["/pdk/xschem", "./libs"]);
    assert_eq!(base.netlist.local_netlist_dir, Some(true));
    assert_eq!(base.netlist.bus_replacement_char.as_deref(), Some("<>"));

    let Ok(serialized) = base.to_toml() else {
        assert!(base.to_toml().is_ok());
        return;
    };
    let Ok(reparsed) = ProjectConfig::from_toml(&serialized) else {
        assert!(ProjectConfig::from_toml(&serialized).is_ok());
        return;
    };
    assert_eq!(reparsed, base);
}

#[test]
fn reads_the_digital_section_and_overlays_it() {
    let mut base = ProjectConfig::default();
    base.digital.simulator = Some("verilator".into());
    base.digital.sources.push("rtl/old.v".into());
    base.digital.families.insert(
        "core".into(),
        ferroschem_script::LogicFamilyConfig {
            supply: Some("3.3".into()),
            rise: Some("1n".into()),
            ..Default::default()
        },
    );
    base.digital
        .connect_rules
        .push(ferroschem_script::ConnectRuleConfig {
            name: "io".into(),
            family: "old".into(),
            ..Default::default()
        });

    let toml_text = r#"
[digital]
simulator = "icarus"
standard = 2005
vhdl_standard = "08"
sources = ["rtl/*.v", "rtl/old.v"]
defines = { WIDTH = "8" }
dump = "fst"
default_testbench = "tb_counter"

[digital.families.core]
supply = 1.8
input_low = 0.9
input_high = 0.9

[[digital.connect_rules]]
name = "io"
family = "core"
nets = ["pad*"]
direction = "inout"

[[digital.connect_rules]]
name = "slow"
family = "core"
nets = ["clk"]
"#;
    let Ok(overlay) = ProjectConfig::from_toml(toml_text) else {
        assert!(ProjectConfig::from_toml(toml_text).is_ok());
        return;
    };
    assert_eq!(overlay.digital.standard.as_deref(), Some("2005"));
    base.merge_overlay(overlay);

    let digital = &base.digital;
    assert_eq!(digital.simulator.as_deref(), Some("icarus"));
    assert_eq!(digital.sources, vec!["rtl/old.v", "rtl/*.v"]);
    assert_eq!(digital.defines.get("WIDTH").map(String::as_str), Some("8"));
    let core = digital.families.get("core");
    assert_eq!(core.and_then(|f| f.supply.as_deref()), Some("1.8"));
    assert_eq!(core.and_then(|f| f.rise.as_deref()), Some("1n"));
    assert_eq!(core.and_then(|f| f.input_high.as_deref()), Some("0.9"));
    // A rule with the same name is replaced in place; a new one is added after.
    let names: Vec<(&str, &str)> = digital
        .connect_rules
        .iter()
        .map(|r| (r.name.as_str(), r.family.as_str()))
        .collect();
    assert_eq!(names, vec![("io", "core"), ("slow", "core")]);
    assert_eq!(
        digital.connect_rules.first().map(|r| r.direction.as_str()),
        Some("inout")
    );

    let reparsed = base
        .to_toml()
        .ok()
        .and_then(|t| ProjectConfig::from_toml(&t).ok());
    assert_eq!(reparsed.as_ref(), Some(&base));
    // A project with no [digital] section reads as before.
    assert_eq!(
        ProjectConfig::from_toml("[project]\nname = \"x\"\n").map(|c| c.digital),
        Ok(Default::default())
    );
}
