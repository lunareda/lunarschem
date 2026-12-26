// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn loads_xschemrc_overlays_lunarschem_toml_and_migrates() -> Result<(), EngineError> {
    let mut s = Session::new();
    let rc = r#"
set XSCHEM_LIBRARY_PATH /pdk/sky130A/libs.tech/xschem
set SKYWATER_MODELS /pdk/sky130A/libs.tech/ngspice
set bus_replacement_char {<>}
"#;
    let res = s.execute(
        "project.config.load_xschemrc",
        &json!({
            "path": "/pdk/sky130A/libs.tech/xschem/xschemrc",
            "text": rc
        }),
    )?;
    assert_eq!(
        res["config"]["pdk"]["vars"]["SKYWATER_MODELS"],
        "/pdk/sky130A/libs.tech/ngspice"
    );
    assert_eq!(res["config"]["netlist"]["bus_replacement_char"], "<>");

    // Overlay lunarschem.toml on top; TOML wins for overridden fields.
    let toml_res = s.execute(
        "project.config.load_toml",
        &json!({
            "source": "/proj/lunarschem.toml",
            "text": "[project]\nname = \"bandgap\"\n[pdk.vars]\nSKYWATER_MODELS = \"/override/models\"\n"
        }),
    )?;
    assert_eq!(toml_res["config"]["project"]["name"], "bandgap");
    assert_eq!(
        toml_res["config"]["pdk"]["vars"]["SKYWATER_MODELS"],
        "/override/models"
    );
    assert_eq!(toml_res["config"]["netlist"]["bus_replacement_char"], "<>");
    assert_eq!(
        toml_res["loaded_sources"],
        json!([
            "/pdk/sky130A/libs.tech/xschem/xschemrc",
            "/proj/lunarschem.toml"
        ])
    );

    let migrated = s.execute(
        "project.migrate_xschemrc",
        &json!({ "path": "/pdk/sky130A/libs.tech/xschem/xschemrc", "text": rc }),
    )?;
    let toml_out = migrated["toml"].as_str().unwrap_or("");
    assert!(toml_out.contains("SKYWATER_MODELS"));
    assert!(toml_out.contains("bus_replacement_char"));
    Ok(())
}

#[test]
fn netlist_and_render_evaluate_tcleval_and_honor_strict_mode() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.execute(
        "project.config.load_xschemrc",
        &json!({
            "path": "/pdk/sky130A/libs.tech/xschem/xschemrc",
            "text": "set SKYWATER_MODELS /pdk/sky130A/libs.tech/ngspice\nset IGNORE 1\n"
        }),
    )?;

    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/res.sym",
            "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist tcleval(R=[to_eng [ev \\{ @val * 2 \\}]])\" template=\"name=R1 val=500\"}\nT {tcleval(@name=[to_eng [ev \\{@val * 2\\}]])} 0 0 0 0 0.2 0.2 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
        }),
    )?;
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/code.sym",
            "text": "v {xschem version=3.4.8}\nK {type=netlist_commands format=\"tcleval(@value)\" template=\"name=TT\"}\n"
        }),
    )?;

    let sch = "v {xschem version=3.4.8}\n\
        N 0 -30 40 -30 {lab=IN}\n\
        N 0 30 40 30 {lab=0}\n\
        C {devices/res.sym} 0 0 0 0 {name=R1 val=500}\n\
        C {devices/res.sym} 100 0 0 0 {name=Rskip spice_ignore=\"tcleval([if \\{$IGNORE == 1\\} \\{return \\{true\\}\\} else \\{return \\{false\\}\\}])\"}\n\
        C {devices/code.sym} 200 0 0 0 {name=LIB value=\".lib $::SKYWATER_MODELS/sky130.lib.spice tt\"}\n";
    s.execute("doc.load", &json!({ "name": "top.sch", "text": sch }))?;

    let spice = s.execute("netlist.spice", &json!({}))?;
    let spice_text = spice["spice"].as_str().unwrap_or("");
    assert!(spice_text.contains("R1 IN 0 R=1k"), "spice:\n{spice_text}");
    assert!(
        spice_text.contains(".lib /pdk/sky130A/libs.tech/ngspice/sky130.lib.spice tt"),
        "spice:\n{spice_text}"
    );
    assert!(!spice_text.contains("Rskip"), "spice:\n{spice_text}");

    let svg = s.execute("view.render", &json!({ "format": "svg" }))?;
    let svg_text = svg["svg"].as_str().unwrap_or("");
    assert!(svg_text.contains("R1=1k"), "svg:\n{svg_text}");

    // Broken `tcleval(` emits diagnostic in default mode and fails in strict mode.
    s.execute(
        "sch.instance.place",
        &json!({
            "symbol": "devices/code.sym",
            "pos": [300, 0],
            "props": { "name": "BAD", "value": "tcleval([unknown_proc_xyz])" }
        }),
    )?;
    let non_strict = s.execute("netlist.spice", &json!({}))?;
    let diags = non_strict["diagnostics"].as_array().map_or(0, Vec::len);
    assert!(diags >= 1);

    let strict_err = s.execute("netlist.spice", &json!({ "strict_scripts": true }));
    assert!(matches!(strict_err, Err(EngineError::Netlist(_))));
    Ok(())
}
