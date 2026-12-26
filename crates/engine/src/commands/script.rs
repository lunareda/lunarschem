// SPDX-License-Identifier: GPL-3.0-or-later
//! Script execution command (`script.eval`) for sandboxed Lua macros and Tcl scripts
//! with atomic rollback, single grouped undo entries, and AI review-before-apply staging.

use ferroschem_script::{ScriptError, ScriptHost};
use serde_json::{Value, json};

use crate::assistant::{assistant_refusal, is_ai_source, is_no_step};
use crate::diff::compute_document_diff;
use crate::layout::edit::sets_up_layout;
use crate::project::SessionScriptHost;
use crate::registry::{CommandMeta, command_catalog};
use crate::review::BatchStep;
use crate::{EngineError, Session};

struct SessionCommandHost<'a> {
    session: &'a mut Session,
    recorded_mutating_steps: Vec<BatchStep>,
    total_commands: usize,
    catalog: Vec<CommandMeta>,
    /// An assistant wrote the script.
    by_ai: bool,
}

impl SessionCommandHost<'_> {
    fn is_forbidden_command(command_id: &str) -> bool {
        // Beyond what no step can be: results and library cells are not taken back with the script.
        matches!(
            command_id,
            "lib.register_symbol"
                | "lib.register_schematic"
                | "lib.register_generator"
                | "sim.config.set"
                | "sim.run"
                | "sim.load_raw"
                | "wave.load"
                | "sim.clear"
                | "sim.corners.set"
                | "sim.corners.run"
                | "sim.veriloga.inspect"
        ) || is_no_step(command_id)
            || (command_id.starts_with("hdl.") && command_id != "hdl.sim.status")
    }

    fn is_recorded_state_command(command_id: &str) -> bool {
        matches!(
            command_id,
            "sel.set" | "sel.all" | "sel.clear" | "sel.box" | "doc.grid.set" | "edit.copy"
        ) || sets_up_layout(command_id)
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
        let mut catalog = self.catalog.iter();
        let mutates = catalog.any(|m| m.id == command_id && m.edits());
        if self.by_ai
            && let Some(why) = assistant_refusal(command_id, params)
        {
            return Err(ScriptError::Eval(why));
        }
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

        let before = self.before(std::iter::once("layout.batch"));
        let outer_in_batch = self.in_batch;

        self.in_batch = true;
        self.in_script = true;

        let mut host = SessionCommandHost {
            session: self,
            recorded_mutating_steps: Vec::new(),
            total_commands: 0,
            catalog: command_catalog(),
            by_ai: is_ai_source(&source),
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
                self.go_back_to(before);
                return Err(EngineError::Script(err));
            }
        };

        let diff = compute_document_diff(&before.document, &self.document);
        let edited = self.document != before.document;
        let mutated = edited || !recorded_steps.is_empty();

        if !outer_in_batch && is_ai_source(&source) && self.ai_review_before_apply && mutated {
            self.go_back_to(before);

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

        // Setting up the layout or editing it is no edit of the schematic.
        let edits_sheet = edited || recorded_steps.iter().any(|s| !s.id.starts_with("layout."));
        if !outer_in_batch {
            self.join_layout_steps(before.layout.as_ref(), &label);
            let deltas = self.library_deltas_since(&before);
            if edits_sheet || !deltas.is_empty() {
                let steps = recorded_steps.len().max(1);
                self.record_history_with_library_deltas(label, "script.eval", true, steps, deltas);
            } else if self.selection != before.selection {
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
        let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_deref());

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
mod tests;
