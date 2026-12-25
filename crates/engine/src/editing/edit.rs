// SPDX-License-Identifier: GPL-3.0-or-later
//! Property editing (`sch.prop.*`), multi-object selection edits (`edit.delete`,
//! `edit.move`), atomic grouped batches (`edit.batch`), and document export/grid
//! commands (`doc.export`, `doc.grid.set`).

use std::collections::BTreeSet;

use ferroschem_core::{Document, Graphics, Properties};
use serde_json::{Value, json};

use crate::assistant::is_ai_source;
use crate::review::parse_batch_steps;
use crate::selection::SelectionSet;
use crate::{EngineError, Session, check_prop_key};

/// Maximum number of sub-commands allowed in a single `edit.batch` invocation.
pub const MAX_BATCH_COMMANDS: usize = 1_000;

#[derive(Debug, Clone, Copy)]
enum PropTarget {
    Wire(usize),
    Instance(usize),
    Pin(usize),
    Line(usize),
    Rect(usize),
    Arc(usize),
    Polygon(usize),
    Text(usize),
    Document,
}

fn doc_graphics(doc: &Document) -> &ferroschem_core::Graphics {
    match doc {
        Document::Schematic(sch) => &sch.graphics,
        Document::Symbol(sym) => &sym.graphics,
    }
}

fn doc_graphics_mut(doc: &mut Document) -> &mut ferroschem_core::Graphics {
    match doc {
        Document::Schematic(sch) => &mut sch.graphics,
        Document::Symbol(sym) => &mut sym.graphics,
    }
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
            if let Some(&idx) = self.selection.lines.first() {
                return Ok(PropTarget::Line(idx));
            }
            if let Some(&idx) = self.selection.rects.first() {
                return Ok(PropTarget::Rect(idx));
            }
            if let Some(&idx) = self.selection.arcs.first() {
                return Ok(PropTarget::Arc(idx));
            }
            if let Some(&idx) = self.selection.polygons.first() {
                return Ok(PropTarget::Polygon(idx));
            }
            if let Some(&idx) = self.selection.texts.first() {
                return Ok(PropTarget::Text(idx));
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
            "wire" | "instance" | "pin" | "line" | "rect" | "arc" | "polygon" | "text" => {
                let idx = if let Some(idx_val) = obj.get("index").filter(|v| !v.is_null()) {
                    let idx_u64 = idx_val.as_u64().ok_or_else(|| {
                        EngineError::InvalidParams(
                            "`target.index` must be a non-negative integer".into(),
                        )
                    })?;
                    usize::try_from(idx_u64)
                        .map_err(|_| EngineError::InvalidParams("`target.index` overflow".into()))?
                } else if matches!(kind, "instance" | "pin")
                    && let Some(name_val) = obj.get("name").filter(|v| !v.is_null())
                {
                    let target_name = name_val
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            EngineError::InvalidParams(
                                "`target.name` must be a non-empty string".into(),
                            )
                        })?;
                    match (kind, &self.document) {
                        ("instance", Document::Schematic(sch)) => {
                            let matches: Vec<usize> = sch
                                .instances
                                .iter()
                                .enumerate()
                                .filter_map(|(idx, inst)| {
                                    (inst.instance_name() == Some(target_name)).then_some(idx)
                                })
                                .collect();
                            match matches.as_slice() {
                                [] => {
                                    return Err(EngineError::InvalidParams(format!(
                                        "instance `{target_name}` not found"
                                    )));
                                }
                                [single] => *single,
                                many => {
                                    return Err(EngineError::InvalidParams(format!(
                                        "instance name `{target_name}` is ambiguous ({} matches); pass `target.index`",
                                        many.len()
                                    )));
                                }
                            }
                        }
                        ("pin", Document::Symbol(sym)) => {
                            let matches: Vec<usize> = sym
                                .pins
                                .iter()
                                .enumerate()
                                .filter_map(|(idx, pin)| (pin.name == target_name).then_some(idx))
                                .collect();
                            match matches.as_slice() {
                                [] => {
                                    return Err(EngineError::InvalidParams(format!(
                                        "pin `{target_name}` not found"
                                    )));
                                }
                                [single] => *single,
                                many => {
                                    return Err(EngineError::InvalidParams(format!(
                                        "pin name `{target_name}` is ambiguous ({} matches); pass `target.index`",
                                        many.len()
                                    )));
                                }
                            }
                        }
                        _ => {
                            return Err(EngineError::InvalidParams(format!(
                                "`target` ({kind} `{target_name}`) is invalid for active document"
                            )));
                        }
                    }
                } else {
                    return Err(EngineError::InvalidParams(
                        "missing non-negative `target.index`".into(),
                    ));
                };
                let graphics = doc_graphics(&self.document);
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
                    ("line", _) if idx < graphics.lines.len() => Ok(PropTarget::Line(idx)),
                    ("rect", _) if idx < graphics.rects.len() => Ok(PropTarget::Rect(idx)),
                    ("arc", _) if idx < graphics.arcs.len() => Ok(PropTarget::Arc(idx)),
                    ("polygon", _) if idx < graphics.polygons.len() => Ok(PropTarget::Polygon(idx)),
                    ("text", _) if idx < graphics.texts.len() => Ok(PropTarget::Text(idx)),
                    _ => Err(EngineError::InvalidParams(format!(
                        "`target` ({kind} #{idx}) is out of bounds or invalid for active document"
                    ))),
                }
            }
            other => Err(EngineError::InvalidParams(format!(
                "unknown target kind `{other}` (expected wire, instance, pin, line, rect, arc, polygon, text, or document)"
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
            (PropTarget::Line(idx), doc) => doc_graphics_mut(doc)
                .lines
                .get_mut(idx)
                .map(|l| &mut l.props)
                .ok_or_else(|| EngineError::InvalidParams("line target out of bounds".into())),
            (PropTarget::Rect(idx), doc) => doc_graphics_mut(doc)
                .rects
                .get_mut(idx)
                .map(|r| &mut r.props)
                .ok_or_else(|| EngineError::InvalidParams("rect target out of bounds".into())),
            (PropTarget::Arc(idx), doc) => doc_graphics_mut(doc)
                .arcs
                .get_mut(idx)
                .map(|a| &mut a.props)
                .ok_or_else(|| EngineError::InvalidParams("arc target out of bounds".into())),
            (PropTarget::Polygon(idx), doc) => doc_graphics_mut(doc)
                .polygons
                .get_mut(idx)
                .map(|p| &mut p.props)
                .ok_or_else(|| EngineError::InvalidParams("polygon target out of bounds".into())),
            (PropTarget::Text(idx), doc) => doc_graphics_mut(doc)
                .texts
                .get_mut(idx)
                .map(|t| &mut t.props)
                .ok_or_else(|| EngineError::InvalidParams("text target out of bounds".into())),
            (PropTarget::Document, Document::Schematic(sch)) => Ok(&mut sch.props),
            (PropTarget::Document, Document::Symbol(sym)) => Ok(&mut sym.props),
            _ => Err(EngineError::InvalidParams(
                "target kind is incompatible with active document".into(),
            )),
        }
    }

    /// Set the text of a part that holds text instead of properties, such as `use.sym`. Whether it was one.
    fn set_text_block(
        &mut self,
        target: PropTarget,
        key: &str,
        value: &str,
    ) -> Result<bool, EngineError> {
        let (PropTarget::Instance(idx), Document::Schematic(sch)) = (target, &mut self.document)
        else {
            return Ok(false);
        };
        let Some(inst) = sch.instances.get_mut(idx) else {
            return Ok(false);
        };
        if inst.raw_text.is_none() {
            return Ok(false);
        }
        if key == "value" {
            inst.raw_text = Some(value.to_owned());
            return Ok(true);
        }
        if ferroschem_format::xschem::holds_text(&inst.symbol) {
            return Err(EngineError::InvalidParams(format!(
                "`{}` holds text and has no properties: set `value` to change the text",
                inst.symbol
            )));
        }
        // It had no `key=value`, which is all that the symbol can show.
        inst.raw_text = None;
        Ok(false)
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

        let props = self.props_mut_for_target(target)?;
        if props.get(&key).is_none() {
            check_prop_key(&key)?;
        }

        let label = self.prop_edit_label("Set", target, &key);
        if !self.set_text_block(target, &key, &value)? {
            self.props_mut_for_target(target)?.set(&key, &value);
        }
        if let (PropTarget::Wire(idx), "lab", Document::Schematic(sch)) =
            (target, key.as_str(), &mut self.document)
        {
            sch.mark_wire_label(idx);
        }
        self.commit_edit(label, "sch.prop.set", false, 1);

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

        let label = self.prop_edit_label("Remove", target, &key);
        let previous = self
            .props_mut_for_target(target)?
            .remove(&key)
            .ok_or_else(|| {
                EngineError::InvalidParams(format!("property `{key}` not found on target"))
            })?;
        self.commit_edit(label, "sch.prop.remove", false, 1);

        Ok(json!({
            "key": key,
            "previous": previous,
            "revision": self.revision(),
        }))
    }

    fn prop_edit_label(&self, verb: &str, target: PropTarget, key: &str) -> String {
        match (target, &self.document) {
            (PropTarget::Instance(idx), Document::Schematic(sch)) => {
                if let Some(name) = sch
                    .instances
                    .get(idx)
                    .and_then(ferroschem_core::Instance::instance_name)
                    .filter(|n| !n.is_empty())
                {
                    return format!("{verb} {name}.{key}");
                }
                format!("{verb} {key}")
            }
            (PropTarget::Wire(_), _) => format!("{verb} wire.{key}"),
            (PropTarget::Pin(idx), Document::Symbol(sym)) => {
                if let Some(name) = sym
                    .pins
                    .get(idx)
                    .map(|p| p.name.as_str())
                    .filter(|n| !n.is_empty())
                {
                    return format!("{verb} {name}.{key}");
                }
                format!("{verb} pin.{key}")
            }
            (PropTarget::Document, _) => format!("{verb} doc.{key}"),
            _ => format!("{verb} {key}"),
        }
    }

    pub(crate) fn selection_action_label(&self, verb: &str) -> String {
        let total = self.selection.len();
        if total == 1
            && let Some(&idx) = self.selection.instances.first()
            && let Some(inst) = self
                .document
                .as_schematic()
                .and_then(|s| s.instances.get(idx))
        {
            if let Some(name) = inst.instance_name().filter(|n| !n.is_empty()) {
                return format!("{verb} {name}");
            }
            let sym = inst
                .symbol
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&inst.symbol);
            if !sym.is_empty() {
                return format!("{verb} {sym}");
            }
        }
        if total == 1 && self.selection.wires.len() == 1 {
            return format!("{verb} wire");
        }
        if total == 1
            && let Some(&idx) = self.selection.pins.first()
            && let Some(pin) = self.document.as_symbol().and_then(|s| s.pins.get(idx))
            && !pin.name.is_empty()
        {
            return format!("{verb} pin {}", pin.name);
        }
        if total > 1 {
            return format!("{verb} {total} items");
        }
        format!("{verb} selection")
    }

    pub(crate) fn cmd_edit_delete(&mut self) -> Result<Value, EngineError> {
        if self.selection.is_empty() {
            return Err(EngineError::InvalidParams(
                "nothing selected to delete".into(),
            ));
        }
        let label = self.selection_action_label("Delete");

        let wires_to_del: Vec<usize> = self.selection.wires.iter().copied().rev().collect();
        let insts_to_del: Vec<usize> = self.selection.instances.iter().copied().rev().collect();
        let pins_to_del: Vec<usize> = self.selection.pins.iter().copied().rev().collect();

        let mut deleted_wires = 0usize;
        let mut deleted_instances = 0usize;
        let mut deleted_pins = 0usize;
        let graphics = match &mut self.document {
            Document::Schematic(sch) => {
                for &idx in &wires_to_del {
                    if idx < sch.wires.len() {
                        sch.wires.remove(idx);
                        deleted_wires += 1;
                    }
                }
                for &idx in &insts_to_del {
                    if idx < sch.instances.len() {
                        sch.instances.remove(idx);
                        deleted_instances += 1;
                    }
                }
                &mut sch.graphics
            }
            Document::Symbol(sym) => {
                for &idx in &pins_to_del {
                    if idx < sym.pins.len() {
                        sym.pins.remove(idx);
                        deleted_pins += 1;
                    }
                }
                &mut sym.graphics
            }
        };

        let [
            deleted_lines,
            deleted_rects,
            deleted_arcs,
            deleted_polygons,
            deleted_texts,
        ] = remove_graphics(graphics, &self.selection);

        self.selection.clear();
        self.commit_edit(label, "edit.delete", false, 1);

        Ok(json!({
            "deleted_wires": deleted_wires,
            "deleted_instances": deleted_instances,
            "deleted_pins": deleted_pins,
            "deleted_lines": deleted_lines,
            "deleted_rects": deleted_rects,
            "deleted_arcs": deleted_arcs,
            "deleted_polygons": deleted_polygons,
            "deleted_texts": deleted_texts,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_edit_move(&mut self, params: &Value) -> Result<Value, EngineError> {
        self.cmd_edit_move_full(params)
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
        let source = match params.get("source") {
            None | Some(Value::Null) => "user",
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`source` must be a string".into()))?,
        }
        .to_owned();
        let summary = match params.get("summary") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| EngineError::InvalidParams("`summary` must be a string".into()))?
                    .to_owned(),
            ),
        };

        let ai_staged = is_ai_source(&source) && self.ai_review_before_apply;
        let steps = parse_batch_steps(params, ai_staged)?;
        if ai_staged {
            return self.stage_proposal_from_steps(label, summary, source, steps);
        }

        let (results, _diff) = self.execute_batch_steps(label.clone(), "edit.batch", &steps)?;

        Ok(json!({
            "label": label,
            "steps": steps.len(),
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
        // The sheet shown by default; `top` is the sheet a tab's file holds.
        let document = match params.get("sheet") {
            None | Some(Value::Null) => &self.document,
            Some(v) => match v.as_str() {
                Some("shown") => &self.document,
                Some("top") => self.top_document(),
                _ => {
                    return Err(EngineError::InvalidParams(
                        "`sheet` must be \"shown\" or \"top\"".into(),
                    ));
                }
            },
        };
        let text = match format {
            "native" => ferroschem_format::native::write_document(document),
            "xschem" => ferroschem_format::xschem::write_document(document),
            other => {
                return Err(EngineError::InvalidParams(format!(
                    "unsupported export format `{other}` (expected native or xschem)"
                )));
            }
        };
        let kind = match document {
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

/// Take the selected graphics off a drawing: how many lines, rects, arcs, polygons and texts went.
pub(crate) fn remove_graphics(graphics: &mut Graphics, selection: &SelectionSet) -> [usize; 5] {
    let last_first = |set: &BTreeSet<usize>| set.iter().rev().copied().collect::<Vec<_>>();
    [
        remove_desc(&mut graphics.lines, &last_first(&selection.lines)),
        remove_desc(&mut graphics.rects, &last_first(&selection.rects)),
        remove_desc(&mut graphics.arcs, &last_first(&selection.arcs)),
        remove_desc(&mut graphics.polygons, &last_first(&selection.polygons)),
        remove_desc(&mut graphics.texts, &last_first(&selection.texts)),
    ]
}

fn remove_desc<T>(items: &mut Vec<T>, desc_indices: &[usize]) -> usize {
    let mut removed = 0usize;
    for &idx in desc_indices {
        if idx < items.len() {
            items.remove(idx);
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests;
