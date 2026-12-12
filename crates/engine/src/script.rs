// SPDX-License-Identifier: GPL-3.0-or-later
//! Script execution command (`script.eval`) for sandboxed Lua macros and Tcl scripts
//! with atomic rollback, single grouped undo entries, and AI review-before-apply staging.

use ferroschem_script::{ScriptError, ScriptHost};
use serde_json::{Value, json};

use crate::diff::compute_document_diff;
use crate::project::SessionScriptHost;
use crate::registry::{CommandMeta, command_catalog};
use crate::review::{BatchStep, is_ai_source};
use crate::{EngineError, Session};

struct SessionCommandHost<'a> {
    session: &'a mut Session,
    recorded_mutating_steps: Vec<BatchStep>,
    total_commands: usize,
    catalog: Vec<CommandMeta>,
}

impl SessionCommandHost<'_> {
    fn is_forbidden_command(command_id: &str) -> bool {
        matches!(
            command_id,
            "edit.batch"
                | "edit.undo"
                | "edit.redo"
                | "edit.history.goto"
                | "doc.load"
                | "doc.new"
                | "hier.descend"
                | "hier.ascend"
                | "hier.navigate"
                | "ai.config.set"
                | "ai.proposal.stage"
                | "ai.proposal.approve"
                | "ai.proposal.reject"
                | "script.eval"
                | "project.config.load_toml"
                | "project.config.load_xschemrc"
                | "lib.register_symbol"
                | "lib.register_schematic"
                | "lib.register_generator"
                | "sim.config.set"
                | "sim.run"
                | "sim.load_raw"
                | "sim.clear"
                | "sim.corners.set"
                | "sim.corners.run"
                | "sim.veriloga.compile"
                | "sim.xspice.compile"
                | "layout.load"
                | "layout.close"
        ) || command_id.starts_with("verify.")
    }

    fn is_recorded_state_command(command_id: &str) -> bool {
        matches!(
            command_id,
            "sel.set" | "sel.all" | "sel.clear" | "sel.box" | "doc.grid.set" | "edit.copy"
        )
    }
}

impl ScriptHost for SessionCommandHost<'_> {
    fn get_setting(&self, key: &str) -> Option<String> {
        if key == "sim_sch_path" {
            return Some(self.session.hier_path());
        }
        None
    }

    fn exec_command(&mut self, command_id: &str, params: &Value) -> Result<Value, ScriptError> {
        if Self::is_forbidden_command(command_id) {
            return Err(ScriptError::Eval(format!(
                "command `{command_id}` is not allowed inside scripts"
            )));
        }
        let mutates = self
            .catalog
            .iter()
            .find(|m| m.id == command_id)
            .is_some_and(|m| m.mutates_document);
        let result = self
            .session
            .execute(command_id, params)
            .map_err(|e| ScriptError::Eval(e.to_string()))?;
        self.total_commands = self.total_commands.saturating_add(1);
        if mutates || Self::is_recorded_state_command(command_id) {
            self.recorded_mutating_steps.push(BatchStep {
                id: command_id.to_owned(),
                params: params.clone(),
            });
        }
        Ok(result)
    }
}

fn optional_string_param(params: &Value, key: &str) -> Result<Option<String>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a string"))),
    }
}

impl Session {
    pub(crate) fn cmd_script_eval(&mut self, params: &Value) -> Result<Value, EngineError> {
        if self.in_script {
            return Err(EngineError::InvalidParams(
                "nested `script.eval` execution is not allowed".into(),
            ));
        }

        let code = params
            .get("code")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `code`".into()))?;
        let lang = optional_string_param(params, "lang")?.unwrap_or_else(|| "lua".to_owned());
        let source = optional_string_param(params, "source")?.unwrap_or_else(|| "user".to_owned());
        let summary = optional_string_param(params, "summary")?;

        match lang.as_str() {
            "lua" => {
                let label = optional_string_param(params, "label")?
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Lua script".to_owned());
                self.eval_lua_in_session(code, label, source, summary)
            }
            "tcl" => self.eval_tcl_in_session(code, &source),
            other => Err(EngineError::InvalidParams(format!(
                "unsupported script language `{other}` (expected `lua` or `tcl`)"
            ))),
        }
    }

    fn eval_lua_in_session(
        &mut self,
        code: &str,
        label: String,
        source: String,
        summary: Option<String>,
    ) -> Result<Value, EngineError> {
        let pdk_vars = self.script_runtime.config.pdk.vars.clone();
        let limits = self.script_runtime.limits;

        let prev_doc = self.document.clone();
        let prev_name = self.document_name.clone();
        let prev_sel = self.selection.clone();
        let prev_grid = self.grid_spacing;
        let prev_snap = self.snap_to_grid;
        let prev_rev = self.revision;
        let prev_doc_rev = self.document_revision;
        let outer_in_batch = self.in_batch;

        self.in_batch = true;
        self.in_script = true;

        let mut host = SessionCommandHost {
            session: self,
            recorded_mutating_steps: Vec::new(),
            total_commands: 0,
            catalog: command_catalog(),
        };
        let eval_res = ferroschem_script::lua::eval_lua_macro(code, &pdk_vars, &limits, &mut host);
        let recorded_steps = std::mem::take(&mut host.recorded_mutating_steps);
        let total_commands = host.total_commands;
        drop(host);

        self.in_script = false;
        self.in_batch = outer_in_batch;

        let out = match eval_res {
            Ok(out) => out,
            Err(err) => {
                self.document = prev_doc;
                self.document_name = prev_name;
                self.selection = prev_sel;
                self.grid_spacing = prev_grid;
                self.snap_to_grid = prev_snap;
                self.revision = prev_rev;
                self.document_revision = prev_doc_rev;
                return Err(EngineError::Script(err));
            }
        };

        let diff = compute_document_diff(&prev_doc, &self.document);
        let mutated = self.document != prev_doc || !recorded_steps.is_empty();

        if !outer_in_batch && is_ai_source(&source) && self.ai_review_before_apply && mutated {
            self.document = prev_doc;
            self.document_name = prev_name;
            self.selection = prev_sel;
            self.grid_spacing = prev_grid;
            self.snap_to_grid = prev_snap;
            self.revision = prev_rev;
            self.document_revision = prev_doc_rev;

            if recorded_steps.len() > crate::edit::MAX_BATCH_COMMANDS {
                return Err(EngineError::InvalidParams(format!(
                    "AI script produced {} steps, exceeding limit ({})",
                    recorded_steps.len(),
                    crate::edit::MAX_BATCH_COMMANDS
                )));
            }

            let mut staged =
                self.stage_proposal_from_steps(label, summary, source, recorded_steps)?;
            if let Some(obj) = staged.as_object_mut() {
                obj.insert("lang".to_owned(), Value::String("lua".to_owned()));
                obj.insert("result".to_owned(), out.result);
                obj.insert("stdout".to_owned(), json!(out.stdout));
                obj.insert("commands_executed".to_owned(), json!(total_commands));
                obj.insert("mutated".to_owned(), Value::Bool(false));
            }
            return Ok(staged);
        }

        if !outer_in_batch {
            if mutated {
                self.record_history(label, "script.eval", true, recorded_steps.len().max(1));
            } else if self.selection != prev_sel {
                self.bump_revision();
            }
        }

        Ok(json!({
            "lang": "lua",
            "result": out.result,
            "stdout": out.stdout,
            "commands_executed": total_commands,
            "mutated": mutated,
            "diff_summary": diff.summary(),
            "revision": self.revision(),
        }))
    }

    fn eval_tcl_in_session(&mut self, code: &str, source: &str) -> Result<Value, EngineError> {
        let hier_path = self.hier_path();
        let vfs = ferroschem_script::MemoryVfs {
            env: self.script_runtime.config.pdk.vars.clone(),
            ..Default::default()
        };
        let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_ref());

        if is_ai_source(source) {
            let mut isolated = self.script_runtime.tcl.clone();
            let start_out = isolated.output.len();
            self.in_script = true;
            let eval_res = isolated.eval(code, &vfs, &mut host);
            self.in_script = false;
            let result = eval_res?;
            let stdout: Vec<String> = isolated.output.drain(start_out..).collect();
            return Ok(json!({
                "lang": "tcl",
                "result": result,
                "stdout": stdout,
                "commands_executed": 0,
                "mutated": false,
                "revision": self.revision(),
            }));
        }

        let start_out = self.script_runtime.tcl.output.len();
        self.in_script = true;
        let eval_res = self.script_runtime.tcl.eval(code, &vfs, &mut host);
        self.in_script = false;

        let result = match eval_res {
            Ok(v) => v,
            Err(err) => {
                self.script_runtime.tcl.output.truncate(start_out);
                return Err(err.into());
            }
        };
        let stdout: Vec<String> = self.script_runtime.tcl.output.drain(start_out..).collect();

        Ok(json!({
            "lang": "tcl",
            "result": result,
            "stdout": stdout,
            "commands_executed": 0,
            "mutated": false,
            "revision": self.revision(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua_script_generates_divider_evaluates_inline_and_groups_single_undo()
    -> Result<(), EngineError> {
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
            ferroschem.place("lua_res.sym", {0, 0}, { props = { name = "R1", R_OHM = "2000" } })
            ferroschem.place("lua_res.sym", {0, 60}, { props = { name = "R2", R_OHM = "4000" } })
            ferroschem.add_wire({0, -30}, {40, -30}, { lab = "VIN" })
            ferroschem.add_wire({0, 30}, {40, 30}, { lab = "VOUT" })
            ferroschem.add_wire({0, 90}, {40, 90}, { lab = "0" })
            return { count = #ferroschem.list_instances() }
        "#;

        let res = s.execute(
            "script.eval",
            &json!({ "code": lua_code, "label": "Build divider" }),
        )?;
        assert_eq!(res["lang"], "lua");
        assert_eq!(res["stdout"], json!(["building divider"]));
        assert_eq!(res["mutated"], true);
        assert_eq!(res["result"]["count"], 2);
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
                    ferroschem.add_wire({0, 0}, {40, 0}, { lab = "TEMP" })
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
                        return ferroschem.exec("script.eval", { code = "return 1" })
                    end)
                    local ok2, msg2 = pcall(function()
                        return ferroschem.exec("ai.proposal.approve", { id = 1 })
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
                    ferroschem.add_wire({0, 0}, {40, 0}, { lab = "VIN" })
                    ferroschem.add_wire({0, 20}, {40, 20}, { lab = "VOUT" })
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
    fn script_eval_blocks_config_sim_and_replays_sel_set_in_ai_proposals() -> Result<(), EngineError>
    {
        let mut s = Session::new();
        s.execute(
            "sch.wire.add",
            &json!({ "a": [0, 0], "b": [40, 0], "lab": "KEEP" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [0, 20], "b": [40, 20], "lab": "DROP" }),
        )?;
        // Pre-select wire 0 ("KEEP") before running AI script that deletes wire 1 ("DROP").
        s.execute("sel.set", &json!({ "wires": [0] }))?;

        let blocked = s.execute(
            "script.eval",
            &json!({
                "code": r#"
                    local o1, _ = pcall(function() return ferroschem.exec("project.config.load_toml", { text = "" }) end)
                    local o2, _ = pcall(function() return ferroschem.exec("lib.register_symbol", { name = "x.sym", text = "v {}" }) end)
                    local o3, _ = pcall(function() return ferroschem.exec("sim.run", {}) end)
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
                    ferroschem.exec("sel.set", { wires = { 1 } })
                    ferroschem.exec("edit.delete", {})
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
        use ferroschem_core::SymbolResolver;
        let builtins = crate::builtin_fundamentals();
        for preset in ferroschem_sim::behavioral_presets() {
            assert!(
                builtins.memory.resolve_symbol(preset.symbol_id).is_some(),
                "missing fundamental symbol `{}` for behavioral preset `{}`",
                preset.symbol_id,
                preset.id
            );
        }
        Ok(())
    }
}
