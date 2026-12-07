// SPDX-License-Identifier: GPL-3.0-or-later
//! Property editing (`sch.prop.*`), multi-object selection edits (`edit.delete`,
//! `edit.move`), atomic grouped batches (`edit.batch`), and document export/grid
//! commands (`doc.export`, `doc.grid.set`).

use ferroschem_core::{Document, Point, Properties};
use serde_json::{Value, json};

use crate::review::{is_ai_source, parse_batch_steps};
use crate::{EngineError, Session, parse_bool_param, parse_required_f64_param};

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
                let idx_u64 = obj.get("index").and_then(Value::as_u64).ok_or_else(|| {
                    EngineError::InvalidParams("missing non-negative `target.index`".into())
                })?;
                let idx = usize::try_from(idx_u64)
                    .map_err(|_| EngineError::InvalidParams("`target.index` overflow".into()))?;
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
        if self.selection.is_empty() {
            return Err(EngineError::InvalidParams(
                "nothing selected to delete".into(),
            ));
        }

        let wires_to_del: Vec<usize> = self.selection.wires.iter().copied().rev().collect();
        let insts_to_del: Vec<usize> = self.selection.instances.iter().copied().rev().collect();
        let pins_to_del: Vec<usize> = self.selection.pins.iter().copied().rev().collect();
        let lines_to_del: Vec<usize> = self.selection.lines.iter().copied().rev().collect();
        let rects_to_del: Vec<usize> = self.selection.rects.iter().copied().rev().collect();
        let arcs_to_del: Vec<usize> = self.selection.arcs.iter().copied().rev().collect();
        let polygons_to_del: Vec<usize> = self.selection.polygons.iter().copied().rev().collect();
        let texts_to_del: Vec<usize> = self.selection.texts.iter().copied().rev().collect();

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

        let deleted_lines = remove_desc(&mut graphics.lines, &lines_to_del);
        let deleted_rects = remove_desc(&mut graphics.rects, &rects_to_del);
        let deleted_arcs = remove_desc(&mut graphics.arcs, &arcs_to_del);
        let deleted_polygons = remove_desc(&mut graphics.polygons, &polygons_to_del);
        let deleted_texts = remove_desc(&mut graphics.texts, &texts_to_del);

        self.selection.clear();
        self.commit_edit("Delete selection", "edit.delete", false, 1);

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
        if self.selection.is_empty() {
            return Err(EngineError::InvalidParams(
                "nothing selected to move".into(),
            ));
        }

        let dx = parse_required_f64_param(params, "dx")?;
        let dy = parse_required_f64_param(params, "dy")?;
        let snap = parse_bool_param(params, "snap", false)?;
        let shift = |pt: Point| self.snap_point(Point::new(pt.x + dx, pt.y + dy), snap);

        let mut wire_updates = Vec::with_capacity(self.selection.wires.len());
        let mut inst_updates = Vec::with_capacity(self.selection.instances.len());
        let mut pin_updates = Vec::with_capacity(self.selection.pins.len());

        let graphics = match &self.document {
            Document::Schematic(sch) => {
                wire_updates = plan_pair_moves(
                    &self.selection.wires,
                    &sch.wires,
                    "wire",
                    |w| (w.a, w.b),
                    &shift,
                )?;
                inst_updates = plan_single_moves(
                    &self.selection.instances,
                    &sch.instances,
                    "instance",
                    |i| i.pos,
                    &shift,
                )?;
                &sch.graphics
            }
            Document::Symbol(sym) => {
                pin_updates =
                    plan_single_moves(&self.selection.pins, &sym.pins, "pin", |p| p.pos, &shift)?;
                &sym.graphics
            }
        };

        let line_updates = plan_pair_moves(
            &self.selection.lines,
            &graphics.lines,
            "line",
            |l| (l.a, l.b),
            &shift,
        )?;
        let rect_updates = plan_pair_moves(
            &self.selection.rects,
            &graphics.rects,
            "rect",
            |r| (r.a, r.b),
            &shift,
        )?;
        let arc_updates = plan_single_moves(
            &self.selection.arcs,
            &graphics.arcs,
            "arc",
            |a| a.center,
            &shift,
        )?;
        let text_updates = plan_single_moves(
            &self.selection.texts,
            &graphics.texts,
            "text",
            |t| t.pos,
            &shift,
        )?;

        let mut polygon_updates = Vec::with_capacity(self.selection.polygons.len());
        for &idx in &self.selection.polygons {
            let poly = graphics.polygons.get(idx).ok_or_else(|| {
                EngineError::InvalidParams("selected polygon out of bounds".into())
            })?;
            let pts = poly
                .points
                .iter()
                .map(|&pt| shift(pt))
                .collect::<Result<Vec<_>, _>>()?;
            polygon_updates.push((idx, pts));
        }

        let graphics_mut = match &mut self.document {
            Document::Schematic(sch) => {
                apply_pair_moves(&mut sch.wires, &wire_updates, |w, a, b| {
                    w.a = a;
                    w.b = b;
                });
                apply_single_moves(&mut sch.instances, &inst_updates, |i, p| i.pos = p);
                &mut sch.graphics
            }
            Document::Symbol(sym) => {
                apply_single_moves(&mut sym.pins, &pin_updates, |pin, p| pin.pos = p);
                &mut sym.graphics
            }
        };

        apply_pair_moves(&mut graphics_mut.lines, &line_updates, |l, a, b| {
            l.a = a;
            l.b = b;
        });
        apply_pair_moves(&mut graphics_mut.rects, &rect_updates, |r, a, b| {
            r.a = a;
            r.b = b;
        });
        apply_single_moves(&mut graphics_mut.arcs, &arc_updates, |a, p| a.center = p);
        apply_single_moves(&mut graphics_mut.texts, &text_updates, |t, p| t.pos = p);
        for (idx, pts) in &polygon_updates {
            if let Some(poly) = graphics_mut.polygons.get_mut(*idx) {
                poly.points = pts.clone();
            }
        }

        self.commit_edit("Move selection", "edit.move", false, 1);

        Ok(json!({
            "moved_wires": wire_updates.len(),
            "moved_instances": inst_updates.len(),
            "moved_pins": pin_updates.len(),
            "moved_lines": line_updates.len(),
            "moved_rects": rect_updates.len(),
            "moved_arcs": arc_updates.len(),
            "moved_polygons": polygon_updates.len(),
            "moved_texts": text_updates.len(),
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
        let steps = parse_batch_steps(params, !ai_staged)?;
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

fn plan_pair_moves<T>(
    indices: &std::collections::BTreeSet<usize>,
    items: &[T],
    kind: &str,
    endpoints: impl Fn(&T) -> (Point, Point),
    shift: &dyn Fn(Point) -> Result<Point, EngineError>,
) -> Result<Vec<(usize, Point, Point)>, EngineError> {
    let mut out = Vec::with_capacity(indices.len());
    for &idx in indices {
        let item = items
            .get(idx)
            .ok_or_else(|| EngineError::InvalidParams(format!("selected {kind} out of bounds")))?;
        let (a, b) = endpoints(item);
        out.push((idx, shift(a)?, shift(b)?));
    }
    Ok(out)
}

fn plan_single_moves<T>(
    indices: &std::collections::BTreeSet<usize>,
    items: &[T],
    kind: &str,
    point: impl Fn(&T) -> Point,
    shift: &dyn Fn(Point) -> Result<Point, EngineError>,
) -> Result<Vec<(usize, Point)>, EngineError> {
    let mut out = Vec::with_capacity(indices.len());
    for &idx in indices {
        let item = items
            .get(idx)
            .ok_or_else(|| EngineError::InvalidParams(format!("selected {kind} out of bounds")))?;
        out.push((idx, shift(point(item))?));
    }
    Ok(out)
}

fn apply_pair_moves<T>(
    items: &mut [T],
    updates: &[(usize, Point, Point)],
    assign: impl Fn(&mut T, Point, Point),
) {
    for &(idx, a, b) in updates {
        if let Some(item) = items.get_mut(idx) {
            assign(item, a, b);
        }
    }
}

fn apply_single_moves<T>(
    items: &mut [T],
    updates: &[(usize, Point)],
    assign: impl Fn(&mut T, Point),
) {
    for &(idx, p) in updates {
        if let Some(item) = items.get_mut(idx) {
            assign(item, p);
        }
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
