// SPDX-License-Identifier: GPL-3.0-or-later
//! Review-before-apply staging queue and `ai.*` commands (ADR 0007).
//!
//! Agent edits can be staged as a [`StagedProposal`] with dry-run validation and
//! a deterministic [`DocumentDiff`]. Approving a proposal applies every step
//! atomically as one grouped undo entry; rejecting discards it without touching
//! the document or history stack.

use serde::Serialize;
use serde_json::{Value, json};

use crate::diff::{DocumentDiff, compute_document_diff};
use crate::edit::MAX_BATCH_COMMANDS;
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

/// Return `true` if `source` identifies an AI / assistant / agent caller.
#[must_use]
pub(crate) fn is_ai_source(source: &str) -> bool {
    matches!(source, "ai" | "assistant" | "agent")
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
        let cmd_id = item.get("id").and_then(Value::as_str).ok_or_else(|| {
            EngineError::InvalidParams(format!("batch step {step_idx} missing `id`"))
        })?;
        let forbidden = matches!(
            cmd_id,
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
                | "sim.veriloga.compile"
                | "sim.xspice.compile"
                | "layout.load"
                | "layout.close"
        ) || cmd_id.starts_with("verify.")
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
        let step_params = item.get("params").cloned().unwrap_or(Value::Null);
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
        if self.document != prev_doc || any_mutating {
            self.record_history(label, history_command_id, true, steps.len());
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
mod tests {
    use super::*;

    fn register_res_symbol(s: &mut Session) -> Result<(), EngineError> {
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/res.sym",
                "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
            }),
        )?;
        Ok(())
    }

    #[test]
    fn stage_list_approve_and_single_undo_round_trip() -> Result<(), EngineError> {
        let mut s = Session::new();
        register_res_symbol(&mut s)?;

        // Default config has review_before_apply enabled.
        let cfg = s.execute("ai.config.get", &Value::Null)?;
        assert_eq!(cfg["review_before_apply"], json!(true));
        assert!(!s.is_enabled("ai.proposal.approve"));
        assert!(!s.is_enabled("ai.proposal.reject"));

        let doc_rev_before = s.document_revision();
        let hist_len_before = s.history().len();

        // Stage a 2-step edit: schematic must remain completely untouched until approved.
        let staged = s.execute(
            "ai.proposal.stage",
            &json!({
                "label": "Add input resistor",
                "summary": "Places R1 (10k) and connects VIN wire",
                "commands": [
                    { "id": "sch.instance.place", "params": { "symbol": "devices/res.sym", "pos": [80.0, 0.0], "props": { "value": "10k" } } },
                    { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [80.0, 0.0], "lab": "VIN" } }
                ]
            }),
        )?;
        assert_eq!(staged["staged"], json!(true));
        assert_eq!(staged["proposal"]["id"], json!(1));
        assert_eq!(staged["proposal"]["stale"], json!(false));
        assert_eq!(
            staged["proposal"]["diff_summary"],
            json!("+1 instance, +1 wire")
        );
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
        assert_eq!(s.document_revision(), doc_rev_before);
        assert_eq!(s.history().len(), hist_len_before);
        assert!(s.is_enabled("ai.proposal.approve"));
        assert!(s.is_enabled("ai.proposal.reject"));

        // Staging a second proposal does NOT mark proposal #1 stale.
        let staged2 = s.execute(
            "ai.proposal.stage",
            &json!({
                "label": "Add ground wire",
                "commands": [
                    { "id": "sch.wire.add", "params": { "a": [0.0, 40.0], "b": [80.0, 40.0], "lab": "0" } }
                ]
            }),
        )?;
        assert_eq!(staged2["proposal"]["id"], json!(2));

        let listed = s.execute("ai.proposal.list", &Value::Null)?;
        assert_eq!(listed["pending_count"], json!(2));
        assert_eq!(listed["proposals"][0]["stale"], json!(false));
        assert_eq!(listed["proposals"][1]["stale"], json!(false));

        // Approve proposal #1: applies atomically as one grouped undo step.
        let approved = s.execute("ai.proposal.approve", &json!({ "id": 1 }))?;
        assert_eq!(approved["approved"], json!(true));
        assert_eq!(approved["steps"], json!(2));
        assert_eq!(approved["pending_count"], json!(1));
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances.len()),
            Some(1)
        );
        assert_eq!(s.history().len(), hist_len_before + 1);

        // History records one grouped step attributed to ai.proposal.approve.
        let hist = s.execute("edit.history.list", &Value::Null)?;
        assert_eq!(hist["entries"][1]["is_group"], json!(true));
        assert_eq!(hist["entries"][1]["step_count"], json!(2));
        assert_eq!(
            hist["entries"][1]["command_id"],
            json!("ai.proposal.approve")
        );

        // Proposal #2 is now marked stale because document_revision advanced.
        let listed_after = s.execute("ai.proposal.list", &Value::Null)?;
        assert_eq!(listed_after["proposals"][0]["id"], json!(2));
        assert_eq!(listed_after["proposals"][0]["stale"], json!(true));

        // Approving stale proposal #2 without force fails safely; force: true applies it.
        assert!(matches!(
            s.execute("ai.proposal.approve", &json!({ "id": 2 })),
            Err(EngineError::InvalidParams(_))
        ));
        let forced = s.execute("ai.proposal.approve", &json!({ "id": 2, "force": true }))?;
        assert_eq!(forced["approved"], json!(true));
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(2));

        // Two undos revert both approved proposals cleanly.
        s.execute("edit.undo", &Value::Null)?;
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
        s.execute("edit.undo", &Value::Null)?;
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances.len()),
            Some(0)
        );
        Ok(())
    }

    #[test]
    fn edit_batch_with_ai_source_respects_review_before_apply_toggle() -> Result<(), EngineError> {
        let mut s = Session::new();

        // With review_before_apply = true (default), source="ai" stages instead of applying.
        let res = s.execute(
            "edit.batch",
            &json!({
                "label": "Agent wire",
                "source": "ai",
                "commands": [
                    { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0] } }
                ]
            }),
        )?;
        assert_eq!(res["staged"], json!(true));
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
        assert_eq!(s.proposals().len(), 1);

        // Reject removes it cleanly without mutating history.
        let rej = s.execute("ai.proposal.reject", &json!({ "id": 1 }))?;
        assert_eq!(rej["rejected"], json!(1));
        assert_eq!(s.proposals().len(), 0);

        // Turn review_before_apply off: source="ai" now applies immediately as 1 grouped step.
        let cfg = s.execute("ai.config.set", &json!({ "review_before_apply": false }))?;
        assert_eq!(cfg["review_before_apply"], json!(false));

        let applied = s.execute(
            "edit.batch",
            &json!({
                "label": "Direct agent wire",
                "source": "ai",
                "commands": [
                    { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0] } }
                ]
            }),
        )?;
        assert_eq!(applied["steps"], json!(1));
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
        assert!(s.proposals().is_empty());
        Ok(())
    }

    #[test]
    fn dry_run_failure_leaves_session_clean_and_queue_cap_is_enforced() -> Result<(), EngineError> {
        let mut s = Session::new();
        let rev_before = s.revision();

        // Failing step inside proposal dry-run rolls back completely and does not enqueue.
        let bad = s.execute(
            "ai.proposal.stage",
            &json!({
                "label": "Broken batch",
                "commands": [
                    { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0] } },
                    { "id": "sch.wire.add", "params": { "a": [10.0, 10.0], "b": [10.0, 10.0] } }
                ]
            }),
        );
        assert!(matches!(bad, Err(EngineError::InvalidParams(_))));
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
        assert!(s.proposals().is_empty());
        assert_eq!(s.revision(), rev_before);

        // Forbidden nested AI command inside proposal is rejected.
        let forbidden = s.execute(
            "ai.proposal.stage",
            &json!({
                "commands": [
                    { "id": "ai.config.set", "params": { "review_before_apply": false } }
                ]
            }),
        );
        assert!(matches!(forbidden, Err(EngineError::InvalidParams(_))));

        // Fill queue to MAX_STAGED_PROPOSALS and verify overflow is rejected cleanly.
        for _ in 0..MAX_STAGED_PROPOSALS {
            s.execute(
                "ai.proposal.stage",
                &json!({
                    "commands": [
                        { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [20.0, 0.0] } }
                    ]
                }),
            )?;
        }
        assert!(matches!(
            s.execute(
                "ai.proposal.stage",
                &json!({
                    "commands": [
                        { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [20.0, 0.0] } }
                    ]
                }),
            ),
            Err(EngineError::InvalidParams(_))
        ));

        // Reject all clears queue cleanly.
        let cleared = s.execute("ai.proposal.reject", &json!({ "all": true }))?;
        assert_eq!(cleared["rejected"], json!(MAX_STAGED_PROPOSALS));
        assert!(s.proposals().is_empty());
        Ok(())
    }

    #[test]
    fn doc_load_clears_pending_proposals() -> Result<(), EngineError> {
        let mut s = Session::new();
        s.execute(
            "ai.proposal.stage",
            &json!({
                "commands": [
                    { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0] } }
                ]
            }),
        )?;
        assert_eq!(s.proposals().len(), 1);
        s.execute(
            "doc.load",
            &json!({ "name": "fresh.sch", "text": "v {xschem version=3.4.8}\n" }),
        )?;
        assert!(s.proposals().is_empty());
        Ok(())
    }

    #[test]
    fn rejects_cross_sheet_approval_even_with_force() -> Result<(), EngineError> {
        let mut s = Session::new();
        s.execute(
            "lib.register_symbol",
            &json!({ "name": "sub.sym", "text": "v {xschem version=3.4.8}\nK {type=subcircuit}\n" }),
        )?;
        s.execute(
            "lib.register_schematic",
            &json!({ "name": "sub.sch", "text": "v {xschem version=3.4.8}\n" }),
        )?;
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": "sub.sym", "pos": [0.0, 0.0], "props": { "name": "X1" } }),
        )?;
        s.execute(
            "ai.proposal.stage",
            &json!({
                "commands": [
                    { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0] } }
                ]
            }),
        )?;
        s.execute("hier.descend", &json!({ "instance": "X1" }))?;
        assert!(matches!(
            s.execute("ai.proposal.approve", &json!({ "id": 1, "force": true })),
            Err(EngineError::InvalidParams(_))
        ));
        Ok(())
    }
}
