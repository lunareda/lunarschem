// SPDX-License-Identifier: GPL-3.0-or-later
//! Property editing (`sch.prop.*`), multi-object selection edits (`edit.delete`,
//! `edit.move`), atomic grouped batches (`edit.batch`), and document export/grid
//! commands (`doc.export`, `doc.grid.set`).

use ferroschem_core::{Document, Point, Properties};
use serde_json::{Value, json};

use crate::registry::command_catalog;
use crate::{EngineError, Session, parse_bool_param, parse_required_f64_param};

/// Maximum number of sub-commands allowed in a single `edit.batch` invocation.
pub const MAX_BATCH_COMMANDS: usize = 1_000;

#[derive(Debug, Clone, Copy)]
enum PropTarget {
    Wire(usize),
    Instance(usize),
    Pin(usize),
    Document,
}

impl Session {
    fn resolve_prop_target(&self, params: &Value) -> Result<PropTarget, EngineError> {
        let Some(raw_target) = params.get("target").filter(|v| !v.is_null()) else {
            if self.selection.len() != 1 {
                return Err(EngineError::InvalidParams(
                    "missing `target` (or select exactly one object)".into(),
                ));
            }
            if let Some(&idx) = self.selection.wires.first() {
                return Ok(PropTarget::Wire(idx));
            }
            if let Some(&idx) = self.selection.instances.first() {
                return Ok(PropTarget::Instance(idx));
            }
            if let Some(&idx) = self.selection.pins.first() {
                return Ok(PropTarget::Pin(idx));
            }
            return Err(EngineError::InvalidParams(
                "missing `target` (or select exactly one object)".into(),
            ));
        };

        let obj = raw_target
            .as_object()
            .ok_or_else(|| EngineError::InvalidParams("`target` must be an object".into()))?;
        let kind = obj
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string `target.kind`".into()))?;

        match kind {
            "document" => Ok(PropTarget::Document),
            "wire" | "instance" | "pin" => {
                let idx_u64 = obj.get("index").and_then(Value::as_u64).ok_or_else(|| {
                    EngineError::InvalidParams("missing non-negative `target.index`".into())
                })?;
                let idx = usize::try_from(idx_u64)
                    .map_err(|_| EngineError::InvalidParams("`target.index` overflow".into()))?;
                match (kind, &self.document) {
                    ("wire", Document::Schematic(sch)) if idx < sch.wires.len() => {
                        Ok(PropTarget::Wire(idx))
                    }
                    ("instance", Document::Schematic(sch)) if idx < sch.instances.len() => {
                        Ok(PropTarget::Instance(idx))
                    }
                    ("pin", Document::Symbol(sym)) if idx < sym.pins.len() => {
                        Ok(PropTarget::Pin(idx))
                    }
                    _ => Err(EngineError::InvalidParams(format!(
                        "`target` ({kind} #{idx}) is out of bounds or invalid for active document"
                    ))),
                }
            }
            other => Err(EngineError::InvalidParams(format!(
                "unknown target kind `{other}` (expected wire, instance, pin, or document)"
            ))),
        }
    }

    fn props_mut_for_target(&mut self, target: PropTarget) -> Result<&mut Properties, EngineError> {
        match (target, &mut self.document) {
            (PropTarget::Wire(idx), Document::Schematic(sch)) => sch
                .wires
                .get_mut(idx)
                .map(|w| &mut w.props)
                .ok_or_else(|| EngineError::InvalidParams("wire target out of bounds".into())),
            (PropTarget::Instance(idx), Document::Schematic(sch)) => sch
                .instances
                .get_mut(idx)
                .map(|i| &mut i.props)
                .ok_or_else(|| EngineError::InvalidParams("instance target out of bounds".into())),
            (PropTarget::Pin(idx), Document::Symbol(sym)) => sym
                .pins
                .get_mut(idx)
                .map(|p| &mut p.props)
                .ok_or_else(|| EngineError::InvalidParams("pin target out of bounds".into())),
            (PropTarget::Document, Document::Schematic(sch)) => Ok(&mut sch.props),
            (PropTarget::Document, Document::Symbol(sym)) => Ok(&mut sym.props),
            _ => Err(EngineError::InvalidParams(
                "target kind is incompatible with active document".into(),
            )),
        }
    }

    pub(crate) fn cmd_sch_prop_set(&mut self, params: &Value) -> Result<Value, EngineError> {
        let key = params
            .get("key")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing non-empty string parameter `key`".into())
            })?
            .to_owned();
        let value = params
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `value`".into()))?
            .to_owned();
        let target = self.resolve_prop_target(params)?;

        self.props_mut_for_target(target)?.set(&key, &value);
        self.commit_edit(format!("Set {key}"), "sch.prop.set", false, 1);

        Ok(json!({
            "key": key,
            "value": value,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sch_prop_remove(&mut self, params: &Value) -> Result<Value, EngineError> {
        let key = params
            .get("key")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing non-empty string parameter `key`".into())
            })?
            .to_owned();
        let target = self.resolve_prop_target(params)?;

        let previous = self
            .props_mut_for_target(target)?
            .remove(&key)
            .ok_or_else(|| {
                EngineError::InvalidParams(format!("property `{key}` not found on target"))
            })?;
        self.commit_edit(format!("Remove {key}"), "sch.prop.remove", false, 1);

        Ok(json!({
            "key": key,
            "previous": previous,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_edit_delete(&mut self) -> Result<Value, EngineError> {
        if self.document.as_schematic().is_none() {
            return Err(EngineError::InvalidParams(
                "active document is not a schematic".into(),
            ));
        }
        if self.selection.wires.is_empty() && self.selection.instances.is_empty() {
            return Err(EngineError::InvalidParams(
                "nothing selected to delete".into(),
            ));
        }

        let wires_to_del: Vec<usize> = self.selection.wires.iter().copied().rev().collect();
        let insts_to_del: Vec<usize> = self.selection.instances.iter().copied().rev().collect();

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        for &idx in &wires_to_del {
            if idx < sch_mut.wires.len() {
                sch_mut.wires.remove(idx);
            }
        }
        for &idx in &insts_to_del {
            if idx < sch_mut.instances.len() {
                sch_mut.instances.remove(idx);
            }
        }

        self.selection.clear();
        self.commit_edit("Delete selection", "edit.delete", false, 1);

        Ok(json!({
            "deleted_wires": wires_to_del.len(),
            "deleted_instances": insts_to_del.len(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_edit_move(&mut self, params: &Value) -> Result<Value, EngineError> {
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        if self.selection.wires.is_empty() && self.selection.instances.is_empty() {
            return Err(EngineError::InvalidParams(
                "nothing selected to move".into(),
            ));
        }

        let dx = parse_required_f64_param(params, "dx")?;
        let dy = parse_required_f64_param(params, "dy")?;
        let snap = parse_bool_param(params, "snap", false)?;

        let mut wire_updates = Vec::with_capacity(self.selection.wires.len());
        for &idx in &self.selection.wires {
            let w = sch
                .wires
                .get(idx)
                .ok_or_else(|| EngineError::InvalidParams("selected wire out of bounds".into()))?;
            let na = self.snap_point(Point::new(w.a.x + dx, w.a.y + dy), snap)?;
            let nb = self.snap_point(Point::new(w.b.x + dx, w.b.y + dy), snap)?;
            wire_updates.push((idx, na, nb));
        }
        let mut inst_updates = Vec::with_capacity(self.selection.instances.len());
        for &idx in &self.selection.instances {
            let inst = sch.instances.get(idx).ok_or_else(|| {
                EngineError::InvalidParams("selected instance out of bounds".into())
            })?;
            let np = self.snap_point(Point::new(inst.pos.x + dx, inst.pos.y + dy), snap)?;
            inst_updates.push((idx, np));
        }

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        for (idx, na, nb) in &wire_updates {
            if let Some(w) = sch_mut.wires.get_mut(*idx) {
                w.a = *na;
                w.b = *nb;
            }
        }
        for (idx, np) in &inst_updates {
            if let Some(inst) = sch_mut.instances.get_mut(*idx) {
                inst.pos = *np;
            }
        }

        self.commit_edit("Move selection", "edit.move", false, 1);

        Ok(json!({
            "moved_wires": wire_updates.len(),
            "moved_instances": inst_updates.len(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_edit_batch(&mut self, params: &Value) -> Result<Value, EngineError> {
        if self.in_batch {
            return Err(EngineError::InvalidParams(
                "nested edit.batch is not allowed".into(),
            ));
        }
        let label = match params.get("label") {
            None | Some(Value::Null) => "Batch edit",
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`label` must be a string".into()))?,
        }
        .to_owned();
        let commands = params
            .get("commands")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                EngineError::InvalidParams("missing array parameter `commands`".into())
            })?;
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

        let mut parsed_steps: Vec<(&str, &Value)> = Vec::with_capacity(commands.len());
        for (step_idx, item) in commands.iter().enumerate() {
            let cmd_id = item.get("id").and_then(Value::as_str).ok_or_else(|| {
                EngineError::InvalidParams(format!("batch step {step_idx} missing `id`"))
            })?;
            if matches!(
                cmd_id,
                "edit.batch"
                    | "edit.undo"
                    | "edit.redo"
                    | "edit.history.goto"
                    | "doc.load"
                    | "hier.descend"
                    | "hier.ascend"
            ) {
                return Err(EngineError::InvalidParams(format!(
                    "command `{cmd_id}` is not allowed inside `edit.batch`"
                )));
            }
            let step_params = item.get("params").unwrap_or(&Value::Null);
            parsed_steps.push((cmd_id, step_params));
        }

        let prev_doc = self.document.clone();
        let prev_name = self.document_name.clone();
        let prev_sel = self.selection.clone();
        let prev_grid = self.grid_spacing;
        let prev_snap = self.snap_to_grid;
        let prev_rev = self.revision;

        self.in_batch = true;
        let mut results = Vec::with_capacity(parsed_steps.len());
        let mut step_err: Option<(usize, &str, EngineError)> = None;

        for (step_idx, (cmd_id, step_params)) in parsed_steps.iter().enumerate() {
            match self.execute(cmd_id, step_params) {
                Ok(val) => results.push(val),
                Err(err) => {
                    step_err = Some((step_idx, *cmd_id, err));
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
            return Err(EngineError::InvalidParams(format!(
                "batch aborted at step {step_idx} (`{cmd_id}`): {err}"
            )));
        }

        let catalog = command_catalog();
        let any_mutating = parsed_steps.iter().any(|(id, _)| {
            catalog
                .iter()
                .find(|m| m.id == *id)
                .is_some_and(|m| m.mutates_document)
        });
        if self.document != prev_doc || any_mutating {
            self.record_history(label.clone(), "edit.batch", true, parsed_steps.len());
        } else if self.selection != prev_sel {
            self.bump_revision();
        }

        Ok(json!({
            "label": label,
            "steps": parsed_steps.len(),
            "results": results,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_doc_export(&self, params: &Value) -> Result<Value, EngineError> {
        let format = match params.get("format") {
            None | Some(Value::Null) => "native",
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`format` must be a string".into()))?,
        };
        let text = match format {
            "native" => ferroschem_format::native::write_document(&self.document),
            "xschem" => ferroschem_format::xschem::write_document(&self.document),
            other => {
                return Err(EngineError::InvalidParams(format!(
                    "unsupported export format `{other}` (expected native or xschem)"
                )));
            }
        };
        let kind = match &self.document {
            Document::Schematic(_) => "schematic",
            Document::Symbol(_) => "symbol",
        };
        Ok(json!({
            "format": format,
            "kind": kind,
            "text": text,
        }))
    }

    pub(crate) fn cmd_doc_grid_set(&mut self, params: &Value) -> Result<Value, EngineError> {
        let spacing_opt = match params.get("spacing") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let s = v
                    .as_f64()
                    .filter(|n| n.is_finite() && *n > 0.0)
                    .ok_or_else(|| {
                        EngineError::InvalidParams(
                            "`spacing` must be a positive finite number".into(),
                        )
                    })?;
                Some(s)
            }
        };
        let snap_opt = match params.get("snap") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_bool()
                    .ok_or_else(|| EngineError::InvalidParams("`snap` must be a boolean".into()))?,
            ),
        };
        if spacing_opt.is_none() && snap_opt.is_none() {
            return Err(EngineError::InvalidParams(
                "provide `spacing` and/or `snap`".into(),
            ));
        }
        if let Some(s) = spacing_opt {
            self.grid_spacing = s;
        }
        if let Some(snap) = snap_opt {
            self.snap_to_grid = snap;
        }
        self.bump_revision();
        Ok(json!({
            "spacing": self.grid_spacing,
            "snap": self.snap_to_grid,
            "revision": self.revision(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn register_rc_library(s: &mut Session) -> Result<(), EngineError> {
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/ipin.sym",
                "text": "v {xschem version=3.4.8}\nK {type=ipin format=\"*.ipin @lab\" template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/opin.sym",
                "text": "v {xschem version=3.4.8}\nK {type=opin format=\"*.opin @lab\" template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/gnd.sym",
                "text": "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=l1 lab=0\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/res.sym",
                "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/capa.sym",
                "text": "v {xschem version=3.4.8}\nK {type=capacitor format=\"@name @pinlist @value m=@m\" template=\"name=C1 value=1p m=1\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=p dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=m dir=inout}\n"
            }),
        )?;
        Ok(())
    }

    #[test]
    fn props_and_mixed_selection_move_delete_work_as_single_undo_steps() -> Result<(), EngineError>
    {
        let mut s = Session::new();
        register_rc_library(&mut s)?;
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": "devices/res.sym", "pos": [60.0, 0.0] }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [0.0, 0.0], "b": [20.0, 0.0] }),
        )?;

        // Set & remove property on explicit instance target, preserving order.
        s.execute(
            "sch.prop.set",
            &json!({ "target": { "kind": "instance", "index": 0 }, "key": "value", "value": "10k" }),
        )?;
        assert_eq!(
            s.document
                .as_schematic()
                .and_then(|d| d.instances.first())
                .and_then(|i| i.props.get("value")),
            Some("10k")
        );

        // Single-selected wire target inference.
        s.execute("sel.set", &json!({ "wires": [0] }))?;
        s.execute("sch.prop.set", &json!({ "key": "lab", "value": "VIN" }))?;
        s.execute("sch.prop.remove", &json!({ "key": "lab" }))?;
        assert!(matches!(
            s.execute("sch.prop.remove", &json!({ "key": "missing" })),
            Err(EngineError::InvalidParams(_))
        ));

        // Mixed move + delete as 1 undo step each.
        s.execute("sel.all", &Value::Null)?;
        s.execute("edit.move", &json!({ "dx": 20.0, "dy": 20.0 }))?;
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances[0].pos),
            Some(Point::new(80.0, 20.0))
        );
        s.execute("edit.delete", &Value::Null)?;
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances.len()),
            Some(0)
        );

        s.execute("edit.undo", &Value::Null)?;
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances.len()),
            Some(1)
        );
        Ok(())
    }

    #[test]
    fn batch_rolls_back_atomically_and_builds_netlistable_rc_lowpass()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        register_rc_library(&mut s)?;

        // Place one seed wire so we can verify atomic rollback leaves state, selection, history, and revision untouched.
        s.execute(
            "sch.wire.add",
            &json!({ "a": [0.0, 0.0], "b": [20.0, 0.0] }),
        )?;
        let rev_before = s.revision();
        let hist_before = s.history().len();
        let sel_before = s.selection.clone();

        let bad_batch = s.execute(
            "edit.batch",
            &json!({
                "label": "Failing batch",
                "commands": [
                    { "id": "sch.instance.place", "params": { "symbol": "devices/res.sym", "pos": [80.0, 0.0] } },
                    { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [0.0, 0.0] } }
                ]
            }),
        );
        assert!(matches!(bad_batch, Err(EngineError::InvalidParams(_))));
        assert_eq!(s.revision(), rev_before);
        assert_eq!(s.history().len(), hist_before);
        assert_eq!(s.selection, sel_before);
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances.len()),
            Some(0)
        );

        // Undo seed wire so we start from a clean schematic, then build a full RC lowpass in 1 grouped batch.
        s.execute("edit.undo", &Value::Null)?;
        let batch = s.execute(
            "edit.batch",
            &json!({
                "label": "Build RC lowpass",
                "commands": [
                    { "id": "sch.instance.place", "params": { "symbol": "devices/ipin.sym", "pos": [0.0, 0.0], "props": { "lab": "VIN" } } },
                    { "id": "sch.instance.place", "params": { "symbol": "devices/res.sym", "pos": [70.0, 0.0], "rot": 1, "snap": false, "props": { "value": "10k" } } },
                    { "id": "sch.instance.place", "params": { "symbol": "devices/capa.sym", "pos": [140.0, 70.0], "snap": false, "props": { "value": "1n" } } },
                    { "id": "sch.instance.place", "params": { "symbol": "devices/opin.sym", "pos": [180.0, 0.0], "props": { "lab": "VOUT" } } },
                    { "id": "sch.instance.place", "params": { "symbol": "devices/gnd.sym", "pos": [140.0, 140.0] } },
                    { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0], "lab": "VIN" } },
                    { "id": "sch.wire.add", "params": { "a": [100.0, 0.0], "b": [180.0, 0.0], "lab": "VOUT" } },
                    { "id": "sch.wire.add", "params": { "a": [140.0, 0.0], "b": [140.0, 40.0] } },
                    { "id": "sch.wire.add", "params": { "a": [140.0, 100.0], "b": [140.0, 140.0], "lab": "0" } }
                ]
            }),
        )?;
        assert_eq!(batch["steps"], json!(9));

        // Verify live connectivity and SPICE generation directly on the edited schematic.
        let nets = s.execute("net.list", &Value::Null)?;
        assert_eq!(nets["has_shorts"], json!(false));
        let spice = s.execute("netlist.spice", &json!({ "top_name": "rc_edit" }))?;
        let spice_text = spice["spice"].as_str().ok_or("missing spice")?;
        assert!(
            spice_text.contains("R1 VOUT VIN 10k m=1")
                || spice_text.contains("R1 VIN VOUT 10k m=1")
        );
        assert!(spice_text.contains("C1 VOUT 0 1n m=1"));

        // Export to both native and xschem and verify both parse cleanly back into core.
        for fmt in ["native", "xschem"] {
            let exported = s.execute("doc.export", &json!({ "format": fmt }))?;
            let text = exported["text"].as_str().ok_or("missing exported text")?;
            let reparsed = ferroschem_format::parse_document(text)?;
            assert_eq!(reparsed.as_schematic().map(|d| d.instances.len()), Some(5));
        }

        // Grid settings command works cleanly.
        let grid = s.execute("doc.grid.set", &json!({ "spacing": 10.0, "snap": false }))?;
        assert_eq!(grid["spacing"], json!(10.0));
        assert_eq!(grid["snap"], json!(false));

        // History records one grouped entry for the entire 9-step batch.
        let hist = s.execute("edit.history.list", &Value::Null)?;
        assert_eq!(hist["entries"][1]["is_group"], json!(true));
        assert_eq!(hist["entries"][1]["step_count"], json!(9));

        // One undo step reverts the entire 9-step batch, and one redo restores it.
        s.execute("edit.undo", &Value::Null)?;
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances.len()),
            Some(0)
        );

        let redone = s.execute("edit.redo", &Value::Null)?;
        assert_eq!(redone["is_group"], json!(true));
        assert_eq!(redone["step_count"], json!(9));
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances.len()),
            Some(5)
        );
        Ok(())
    }
}
