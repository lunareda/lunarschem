// SPDX-License-Identifier: GPL-3.0-or-later
//! What an AI assistant may do, wherever its call comes from: a tool call, a batch, a proposal or a script.
//! The built-in assistant and the MCP server's assistant mode both use these rules.
//!
//! An edit waits for the user's yes, so an assistant may ask for any. Of the other commands it gets those
//! in [`OTHERS`]: a command that is new or was forgotten stays with the user.

use serde_json::Value;

use crate::layout::edit::replaces_layout;
use crate::registry::command_catalog;
use crate::review::normalize_batch_item;
use crate::simulation::hdl_sources::{assistant_may_use, assistant_refusal as hdl_refusal};

/// Commands that edit nothing, or only what is shown, and that an assistant may use. The digital ones are
/// in `hdl_sources`, and those of the layout are all free but for the ones that replace it.
const OTHERS: &[&str] = &[
    "ai.config.get",
    "ai.proposal.list",
    "ai.proposal.stage",
    "app.update.check",
    "app.update.status",
    "cmd.list",
    "doc.export",
    "doc.export_xschem",
    "doc.find",
    "doc.grid.set",
    "doc.instances",
    "doc.referenced_symbols",
    "doc.sheets.unsaved",
    "doc.subcircuit_refs",
    "edit.copy",
    "edit.history.bookmark",
    "edit.history.diff",
    "edit.history.export",
    "edit.history.list",
    "erc.run",
    "hier.ascend",
    "hier.descend",
    "hier.navigate",
    "lib.inspect",
    "lib.list",
    "lib.search",
    "model.fetch.list",
    "model.fetch.request",
    "model.fetch.status",
    "model.inspect",
    "model.list",
    "model.sources.list",
    "model.validate",
    "model.validate.judge",
    "net.highlight.add",
    "net.highlight.boundary",
    "net.highlight.clear",
    "net.highlight.list",
    "net.highlight.remove",
    "net.inspect",
    "net.list",
    "netlist.spice",
    "netlist.verilog",
    "netlist.vhdl",
    "project.config.get",
    "sch.wire.count",
    "sel.all",
    "sel.box",
    "sel.clear",
    "sel.get",
    "sel.set",
    "sim.behavioral.presets",
    "sim.behavioral.validate",
    "sim.clear",
    "sim.config.get",
    "sim.config.set",
    "sim.corners.list",
    "sim.corners.prepare",
    "sim.corners.run",
    "sim.corners.set",
    "sim.layouts.list",
    "sim.load_raw",
    "sim.measure",
    "sim.op.summary",
    "sim.plot.render",
    "sim.prepare",
    "sim.run",
    "sim.sample",
    "sim.signals",
    "sim.veriloga.inspect",
    "sym.generate_from_schematic",
    "tools.status",
    "ui.layout.reset",
    "view.compact_helpers",
    "view.render",
    "wave.load",
    "workspace.check",
    "workspace.info",
    "workspace.settings",
];

/// Edits that decide about other edits, or replace the whole document.
const EDITS_FOR_THE_USER: &[&str] = &[
    "ai.proposal.approve",
    "doc.load",
    "doc.new",
    "edit.undo",
    "edit.redo",
    "edit.history.goto",
    "edit.history.restore",
    "edit.history.restore_branch",
];

/// Parameters that name files or folders of this computer.
const FILE_PARAMS: [&str; 11] = [
    "path",
    "archive_path",
    "allow_paths",
    "allowed_dirs",
    "search_dirs",
    "base_dir",
    "working_dir",
    "project_dir",
    "layouts",
    "cache_dir",
    "osdi_path",
];

/// Whether an assistant may use `command_id` at all. An edit is then staged for review.
#[must_use]
pub fn is_assistant_allowed_command(command_id: &str) -> bool {
    if command_id.starts_with("hdl.") {
        return assistant_may_use(command_id);
    }
    if command_id.starts_with("layout.") {
        return !replaces_layout(command_id);
    }
    if command_edits(command_id) {
        return !EDITS_FOR_THE_USER.contains(&command_id);
    }
    OTHERS.contains(&command_id)
}

/// Whether command `command_id` edits the document or the open layout, so that an assistant's use of it is
/// staged for review.
#[must_use]
pub fn command_edits(command_id: &str) -> bool {
    let mut catalog = command_catalog().into_iter();
    catalog.any(|m| m.id == command_id && m.edits())
}

/// Why an assistant may not run `command_id` with `params`, if it may not.
pub(crate) fn assistant_refusal(command_id: &str, params: &Value) -> Option<String> {
    if !is_assistant_allowed_command(command_id) {
        return Some(format!(
            "`{command_id}` is kept for the user; an assistant may not run it"
        ));
    }
    assistant_param_refusal(command_id, params)
}

/// Why an agent may not pass these parameters to a command it may call, if it
/// may not. It gets no files of this computer: it names a finished download
/// (`download`) or gives text it wrote itself instead.
#[must_use]
pub fn assistant_param_refusal(command_id: &str, params: &Value) -> Option<String> {
    // A cell of a library is named by the library; anything with an ending is a file on this computer.
    let from = params.get("from").and_then(Value::as_str);
    if command_id == "layout.instance.add" && from.is_some_and(|from| from.contains(['.', '\\'])) {
        return Some(
            "an AI assistant can place cells of the layout and of the PDK's libraries, not of files on disk"
                .to_owned(),
        );
    }
    if let Some(why) = hdl_refusal(command_id, params) {
        return Some(why);
    }
    if matches!(
        command_id,
        "layout.batch" | "edit.batch" | "ai.proposal.stage"
    ) {
        let key = if command_id == "layout.batch" {
            "steps"
        } else {
            "commands"
        };
        let steps = params.get(key).or_else(|| params.get("commands"));
        let steps = steps.and_then(Value::as_array);
        return steps.into_iter().flatten().find_map(|step| {
            let (id, params) = normalize_batch_item(0, step).ok()?;
            assistant_refusal(&id, &params)
        });
    }
    let is_given = |key: &str| params.get(key).is_some_and(|value| !value.is_null());
    if command_id == "sym.generate_from_schematic"
        && params.get("register").and_then(Value::as_bool) == Some(true)
    {
        return Some(
            "an AI assistant cannot put a symbol into the library (`register`): give the user its text"
                .to_owned(),
        );
    }
    if command_id == "doc.replace"
        && params.get("scope").and_then(Value::as_str) == Some("hierarchy")
    {
        return Some(
            "`doc.replace` with `scope: \"hierarchy\"` is not allowed in staged AI proposals"
                .to_owned(),
        );
    }
    // Elsewhere `path` is a shape, or a place in the hierarchy.
    let reads_files = ["model.", "sim.", "wave.", "sym.", "workspace."];
    if !reads_files
        .iter()
        .any(|start| command_id.starts_with(start))
    {
        return None;
    }
    let named = FILE_PARAMS.into_iter().find(|key| is_given(key))?;
    let instead = if command_id.starts_with("model.") {
        "; ask for the file with model.fetch.request and pass `download`"
    } else {
        ""
    };
    Some(format!(
        "`{command_id}` cannot use files on disk for an AI assistant (`{named}`){instead}"
    ))
}

/// Return `true` if `source` identifies an AI / assistant / agent caller.
#[must_use]
pub(crate) fn is_ai_source(source: &str) -> bool {
    matches!(source, "ai" | "assistant" | "agent")
}

/// Commands that cannot be a step of a batch, a proposal or a script: they leave the document, decide
/// about its history or its review, change settings, or work with files and programs. Undoing the step
/// would not undo them.
pub(crate) fn is_no_step(command_id: &str) -> bool {
    let groups = ["ai.", "app.", "hier.", "verify."];
    matches!(
        command_id,
        "edit.batch"
            | "script.eval"
            | "sim.veriloga.compile"
            | "sim.xspice.compile"
            | "doc.sheets.mark_saved"
            | "workspace.load"
            | "workspace.close"
            | "workspace.trust_tools"
            | "project.config.load_toml"
            | "project.config.load_xschemrc"
            | "project.migrate_xschemrc"
            | "edit.history.clear"
            | "edit.history.import"
    ) || EDITS_FOR_THE_USER.contains(&command_id)
        || groups.iter().any(|group| command_id.starts_with(group))
        || (command_id.starts_with("model.") && command_id != "model.list")
        || (command_id.starts_with("hdl.")
            && command_id != "hdl.sim.status"
            && !crate::simulation::hdl_sources::edits_sources(command_id))
        || replaces_layout(command_id)
}
