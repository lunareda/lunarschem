// SPDX-License-Identifier: GPL-3.0-or-later
//! Review-before-apply staging queue and `ai.*` commands (ADR 0007).
//!
//! Agent edits can be staged as a [`StagedProposal`] with dry-run validation and
//! a deterministic [`DocumentDiff`]. Approving a proposal applies every step
//! atomically as one grouped undo entry; rejecting discards it without touching
//! the document or history stack.

use std::collections::{BTreeMap, BTreeSet};

use lunarschem_core::{Document, MemoryLibrary, Schematic, Symbol};
use serde::Serialize;
use serde_json::{Value, json};

use crate::assistant::{assistant_refusal, is_no_step};
use crate::diff::{DocumentDiff, compute_document_diff};
use crate::edit::MAX_BATCH_COMMANDS;
use crate::history::LibraryDelta;
use crate::layout::edit::{LayoutBefore, LayoutMatch, LayoutProposal, edits_layout};
use crate::registry::command_catalog;
use crate::selection::SelectionSet;
use crate::simulation::hdl_sources::{LentSources, SourceChange, edits_sources};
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
    /// What it does to the open layout, when it changes one.
    pub layout: Option<LayoutProposal>,
    /// What it does to Verilog and VHDL sources.
    pub sources: Vec<SourceChange>,
}

impl StagedProposal {
    /// What it changes, in one line.
    #[must_use]
    pub fn change_summary(&self) -> String {
        let mut parts: Vec<String> = self.sources.iter().map(SourceChange::summary).collect();
        parts.extend(self.layout.as_ref().map(LayoutProposal::summary));
        if parts.is_empty() || !self.diff.is_empty() {
            parts.insert(0, self.diff.summary());
        }
        parts.join(". ")
    }

    /// Whether it is about sources only, so that the schematic may be changed or left meanwhile.
    #[must_use]
    pub fn only_sources(&self) -> bool {
        self.commands.iter().all(|step| edits_sources(&step.id))
    }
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
pub(crate) fn normalize_batch_item(
    step_idx: usize,
    item: &Value,
) -> Result<(String, Value), EngineError> {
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

/// Validate and parse the `commands` array shared by `edit.batch` and `ai.proposal.stage`. `by_ai` is for
/// steps that an assistant chose.
pub(crate) fn parse_batch_steps(
    params: &Value,
    by_ai: bool,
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
        let refused = if is_no_step(cmd_id) {
            Some(format!(
                "command `{cmd_id}` is not allowed inside a batch or staged proposal"
            ))
        } else if by_ai {
            assistant_refusal(cmd_id, &step_params)
        } else {
            None
        };
        if let Some(why) = refused {
            return Err(EngineError::InvalidParams(why));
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

/// Everything that the steps of a batch, a dry run or a script can change, as it was before them.
pub(crate) struct Before {
    pub(crate) document: Document,
    document_name: Option<String>,
    pub(crate) selection: SelectionSet,
    pub(crate) library: MemoryLibrary,
    pub(crate) unsaved_sheets: BTreeSet<String>,
    grid_spacing: f64,
    snap_to_grid: bool,
    revision: u64,
    document_revision: u64,
    pub(crate) layout: Option<LayoutBefore>,
    pub(crate) sources: LentSources,
}

impl Session {
    /// The session as it is before the commands `ids`.
    pub(crate) fn before<'a>(&self, ids: impl Iterator<Item = &'a str>) -> Before {
        Before {
            document: self.document.clone(),
            document_name: self.document_name.clone(),
            selection: self.selection.clone(),
            library: self.library.clone(),
            unsaved_sheets: self.unsaved_sheets.clone(),
            grid_spacing: self.grid_spacing,
            snap_to_grid: self.snap_to_grid,
            revision: self.revision,
            document_revision: self.document_revision,
            layout: self.layout_before(ids),
            sources: self.lent_sources.clone(),
        }
    }

    /// Put everything back as it was.
    pub(crate) fn go_back_to(&mut self, before: Before) {
        self.document = before.document;
        self.document_name = before.document_name;
        self.selection = before.selection;
        self.library = before.library;
        self.unsaved_sheets = before.unsaved_sheets;
        self.grid_spacing = before.grid_spacing;
        self.snap_to_grid = before.snap_to_grid;
        self.revision = before.revision;
        self.document_revision = before.document_revision;
        self.restore_layout(before.layout);
        self.lent_sources = before.sources;
    }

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

        let before = self.before(steps.iter().map(|s| s.id.as_str()));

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
            self.go_back_to(before);
            return Err(EngineError::InvalidParams(format!(
                "batch aborted at step {step_idx} (`{cmd_id}`): {err}"
            )));
        }

        // A layout has a history of its own, so an edit of both is one step in each.
        self.join_layout_steps(before.layout.as_ref(), &label);
        let diff = compute_document_diff(&before.document, &self.document);
        let catalog = command_catalog();
        let any_mutating = steps.iter().any(|step| {
            catalog
                .iter()
                .find(|m| m.id == step.id)
                .is_some_and(|m| m.mutates_document)
        });
        let library_deltas = self.library_deltas_since(&before);
        if self.document != before.document || !library_deltas.is_empty() || any_mutating {
            self.record_history_with_library_deltas(
                label,
                history_command_id,
                true,
                steps.len(),
                library_deltas,
            );
        } else if self.selection != before.selection {
            self.bump_revision();
        }

        Ok((results, diff))
    }

    /// The sheets and symbols that changed, those a step made, and those it took away: what a step only
    /// loaded from a file is not an edit.
    pub(crate) fn library_deltas_since(&self, before: &Before) -> BTreeMap<String, LibraryDelta> {
        let unsaved = &before.unsaved_sheets;
        let old_sheets: BTreeMap<&str, &Schematic> = before.library.schematics().collect();
        let old_symbols: BTreeMap<&str, &Symbol> = before.library.symbols().collect();
        let is_new = |key: &str| self.unsaved_sheets.contains(key) && !unsaved.contains(key);
        let mut deltas = BTreeMap::new();
        let mut add = |key: &str, before: Option<Document>, after: Option<Document>| {
            let delta = LibraryDelta {
                before,
                after,
                was_unsaved: unsaved.contains(key),
            };
            deltas.insert(key.to_owned(), delta);
        };
        for (key, sheet) in self.library.schematics() {
            let before = old_sheets.get(key).copied();
            if before.map_or_else(|| is_new(key), |before| before != sheet) {
                let before = before.cloned().map(Document::Schematic);
                add(key, before, Some(Document::Schematic(sheet.clone())));
            }
        }
        for (key, symbol) in self.library.symbols() {
            let before = old_symbols.get(key).copied();
            let edited = |old: &Symbol| old != symbol && self.unsaved_sheets.contains(key);
            if before.map_or_else(|| is_new(key), edited) {
                let before = before.cloned().map(Document::Symbol);
                add(key, before, Some(Document::Symbol(symbol.clone())));
            }
        }
        let sheets: BTreeSet<&str> = self.library.schematics().map(|(key, _)| key).collect();
        for (key, sheet) in old_sheets {
            if !sheets.contains(key) {
                add(key, Some(Document::Schematic(sheet.clone())), None);
            }
        }
        let symbols: BTreeSet<&str> = self.library.symbols().map(|(key, _)| key).collect();
        for (key, symbol) in old_symbols {
            if !symbols.contains(key) {
                add(key, Some(Document::Symbol(symbol.clone())), None);
            }
        }
        deltas
    }

    /// Validate `steps` against the current session without keeping any mutations,
    /// returning the resulting [`DocumentDiff`] and what changes in the layout.
    fn dry_run_batch_steps(
        &mut self,
        steps: &[BatchStep],
    ) -> Result<(DocumentDiff, Option<LayoutProposal>, Vec<SourceChange>), EngineError> {
        if self.in_batch {
            return Err(EngineError::InvalidParams(
                "cannot stage a proposal inside an active batch".into(),
            ));
        }

        let edits_layout = steps.iter().any(|s| edits_layout(&s.id));
        let before = self.before(steps.iter().map(|s| s.id.as_str()));

        self.in_batch = true;
        let mut step_err: Option<(usize, &str, EngineError)> = None;
        for (step_idx, step) in steps.iter().enumerate() {
            if let Err(err) = self.execute(&step.id, &step.params) {
                step_err = Some((step_idx, step.id.as_str(), err));
                break;
            }
        }
        self.in_batch = false;

        let diff = compute_document_diff(&before.document, &self.document);
        let layout = self
            .layout_proposal(before.layout.as_ref())
            .filter(|_| edits_layout);
        let sources = self.lent_sources.changes_since(&before.sources);

        // Always restore the session so staging never mutates the live schematic.
        self.go_back_to(before);

        if let Some((step_idx, cmd_id, err)) = step_err {
            return Err(EngineError::InvalidParams(format!(
                "proposal dry-run failed at step {step_idx} (`{cmd_id}`): {err}"
            )));
        }

        Ok((diff, layout, sources))
    }

    /// Whether the sources a proposal changes are as they were when that was made.
    #[must_use]
    pub fn sources_as_staged(&self, proposal: &StagedProposal) -> bool {
        let mut changes = proposal.sources.iter();
        changes.all(|change| self.lent_sources.fits(change))
    }

    /// Whether the layout a proposal changes is as it was when that was made.
    #[must_use]
    pub fn layout_state(&self, proposal: &StagedProposal) -> LayoutMatch {
        let layout = proposal.layout.as_ref();
        layout.map_or(LayoutMatch::Same, |l| self.layout_match(l))
    }

    fn proposal_to_json(&self, proposal: &StagedProposal) -> Value {
        let moved_on = proposal.base_document_revision != self.document_revision
            || proposal.base_hier_path != self.hier_path();
        let stale = (moved_on && !proposal.only_sources())
            || self.layout_state(proposal) != LayoutMatch::Same
            || !self.sources_as_staged(proposal);
        json!({
            "id": proposal.id,
            "label": proposal.label,
            "summary": proposal.summary,
            "source": proposal.source,
            "step_count": proposal.commands.len(),
            "base_document_revision": proposal.base_document_revision,
            "base_hier_path": proposal.base_hier_path,
            "stale": stale,
            "diff_summary": proposal.change_summary(),
            "has_changes": !proposal.diff.is_empty()
                || proposal.layout.as_ref().is_some_and(|l| !l.changes.is_empty())
                || !proposal.sources.is_empty(),
            "diff": proposal.diff,
            "layout": proposal.layout,
            "sources": proposal.sources,
            "commands": proposal.commands,
        })
    }

    /// Stage a validated proposal into `self.proposals` without mutating `self.document`.
    pub(crate) fn stage_proposal_from_steps(
        &mut self,
        label: String,
        summary: Option<String>,
        source: String,
        mut steps: Vec<BatchStep>,
    ) -> Result<Value, EngineError> {
        if self.proposals.len() >= MAX_STAGED_PROPOSALS {
            return Err(EngineError::InvalidParams(format!(
                "pending proposal queue full (max {MAX_STAGED_PROPOSALS}); approve or reject existing proposals first"
            )));
        }

        if steps.iter().any(|s| edits_layout(&s.id)) {
            // The user can open another cell or select something else before saying yes.
            steps.splice(..0, self.layout_set_up());
        }
        let (diff, layout, sources) = self.dry_run_batch_steps(&steps)?;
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
            layout,
            sources,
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
        let steps = parse_batch_steps(params, true)?;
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
        let only_sources = proposal.only_sources();
        if proposal.base_hier_path != current_hier && !only_sources {
            return Err(EngineError::InvalidParams(format!(
                "proposal #{id} was staged on sheet `{}` but active sheet is `{current_hier}`",
                proposal.base_hier_path
            )));
        }
        if !self.sources_as_staged(&proposal) && !force {
            return Err(EngineError::InvalidParams(format!(
                "proposal #{id} is stale: a source was changed since; re-stage or pass force: true"
            )));
        }
        if proposal.base_document_revision != self.document_revision && !force && !only_sources {
            return Err(EngineError::InvalidParams(format!(
                "proposal #{id} is stale (staged at doc rev {}, current is {}); re-stage or pass force: true",
                proposal.base_document_revision, self.document_revision
            )));
        }

        match (self.layout_state(&proposal), &proposal.layout) {
            (LayoutMatch::Other, Some(layout)) => {
                return Err(EngineError::InvalidParams(format!(
                    "proposal #{id} changes the layout `{}`, which is not the open one",
                    layout.name
                )));
            }
            (LayoutMatch::Changed, Some(_)) if !force => {
                return Err(EngineError::InvalidParams(format!(
                    "proposal #{id} is stale: the layout was changed since; re-stage or pass force: true"
                )));
            }
            _ => {}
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
            "layout": proposal.layout,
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
