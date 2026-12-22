// SPDX-License-Identifier: GPL-3.0-or-later
//! Review-before-apply staging queue and `ai.*` commands (ADR 0007).
//!
//! Agent edits can be staged as a [`StagedProposal`] with dry-run validation and
//! a deterministic [`DocumentDiff`]. Approving a proposal applies every step
//! atomically as one grouped undo entry; rejecting discards it without touching
//! the document or history stack.

use ferroschem_core::SymbolResolver;
use serde::Serialize;
use serde_json::{Value, json};

use crate::diff::{DocumentDiff, compute_document_diff};
use crate::edit::MAX_BATCH_COMMANDS;
use crate::layout::edit::changes_layout;
use crate::registry::command_catalog;
use crate::{EngineError, Session, parse_bool_param};

/// Maximum number of pending staged proposals retained in a [`Session`].
pub const MAX_STAGED_PROPOSALS: usize = 32;

/// One command step inside an `edit.batch` or [`StagedProposal`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BatchStep {
    pub id: String,
    pub params: Value,
}

/// A validated, unapplied batch of edits waiting for explicit approval.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StagedProposal {
    pub id: u64,
    pub label: String,
    pub summary: Option<String>,
    pub source: String,
    pub base_document_revision: u64,
    pub base_hier_path: String,
    pub commands: Vec<BatchStep>,
    pub diff: DocumentDiff,
}

/// Return `false` for engine commands that an AI model must never invoke on its own
/// (such as disabling review-before-apply, self-approving staged edits, or overwriting
/// the open document via `doc.load`). The built-in assistant and the MCP server's
/// assistant mode both use this one list.
#[must_use]
pub fn is_assistant_allowed_command(command_id: &str) -> bool {
    !matches!(
        command_id,
        "ai.config.set"
            | "ai.proposal.approve"
            | "ai.proposal.reject"
            | "doc.load"
            | "doc.new"
            | "edit.undo"
            | "edit.redo"
            | "edit.history.goto"
            | "edit.history.restore"
            | "edit.history.restore_branch"
            | "sim.veriloga.compile"
            | "sim.xspice.compile"
            | "model.import"
            | "model.remove"
            | "model.convert"
            | "model.fetch.approve"
            | "model.fetch.reject"
            | "model.sources.set"
            | "app.update.download"
            | "app.update.cancel"
            | "app.update.install"
            | "app.update.skip"
            | "app.update.auto_check"
    ) && !command_id.starts_with("verify.")
        // Staging and review cover the schematic only, so far.
        && !changes_layout(command_id)
        && (!command_id.starts_with("hdl.") || command_id == "hdl.sim.status")
}

/// Why an agent may not pass these parameters to a command it may call, if it
/// may not. The `model.*` file commands read files on disk through `path` and
/// `archive_path`, so an agent names a finished download (`download`) or gives
/// text it wrote itself instead.
#[must_use]
pub fn assistant_param_refusal(command_id: &str, params: &serde_json::Value) -> Option<String> {
    let reads_files = matches!(
        command_id,
        "model.inspect" | "model.validate" | "model.validate.judge"
    );
    let named = ["path", "archive_path"]
        .into_iter()
        .find(|key| params.get(*key).is_some_and(|v| !v.is_null()))?;
    reads_files.then(|| {
        format!(
            "`{command_id}` cannot read files on disk for an AI assistant (`{named}`); \
             ask for the file with model.fetch.request and pass `download`"
        )
    })
}

/// Return `true` if `source` identifies an AI / assistant / agent caller.
#[must_use]
pub(crate) fn is_ai_source(source: &str) -> bool {
    matches!(source, "ai" | "assistant" | "agent")
}

/// Example shown in batch errors so a model can correct its next call.
const BATCH_ITEM_EXAMPLE: &str =
    r#"{"id": "sch.instance.place", "params": {"symbol": "res.sym", "pos": "auto"}}"#;

/// Keys that models commonly use for the command id of one batch item.
const BATCH_ID_KEYS: [&str; 6] = ["id", "command", "cmd", "name", "tool", "method"];

/// Keys that models commonly use for the parameters of one batch item.
const BATCH_PARAMS_KEYS: [&str; 4] = ["params", "arguments", "args", "input"];

/// Read one batch item leniently.
///
/// Language models do not always use the exact `{id, params}` shape. They often send
/// the tool name they were shown (`sch_instance_place`), call the id `command` or
/// `name`, call the parameters `arguments`, or send the arguments as a JSON string.
/// All of these mean the same thing, so we accept them instead of failing the whole
/// batch; anything we still cannot read gets an error that shows the expected shape.
fn normalize_batch_item(step_idx: usize, item: &Value) -> Result<(String, Value), EngineError> {
    let Some(obj) = item.as_object() else {
        return Err(EngineError::InvalidParams(format!(
            "batch step {step_idx} must be an object like {BATCH_ITEM_EXAMPLE}"
        )));
    };
    let raw_id = BATCH_ID_KEYS
        .iter()
        .find_map(|key| obj.get(*key).and_then(Value::as_str))
        .ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "batch step {step_idx} is missing the command `id`; use the shape {BATCH_ITEM_EXAMPLE}"
            ))
        })?;
    let cmd_id = canonical_command_id(raw_id).ok_or_else(|| {
        EngineError::InvalidParams(format!(
            "batch step {step_idx} names unknown command `{raw_id}`; use a dotted command id such as `sch.wire.add`"
        ))
    })?;
    let params = match BATCH_PARAMS_KEYS.iter().find_map(|key| obj.get(*key)) {
        Some(Value::String(text)) => serde_json::from_str(text).map_err(|e| {
            EngineError::InvalidParams(format!(
                "batch step {step_idx} has parameters that are not valid JSON: {e}"
            ))
        })?,
        Some(value) => value.clone(),
        None => {
            // Parameters written inline next to the id: `{"id": "...", "symbol": "..."}`.
            let inline: serde_json::Map<String, Value> = obj
                .iter()
                .filter(|(key, _)| !BATCH_ID_KEYS.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            if inline.is_empty() {
                Value::Null
            } else {
                Value::Object(inline)
            }
        }
    };
    Ok((cmd_id, params))
}

/// Map a dotted command id or its tool-name spelling (`sch_wire_add`) to the
/// catalogued dotted id. Returns `None` for names that match no command.
fn canonical_command_id(raw: &str) -> Option<String> {
    let catalog = command_catalog();
    if catalog.iter().any(|meta| meta.id == raw) {
        return Some(raw.to_owned());
    }
    catalog
        .iter()
        .find(|meta| meta.id.replace('.', "_") == raw)
        .map(|meta| meta.id.to_owned())
}

/// Validate and parse the `commands` array shared by `edit.batch` and `ai.proposal.stage`.
pub(crate) fn parse_batch_steps(
    params: &Value,
    allow_library: bool,
) -> Result<Vec<BatchStep>, EngineError> {
    let commands = params
        .get("commands")
        .and_then(Value::as_array)
        .ok_or_else(|| EngineError::InvalidParams("missing array parameter `commands`".into()))?;
    if commands.is_empty() {
        return Err(EngineError::InvalidParams(
            "`commands` array must not be empty".into(),
        ));
    }
    if commands.len() > MAX_BATCH_COMMANDS {
        return Err(EngineError::InvalidParams(format!(
            "`commands` length exceeds limit ({MAX_BATCH_COMMANDS})"
        )));
    }

    let mut steps = Vec::with_capacity(commands.len());
    for (step_idx, item) in commands.iter().enumerate() {
        let (cmd_id, step_params) = normalize_batch_item(step_idx, item)?;
        let cmd_id = cmd_id.as_str();
        let forbidden = matches!(
            cmd_id,
            "edit.batch"
                | "edit.undo"
                | "edit.redo"
                | "edit.history.goto"
                | "edit.history.restore"
                | "edit.history.restore_branch"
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
                | "sim.veriloga.compile"
                | "sim.xspice.compile"
                | "model.validate"
                | "model.import"
                | "model.remove"
        ) || cmd_id.starts_with("verify.")
            || changes_layout(cmd_id)
            || (cmd_id.starts_with("hdl.") && cmd_id != "hdl.sim.status")
            || (!allow_library
                && matches!(
                    cmd_id,
                    "lib.register_symbol" | "lib.register_schematic" | "lib.register_generator"
                ));
        if forbidden {
            return Err(EngineError::InvalidParams(format!(
                "command `{cmd_id}` is not allowed inside a batch or staged proposal"
            )));
        }
        if !allow_library
            && cmd_id == "doc.replace"
            && step_params.get("scope").and_then(Value::as_str) == Some("hierarchy")
        {
            return Err(EngineError::InvalidParams(
                "`doc.replace` with `scope: \"hierarchy\"` is not allowed in staged AI proposals"
                    .into(),
            ));
        }
        steps.push(BatchStep {
            id: cmd_id.to_owned(),
            params: step_params,
        });
    }
    Ok(steps)
}

fn parse_optional_string(params: &Value, key: &str) -> Result<Option<String>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a string"))),
    }
}

impl Session {
    /// Execute a validated slice of [`BatchStep`]s atomically, rolling back every
    /// field on mid-batch failure and recording one grouped undo step on success.
    pub(crate) fn execute_batch_steps(
        &mut self,
        label: String,
        history_command_id: &str,
        steps: &[BatchStep],
    ) -> Result<(Vec<Value>, DocumentDiff), EngineError> {
        if self.in_batch {
            return Err(EngineError::InvalidParams(
                "nested batch execution is not allowed".into(),
            ));
        }

        let prev_doc = self.document.clone();
        let prev_name = self.document_name.clone();
        let prev_sel = self.selection.clone();
        let prev_library = self.library.clone();
        let prev_unsaved_sheets = self.unsaved_sheets.clone();
        let prev_grid = self.grid_spacing;
        let prev_snap = self.snap_to_grid;
        let prev_rev = self.revision;
        let prev_doc_rev = self.document_revision;

        self.in_batch = true;
        let mut results = Vec::with_capacity(steps.len());
        let mut step_err: Option<(usize, &str, EngineError)> = None;

        for (step_idx, step) in steps.iter().enumerate() {
            match self.execute(&step.id, &step.params) {
                Ok(val) => results.push(val),
                Err(err) => {
                    step_err = Some((step_idx, step.id.as_str(), err));
                    break;
                }
            }
        }
        self.in_batch = false;

        if let Some((step_idx, cmd_id, err)) = step_err {
            self.document = prev_doc;
            self.document_name = prev_name;
            self.selection = prev_sel;
            self.library = prev_library;
            self.unsaved_sheets = prev_unsaved_sheets;
            self.grid_spacing = prev_grid;
            self.snap_to_grid = prev_snap;
            self.revision = prev_rev;
            self.document_revision = prev_doc_rev;
            return Err(EngineError::InvalidParams(format!(
                "batch aborted at step {step_idx} (`{cmd_id}`): {err}"
            )));
        }

        let diff = compute_document_diff(&prev_doc, &self.document);
        let catalog = command_catalog();
        let any_mutating = steps.iter().any(|step| {
            catalog
                .iter()
                .find(|m| m.id == step.id)
                .is_some_and(|m| m.mutates_document)
        });
        let mut library_deltas = std::collections::BTreeMap::new();
        let mut library_unsaved_before = std::collections::BTreeMap::new();
        for (name, after_sch) in self.library.schematics() {
            if let Some(before_sch) = prev_library.resolve_subcircuit(name)
                && before_sch != after_sch
            {
                library_deltas.insert(name.to_owned(), (before_sch.clone(), after_sch.clone()));
                library_unsaved_before.insert(name.to_owned(), prev_unsaved_sheets.contains(name));
            }
        }
        if self.document != prev_doc || !library_deltas.is_empty() || any_mutating {
            self.record_history_with_library_deltas(
                label,
                history_command_id,
                true,
                steps.len(),
                library_deltas,
                library_unsaved_before,
            );
        } else if self.selection != prev_sel {
            self.bump_revision();
        }

        Ok((results, diff))
    }

    /// Validate `steps` against the current session without keeping any mutations,
    /// returning the resulting [`DocumentDiff`].
    fn dry_run_batch_steps(&mut self, steps: &[BatchStep]) -> Result<DocumentDiff, EngineError> {
        if self.in_batch {
            return Err(EngineError::InvalidParams(
                "cannot stage a proposal inside an active batch".into(),
            ));
        }

        let prev_doc = self.document.clone();
        let prev_name = self.document_name.clone();
        let prev_sel = self.selection.clone();
        let prev_library = self.library.clone();
        let prev_unsaved_sheets = self.unsaved_sheets.clone();
        let prev_grid = self.grid_spacing;
        let prev_snap = self.snap_to_grid;
        let prev_rev = self.revision;
        let prev_doc_rev = self.document_revision;

        self.in_batch = true;
        let mut step_err: Option<(usize, &str, EngineError)> = None;
        for (step_idx, step) in steps.iter().enumerate() {
            if let Err(err) = self.execute(&step.id, &step.params) {
                step_err = Some((step_idx, step.id.as_str(), err));
                break;
            }
        }
        self.in_batch = false;

        let after_doc = self.document.clone();

        // Always restore the session so staging never mutates the live schematic.
        self.document = prev_doc.clone();
        self.document_name = prev_name;
        self.selection = prev_sel;
        self.library = prev_library;
        self.unsaved_sheets = prev_unsaved_sheets;
        self.grid_spacing = prev_grid;
        self.snap_to_grid = prev_snap;
        self.revision = prev_rev;
        self.document_revision = prev_doc_rev;

        if let Some((step_idx, cmd_id, err)) = step_err {
            return Err(EngineError::InvalidParams(format!(
                "proposal dry-run failed at step {step_idx} (`{cmd_id}`): {err}"
            )));
        }

        Ok(compute_document_diff(&prev_doc, &after_doc))
    }

    fn proposal_to_json(&self, proposal: &StagedProposal) -> Value {
        let stale = proposal.base_document_revision != self.document_revision
            || proposal.base_hier_path != self.hier_path();
        json!({
            "id": proposal.id,
            "label": proposal.label,
            "summary": proposal.summary,
            "source": proposal.source,
            "step_count": proposal.commands.len(),
            "base_document_revision": proposal.base_document_revision,
            "base_hier_path": proposal.base_hier_path,
            "stale": stale,
            "diff_summary": proposal.diff.summary(),
            "has_changes": !proposal.diff.is_empty(),
            "diff": proposal.diff,
            "commands": proposal.commands,
        })
    }

    /// Stage a validated proposal into `self.proposals` without mutating `self.document`.
    pub(crate) fn stage_proposal_from_steps(
        &mut self,
        label: String,
        summary: Option<String>,
        source: String,
        steps: Vec<BatchStep>,
    ) -> Result<Value, EngineError> {
        if self.proposals.len() >= MAX_STAGED_PROPOSALS {
            return Err(EngineError::InvalidParams(format!(
                "pending proposal queue full (max {MAX_STAGED_PROPOSALS}); approve or reject existing proposals first"
            )));
        }

        let diff = self.dry_run_batch_steps(&steps)?;
        let id = self.next_proposal_id;
        self.next_proposal_id = self.next_proposal_id.saturating_add(1);

        let proposal = StagedProposal {
            id,
            label,
            summary,
            source,
            base_document_revision: self.document_revision,
            base_hier_path: self.hier_path(),
            commands: steps,
            diff,
        };
        let payload = self.proposal_to_json(&proposal);
        self.proposals.push_back(proposal);
        // Bump UI revision (NOT document_revision) so sibling proposals stay fresh.
        self.bump_revision();

        Ok(json!({
            "staged": true,
            "proposal": payload,
            "pending_count": self.proposals.len(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_ai_config_get(&self) -> Value {
        json!({
            "review_before_apply": self.ai_review_before_apply,
            "pending_count": self.proposals.len(),
            "revision": self.revision(),
        })
    }

    pub(crate) fn cmd_ai_config_set(&mut self, params: &Value) -> Result<Value, EngineError> {
        let Some(raw) = params.get("review_before_apply") else {
            return Err(EngineError::InvalidParams(
                "missing boolean parameter `review_before_apply`".into(),
            ));
        };
        let enabled = raw.as_bool().ok_or_else(|| {
            EngineError::InvalidParams("`review_before_apply` must be a boolean".into())
        })?;
        self.ai_review_before_apply = enabled;
        self.bump_revision();
        Ok(json!({
            "review_before_apply": self.ai_review_before_apply,
            "pending_count": self.proposals.len(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_ai_proposal_stage(&mut self, params: &Value) -> Result<Value, EngineError> {
        let label =
            parse_optional_string(params, "label")?.unwrap_or_else(|| "AI proposal".to_owned());
        let summary = parse_optional_string(params, "summary")?;
        let source = parse_optional_string(params, "source")?.unwrap_or_else(|| "ai".to_owned());
        let steps = parse_batch_steps(params, false)?;
        self.stage_proposal_from_steps(label, summary, source, steps)
    }

    pub(crate) fn cmd_ai_proposal_list(&self) -> Value {
        let proposals: Vec<Value> = self
            .proposals
            .iter()
            .map(|p| self.proposal_to_json(p))
            .collect();
        json!({
            "review_before_apply": self.ai_review_before_apply,
            "pending_count": self.proposals.len(),
            "document_revision": self.document_revision,
            "hier_path": self.hier_path(),
            "proposals": proposals,
            "revision": self.revision(),
        })
    }

    pub(crate) fn cmd_ai_proposal_approve(&mut self, params: &Value) -> Result<Value, EngineError> {
        let id = params
            .get("id")
            .and_then(Value::as_u64)
            .ok_or_else(|| EngineError::InvalidParams("missing integer parameter `id`".into()))?;
        let force = parse_bool_param(params, "force", false)?;

        let pos = self
            .proposals
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| EngineError::InvalidParams(format!("proposal #{id} not found")))?;
        let proposal = self
            .proposals
            .get(pos)
            .cloned()
            .ok_or_else(|| EngineError::InvalidParams(format!("proposal #{id} not found")))?;

        let current_hier = self.hier_path();
        if proposal.base_hier_path != current_hier {
            return Err(EngineError::InvalidParams(format!(
                "proposal #{id} was staged on sheet `{}` but active sheet is `{current_hier}`",
                proposal.base_hier_path
            )));
        }
        if proposal.base_document_revision != self.document_revision && !force {
            return Err(EngineError::InvalidParams(format!(
                "proposal #{id} is stale (staged at doc rev {}, current is {}); re-stage or pass force: true",
                proposal.base_document_revision, self.document_revision
            )));
        }

        let (results, applied_diff) = self.execute_batch_steps(
            proposal.label.clone(),
            "ai.proposal.approve",
            &proposal.commands,
        )?;
        self.proposals.remove(pos);

        Ok(json!({
            "approved": true,
            "id": id,
            "label": proposal.label,
            "steps": proposal.commands.len(),
            "results": results,
            "diff_summary": applied_diff.summary(),
            "diff": applied_diff,
            "pending_count": self.proposals.len(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_ai_proposal_reject(&mut self, params: &Value) -> Result<Value, EngineError> {
        let reject_all = parse_bool_param(params, "all", false)?;
        if reject_all {
            let count = self.proposals.len();
            self.proposals.clear();
            if count > 0 {
                self.bump_revision();
            }
            return Ok(json!({
                "rejected": count,
                "pending_count": 0,
                "revision": self.revision(),
            }));
        }

        let id = params.get("id").and_then(Value::as_u64).ok_or_else(|| {
            EngineError::InvalidParams(
                "missing integer parameter `id` (or pass `all: true`)".into(),
            )
        })?;
        let pos = self
            .proposals
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| EngineError::InvalidParams(format!("proposal #{id} not found")))?;
        self.proposals.remove(pos);
        self.bump_revision();

        Ok(json!({
            "id": id,
            "rejected": 1,
            "pending_count": self.proposals.len(),
            "revision": self.revision(),
        }))
    }
}

#[cfg(test)]
mod tests;
