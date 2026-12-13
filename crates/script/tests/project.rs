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
SKYWATER_MODELS = "/Users/me/pdks/sky130A/libs.tech/ngspice"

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
        Some("/Users/me/pdks/sky130A/libs.tech/ngspice")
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
