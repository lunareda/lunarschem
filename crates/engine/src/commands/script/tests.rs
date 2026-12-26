// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn lua_script_generates_divider_evaluates_inline_and_groups_single_undo() -> Result<(), EngineError>
{
    let mut s = Session::new();

    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "lua_res.sym",
            "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist lua(to_eng(R_OHM))\" template=\"name=R1 R_OHM=1000\"}\nT {lua(name .. '=' .. to_eng(R_OHM))} 0 0 0 0 0.2 0.2 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
        }),
    )?;

    let lua_code = r#"
        print("building divider")
        lunarschem.place("lua_res.sym", {0, 0}, { props = { name = "R1", R_OHM = "2000" } })
        lunarschem.place("lua_res.sym", {0, 60}, { props = { name = "R2", R_OHM = "4000" } })
        lunarschem.add_wire({0, -30}, {40, -30}, { lab = "VIN" })
        lunarschem.add_wire({0, 30}, {40, 30}, { lab = "VOUT" })
        lunarschem.add_wire({0, 90}, {40, 90}, { lab = "0" })
        return { count = #lunarschem.list_instances() }
    "#;

    let res = s.execute(
        "script.eval",
        &json!({ "code": lua_code, "label": "Build divider" }),
    )?;
    assert_eq!(res["lang"], "lua");
    assert_eq!(res["stdout"], json!(["building divider"]));
    assert_eq!(res["mutated"], true);
    // Two resistors plus one net label part per named net (VIN, VOUT, 0).
    assert_eq!(res["result"]["count"], 5);
    assert_eq!(s.history().len(), 2);

    let spice = s.execute("netlist.spice", &json!({}))?;
    let spice_text = spice["spice"].as_str().unwrap_or("");
    assert!(
        spice_text.contains("R1 VIN VOUT 2k"),
        "spice:\n{spice_text}"
    );
    assert!(spice_text.contains("R2 VOUT 0 4k"), "spice:\n{spice_text}");

    let svg = s.execute("view.render", &json!({ "format": "svg" }))?;
    let svg_text = svg["svg"].as_str().unwrap_or("");
    assert!(svg_text.contains("R1=2k"), "svg:\n{svg_text}");
    assert!(svg_text.contains("R2=4k"), "svg:\n{svg_text}");

    // One grouped undo reverts the entire generated divider.
    s.execute("edit.undo", &json!({}))?;
    assert_eq!(s.execute("sch.wire.count", &json!({}))?, 0);
    assert_eq!(s.execute("doc.instances", &json!({}))?, json!([]));

    // Redo restores it.
    s.execute("edit.redo", &json!({}))?;
    assert_eq!(s.execute("sch.wire.count", &json!({}))?, 3);
    Ok(())
}

#[test]
fn lua_script_rolls_back_on_error_and_blocks_forbidden_commands() -> Result<(), EngineError> {
    let mut s = Session::new();
    let initial_rev = s.document_revision();

    let err = s.execute(
        "script.eval",
        &json!({
            "code": r#"
                lunarschem.add_wire({0, 0}, {40, 0}, { lab = "TEMP" })
                error("abort mid-script")
            "#
        }),
    );
    assert!(matches!(err, Err(EngineError::Script(_))));
    assert_eq!(s.execute("sch.wire.count", &json!({}))?, 0);
    assert_eq!(s.history().len(), 1);
    assert_eq!(s.document_revision(), initial_rev);

    // Forbidden commands fail cleanly even when called directly.
    let forbidden_res = s.execute(
        "script.eval",
        &json!({
            "code": r#"
                local ok, msg = pcall(function()
                    return lunarschem.exec("script.eval", { code = "return 1" })
                end)
                local ok2, msg2 = pcall(function()
                    return lunarschem.exec("ai.proposal.approve", { id = 1 })
                end)
                return { ok = ok, msg = msg, ok2 = ok2, msg2 = msg2 }
            "#
        }),
    )?;
    assert_eq!(forbidden_res["result"]["ok"], false);
    assert_eq!(forbidden_res["result"]["ok2"], false);
    assert!(
        forbidden_res["result"]["msg"]
            .as_str()
            .is_some_and(|m| m.contains("not allowed"))
    );
    assert!(
        forbidden_res["result"]["msg2"]
            .as_str()
            .is_some_and(|m| m.contains("not allowed"))
    );
    Ok(())
}

#[test]
fn ai_source_stages_lua_edits_for_review_and_applies_on_approval() -> Result<(), EngineError> {
    let mut s = Session::new();
    assert!(s.ai_review_before_apply());

    let staged = s.execute(
        "script.eval",
        &json!({
            "source": "ai",
            "label": "AI wire generator",
            "summary": "Add VIN and VOUT wires",
            "code": r#"
                print("staging")
                lunarschem.add_wire({0, 0}, {40, 0}, { lab = "VIN" })
                lunarschem.add_wire({0, 20}, {40, 20}, { lab = "VOUT" })
                return "done"
            "#
        }),
    )?;
    assert_eq!(staged["staged"], true);
    assert_eq!(staged["stdout"], json!(["staging"]));
    assert_eq!(staged["result"], "done");
    assert_eq!(s.execute("sch.wire.count", &json!({}))?, 0);
    assert_eq!(s.proposals().len(), 1);

    let proposal_id = staged["proposal"]["id"].as_u64().unwrap_or(0);
    let approved = s.execute("ai.proposal.approve", &json!({ "id": proposal_id }))?;
    assert_eq!(approved["approved"], true);
    assert_eq!(s.execute("sch.wire.count", &json!({}))?, 2);

    s.execute("edit.undo", &json!({}))?;
    assert_eq!(s.execute("sch.wire.count", &json!({}))?, 0);
    Ok(())
}

#[test]
fn script_eval_supports_tcl_mode() -> Result<(), EngineError> {
    let mut s = Session::new();
    let res = s.execute(
        "script.eval",
        &json!({
            "lang": "tcl",
            "code": "puts {hello from tcl}; expr {6 * 7}"
        }),
    )?;
    assert_eq!(res["lang"], "tcl");
    assert_eq!(res["result"], "42");
    assert_eq!(res["stdout"], json!(["hello from tcl"]));
    Ok(())
}

#[test]
fn script_eval_blocks_config_sim_and_replays_sel_set_in_ai_proposals() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.execute(
        "sch.wire.add",
        &json!({ "a": [0, 0], "b": [40, 0], "props": { "lab": "KEEP" } }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [0, 20], "b": [40, 20], "props": { "lab": "DROP" } }),
    )?;
    // Pre-select wire 0 ("KEEP") before running AI script that deletes wire 1 ("DROP").
    s.execute("sel.set", &json!({ "wires": [0] }))?;

    let blocked = s.execute(
        "script.eval",
        &json!({
            "code": r#"
                local o1, _ = pcall(function() return lunarschem.exec("project.config.load_toml", { text = "" }) end)
                local o2, _ = pcall(function() return lunarschem.exec("lib.register_symbol", { name = "x.sym", text = "v {}" }) end)
                local o3, _ = pcall(function() return lunarschem.exec("sim.run", {}) end)
                return { o1 = o1, o2 = o2, o3 = o3 }
            "#
        }),
    )?;
    assert_eq!(
        blocked["result"],
        json!({ "o1": false, "o2": false, "o3": false })
    );

    let staged = s.execute(
        "script.eval",
        &json!({
            "source": "ai",
            "label": "Delete DROP wire",
            "code": r#"
                lunarschem.exec("sel.set", { wires = { 1 } })
                lunarschem.exec("edit.delete", {})
            "#
        }),
    )?;
    assert_eq!(staged["staged"], true);
    let proposal_id = staged["proposal"]["id"].as_u64().unwrap_or(0);
    s.execute("ai.proposal.approve", &json!({ "id": proposal_id }))?;

    // Wire 0 ("KEEP") remains; wire 1 ("DROP") was deleted.
    assert_eq!(s.execute("sch.wire.count", &json!({}))?, json!(1));
    let remaining_lab = s
        .document
        .as_schematic()
        .and_then(|sch| sch.wires.first())
        .and_then(|w| w.props.get("lab"));
    assert_eq!(remaining_lab, Some("KEEP"));

    // Tcl script.eval uses sandboxed MemoryVfs (no host $env or files) and cleans output on error.
    let tcl_err = s.execute(
        "script.eval",
        &json!({ "lang": "tcl", "code": "puts {leaked}; error boom" }),
    );
    assert!(tcl_err.is_err());
    let tcl_ok = s.execute("script.eval", &json!({ "lang": "tcl", "code": "expr 1+1" }))?;
    assert_eq!(tcl_ok["stdout"], json!([]));

    let env_probe = s.execute(
        "script.eval",
        &json!({ "lang": "tcl", "code": "info exists env(PATH)" }),
    )?;
    assert_eq!(env_probe["result"], "0");

    // Every built-in behavioral preset resolves to an existing fundamental symbol.
    use lunarschem_core::SymbolResolver;
    let builtins = crate::builtin_fundamentals();
    for preset in lunarschem_sim::behavioral_presets() {
        assert!(
            builtins.memory.resolve_symbol(preset.symbol_id).is_some(),
            "missing fundamental symbol `{}` for behavioral preset `{}`",
            preset.symbol_id,
            preset.id
        );
    }
    Ok(())
}
