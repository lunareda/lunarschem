// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_script::lua::macro_host` through the public API.

#![cfg(feature = "lua")]

use ferroschem_script::host::{NoopHost, ScriptHost};
use ferroschem_script::lua::macro_host::eval_lua_macro;
use ferroschem_script::{ScriptError, ScriptLimits};
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;

#[test]
fn enforces_fuel_limit_and_sandbox_isolation() {
    let mut pdk_vars = BTreeMap::new();
    pdk_vars.insert("PDK".into(), "sky130A".into());
    let limits = ScriptLimits {
        max_eval_steps: 2_000,
        ..Default::default()
    };
    let mut host = NoopHost;

    let loop_res = eval_lua_macro("while true do end", &pdk_vars, &limits, &mut host);
    assert!(matches!(loop_res, Err(ScriptError::LimitExceeded(_))));

    let sandbox_res = eval_lua_macro(
        "return { io = type(io), os = type(os), dbg = type(debug), loadfile = type(loadfile), dofile = type(dofile) }",
        &pdk_vars,
        &limits,
        &mut host,
    );
    assert_eq!(
        sandbox_res.map(|o| o.result),
        Ok(serde_json::json!({
            "io": "nil",
            "os": "nil",
            "dbg": "nil",
            "loadfile": "nil",
            "dofile": "nil",
        }))
    );
}

#[test]
fn converts_json_tables_and_rejects_cycles() {
    let pdk_vars = BTreeMap::new();
    let limits = ScriptLimits::default();
    let mut host = NoopHost;

    let ok_res = eval_lua_macro(
        r#"return { arr = {10, 20, 30}, empty = {}, obj = { a = true, b = "hi" } }"#,
        &pdk_vars,
        &limits,
        &mut host,
    );
    assert_eq!(
        ok_res.map(|o| o.result),
        Ok(serde_json::json!({
            "arr": [10, 20, 30],
            "empty": {},
            "obj": { "a": true, "b": "hi" }
        }))
    );

    let cyc_res = eval_lua_macro(
        "local t = {}; t.self = t; return t",
        &pdk_vars,
        &limits,
        &mut host,
    );
    assert!(matches!(cyc_res, Err(ScriptError::Eval(_))));
}

#[test]
fn macro_trampoline_calls_host_commands_supports_pcall_and_captures_print() {
    struct MockHost {
        calls: Vec<(String, JsonValue)>,
    }
    impl ScriptHost for MockHost {
        fn get_setting(&self, key: &str) -> Option<String> {
            (key == "sim_sch_path").then(|| "x1.".to_owned())
        }
        fn exec_command(
            &mut self,
            command_id: &str,
            params: &JsonValue,
        ) -> Result<JsonValue, ScriptError> {
            self.calls.push((command_id.to_owned(), params.clone()));
            match command_id {
                "sch.wire.add" => Ok(serde_json::json!({ "added": 1 })),
                "sch.instance.place" => Ok(serde_json::json!({ "index": 0, "name": "R1" })),
                "doc.instances" => Ok(serde_json::json!([
                    { "index": 0, "name": "R1", "symbol": "res.fsym" }
                ])),
                "sch.prop.set" => Ok(serde_json::json!({ "ok": true })),
                "net.list" => Ok(serde_json::json!({ "nets": [] })),
                "fail.cmd" => Err(ScriptError::Eval("simulated host failure".into())),
                _ => Err(ScriptError::Eval(format!("unexpected cmd {command_id}"))),
            }
        }
    }

    let mut pdk_vars = BTreeMap::new();
    pdk_vars.insert("SKYWATER_MODELS".into(), "/pdks/sky130A".into());
    let mut host = MockHost { calls: Vec::new() };
    let limits = ScriptLimits::default();

    let code = r#"
            print("models", ferroschem.get_var("SKYWATER_MODELS"), ferroschem.get_var("sim_sch_path"))
            local w = ferroschem.add_wire({0, 0}, {40, 0}, { lab = "IN" })
            local inst = ferroschem.place("res.fsym", {40, 20}, { props = { value = "1k" } })
            ferroschem.set_prop("R1", "value", to_eng(2000))
            local ok, err = pcall(function()
                return ferroschem.exec("fail.cmd", {})
            end)
            return {
                wire_added = w.added,
                placed = inst.name,
                pcall_ok = ok,
                pcall_err = err,
                nets_count = #ferroschem.nets().nets,
            }
        "#;

    let out = eval_lua_macro(code, &pdk_vars, &limits, &mut host);
    let Ok(out) = out else {
        assert!(out.is_ok(), "unexpected error: {out:?}");
        return;
    };
    assert_eq!(out.stdout, vec!["models\t/pdks/sky130A\tx1."]);
    assert_eq!(out.result["wire_added"], 1);
    assert_eq!(out.result["placed"], "R1");
    assert_eq!(out.result["pcall_ok"], false);
    assert!(
        out.result["pcall_err"]
            .as_str()
            .is_some_and(|s| s.contains("simulated host failure"))
    );
    assert_eq!(out.result["nets_count"], 0);
    assert_eq!(host.calls.len(), 6);
}

#[test]
fn enforces_memory_dag_and_print_safety_caps() {
    let pdk_vars = BTreeMap::new();
    let limits = ScriptLimits {
        max_lua_memory_bytes: 2 * 1024 * 1024,
        ..Default::default()
    };
    let mut host = NoopHost;

    // String-doubling OOM loop must abort via memory cap without crashing.
    let oom_res = eval_lua_macro(
        r#"local s = "x"; for i = 1, 30 do s = s .. s end; return #s"#,
        &pdk_vars,
        &limits,
        &mut host,
    );
    assert!(matches!(oom_res, Err(ScriptError::LimitExceeded(_))));

    // Shared DAG blowup in lua_to_json must abort via node/byte cap.
    let dag_res = eval_lua_macro(
        r#"local t = {"payload"}; for i = 1, 25 do t = {t, t} end; return t"#,
        &pdk_vars,
        &limits,
        &mut host,
    );
    assert!(matches!(dag_res, Err(ScriptError::LimitExceeded(_))));

    // print() formats tables and non-finite numbers cleanly instead of failing.
    let print_res = eval_lua_macro(
        r#"print({1, 2}, 0/0, 1/0, -1/0); return 1"#,
        &pdk_vars,
        &limits,
        &mut host,
    );
    assert_eq!(
        print_res.map(|o| o.stdout),
        Ok(vec!["<table>\tnan\tinf\t-inf".to_owned()])
    );
}
