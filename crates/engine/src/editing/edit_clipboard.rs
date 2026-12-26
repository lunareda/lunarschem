// SPDX-License-Identifier: GPL-3.0-or-later
//! Canonical S-expression clipboard commands (`edit.copy`, `edit.cut`, `edit.paste`,
//! `edit.duplicate`) shared across headless CLI/MCP, scripts, and multi-tab UI.

use std::collections::BTreeSet;

use lunarschem_core::{Document, Graphics, Point, Rotation, Schematic, Symbol};
use lunarschem_render::{BoundingBox, HasBounds, Transform2d};
use serde_json::{Value, json};

use crate::edit_instance::next_auto_designator;
use crate::selection::SelectionSet;
use crate::{EngineError, Session, parse_bool_param, parse_f64_param, parse_point_param};

/// Maximum serialized clipboard snippet size (4 MiB).
pub const MAX_CLIPBOARD_BYTES: usize = 4 * 1024 * 1024;

/// Parse a canonical clipboard snippet string into a [`Document`] with size bounds.
pub fn parse_clipboard_snippet(text: &str) -> Result<Document, EngineError> {
    if text.len() > MAX_CLIPBOARD_BYTES {
        return Err(EngineError::InvalidParams(
            "clipboard snippet exceeds maximum size".into(),
        ));
    }
    Ok(lunarschem_format::parse_document(text)?)
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct CopyCounts {
    wires: usize,
    instances: usize,
    pins: usize,
    lines: usize,
    rects: usize,
    arcs: usize,
    polygons: usize,
    texts: usize,
}

impl CopyCounts {
    fn to_json(self) -> Value {
        json!({
            "wires": self.wires,
            "instances": self.instances,
            "pins": self.pins,
            "lines": self.lines,
            "rects": self.rects,
            "arcs": self.arcs,
            "polygons": self.polygons,
            "texts": self.texts,
        })
    }
}

pub(crate) fn copy_graphics_subset(src: &Graphics, sel: &SelectionSet) -> (Graphics, CopyCounts) {
    let mut dst = Graphics::default();
    let mut counts = CopyCounts::default();

    for &idx in &sel.lines {
        if let Some(item) = src.lines.get(idx) {
            dst.lines.push(item.clone());
            counts.lines += 1;
        }
    }
    for &idx in &sel.rects {
        if let Some(item) = src.rects.get(idx) {
            dst.rects.push(item.clone());
            counts.rects += 1;
        }
    }
    for &idx in &sel.arcs {
        if let Some(item) = src.arcs.get(idx) {
            dst.arcs.push(item.clone());
            counts.arcs += 1;
        }
    }
    for &idx in &sel.polygons {
        if let Some(item) = src.polygons.get(idx) {
            dst.polygons.push(item.clone());
            counts.polygons += 1;
        }
    }
    for &idx in &sel.texts {
        if let Some(item) = src.texts.get(idx) {
            dst.texts.push(item.clone());
            counts.texts += 1;
        }
    }

    (dst, counts)
}

fn graphics_bounds(g: &Graphics) -> Option<BoundingBox> {
    let mut acc: Option<BoundingBox> = None;
    let merge = |acc: &mut Option<BoundingBox>, b: Option<BoundingBox>| {
        if let Some(bb) = b {
            *acc = Some(match *acc {
                Some(prev) => prev.union(bb),
                None => bb,
            });
        }
    };
    for item in &g.lines {
        merge(&mut acc, item.bounds());
    }
    for item in &g.rects {
        merge(&mut acc, item.bounds());
    }
    for item in &g.arcs {
        merge(&mut acc, item.bounds());
    }
    for item in &g.polygons {
        merge(&mut acc, item.bounds());
    }
    for item in &g.texts {
        merge(&mut acc, item.bounds());
    }
    acc
}

/// Compute the bounding-box center anchor of any [`Document`] snippet (falling back to `(0, 0)`).
#[must_use]
pub fn document_snippet_anchor(
    doc: &Document,
    resolver: &dyn lunarschem_core::SymbolResolver,
) -> Point {
    let mut acc: Option<BoundingBox> = match doc {
        Document::Schematic(sch) => {
            let mut b = graphics_bounds(&sch.graphics);
            for w in &sch.wires {
                if let Some(wb) = w.bounds() {
                    b = Some(b.map_or(wb, |prev| prev.union(wb)));
                }
            }
            for inst in &sch.instances {
                let ib = lunarschem_core::resolve_instance_symbol(inst, resolver)
                    .and_then(|s| s.bounds())
                    .and_then(|sb| sb.transform(inst.pos, inst.rot, inst.flip))
                    .or_else(|| BoundingBox::from_point(inst.pos));
                if let Some(bb) = ib {
                    b = Some(b.map_or(bb, |prev| prev.union(bb)));
                }
            }
            b
        }
        Document::Symbol(sym) => {
            let mut b = graphics_bounds(&sym.graphics);
            for pin in &sym.pins {
                if let Some(pb) = HasBounds::bounds(pin) {
                    b = Some(b.map_or(pb, |prev| prev.union(pb)));
                }
            }
            b
        }
    };
    let _ = &mut acc;
    acc.map_or(Point::new(0.0, 0.0), |b| b.center())
}

fn build_selected_snippet_doc(
    doc: &Document,
    sel: &SelectionSet,
) -> Result<(Document, CopyCounts), EngineError> {
    if sel.is_empty() {
        return Err(EngineError::InvalidParams(
            "nothing selected to copy".into(),
        ));
    }

    match doc {
        Document::Schematic(sch) => {
            let (graphics, mut counts) = copy_graphics_subset(&sch.graphics, sel);
            let mut sub = Schematic {
                graphics,
                wire_labels_cached: sch.wire_labels_cached,
                ..Schematic::default()
            };
            for &idx in &sel.wires {
                if let Some(w) = sch.wires.get(idx) {
                    sub.wires.push(w.clone());
                    counts.wires += 1;
                }
            }
            for &idx in &sel.instances {
                if let Some(inst) = sch.instances.get(idx) {
                    sub.instances.push(inst.clone());
                    counts.instances += 1;
                }
            }
            sub.drop_cached_wire_labels();
            Ok((Document::Schematic(sub), counts))
        }
        Document::Symbol(sym) => {
            let (graphics, mut counts) = copy_graphics_subset(&sym.graphics, sel);
            let mut sub = Symbol {
                graphics,
                ..Symbol::default()
            };
            for &idx in &sel.pins {
                if let Some(p) = sym.pins.get(idx) {
                    sub.pins.push(p.clone());
                    counts.pins += 1;
                }
            }
            Ok((Document::Symbol(sub), counts))
        }
    }
}

pub(crate) fn transform_graphics(
    g: &mut Graphics,
    pivot: Point,
    rot: Rotation,
    flip_x: bool,
    delta: Point,
    snap_grid: Option<f64>,
) {
    let xform = Transform2d::new(Point::new(0.0, 0.0), rot, flip_x);
    let xform_pt = |pt: Point| -> Point {
        let local = Point::new(pt.x - pivot.x, pt.y - pivot.y);
        let mapped = xform.apply_point(local);
        let moved = Point::new(pivot.x + mapped.x + delta.x, pivot.y + mapped.y + delta.y);
        match snap_grid {
            Some(step) => moved.snap_to_grid(step).unwrap_or(moved),
            None => moved,
        }
    };
    for line in &mut g.lines {
        line.a = xform_pt(line.a);
        line.b = xform_pt(line.b);
    }
    for rect in &mut g.rects {
        rect.a = xform_pt(rect.a);
        rect.b = xform_pt(rect.b);
    }
    for arc in &mut g.arcs {
        arc.center = xform_pt(arc.center);
        arc.start_angle = xform.apply_arc_start_angle(arc.start_angle, arc.arc_angle);
    }
    for poly in &mut g.polygons {
        for pt in &mut poly.points {
            *pt = xform_pt(*pt);
        }
    }
    for text in &mut g.texts {
        text.pos = xform_pt(text.pos);
        let (nr, nf) = xform.apply_text_orient(text.rot, text.flip);
        text.rot = nr;
        text.flip = nf;
    }
}

fn next_unique_pin_name(seed: &str, existing: &[lunarschem_core::Pin]) -> String {
    let used: BTreeSet<&str> = existing.iter().map(|p| p.name.as_str()).collect();
    if !used.contains(seed) {
        return seed.to_owned();
    }
    for idx in 1..10_000_usize {
        let cand = format!("{seed}_{idx}");
        if !used.contains(cand.as_str()) {
            return cand;
        }
    }
    format!("{seed}_copy")
}

impl Session {
    /// Return the current session clipboard S-expression snippet, if any.
    #[must_use]
    pub fn clipboard_snippet(&self) -> Option<&str> {
        self.clipboard.as_deref()
    }

    /// Replace the session clipboard S-expression snippet (e.g. from OS clipboard).
    pub fn set_clipboard_snippet(&mut self, snippet: Option<String>) {
        self.clipboard = snippet.filter(|s| !s.is_empty() && s.len() <= MAX_CLIPBOARD_BYTES);
        self.bump_revision();
    }

    pub(crate) fn cmd_edit_copy(&mut self) -> Result<Value, EngineError> {
        let (snippet_doc, counts) = build_selected_snippet_doc(&self.document, &self.selection)?;
        let anchor = document_snippet_anchor(&snippet_doc, &self.resolver());
        let text = lunarschem_format::native::write_document(&snippet_doc);
        if text.len() > MAX_CLIPBOARD_BYTES {
            return Err(EngineError::InvalidParams(format!(
                "selection exceeds clipboard limit of {MAX_CLIPBOARD_BYTES} bytes"
            )));
        }
        let kind = match &snippet_doc {
            Document::Schematic(_) => "schematic",
            Document::Symbol(_) => "symbol",
        };
        self.clipboard = Some(text.clone());
        self.bump_revision();
        Ok(json!({
            "snippet": text,
            "kind": kind,
            "counts": counts.to_json(),
            "anchor": [anchor.x, anchor.y],
        }))
    }

    pub(crate) fn cmd_edit_cut(&mut self) -> Result<Value, EngineError> {
        let (snippet_doc, counts) = build_selected_snippet_doc(&self.document, &self.selection)?;
        let anchor = document_snippet_anchor(&snippet_doc, &self.resolver());
        let text = lunarschem_format::native::write_document(&snippet_doc);
        if text.len() > MAX_CLIPBOARD_BYTES {
            return Err(EngineError::InvalidParams(format!(
                "selection exceeds clipboard limit of {MAX_CLIPBOARD_BYTES} bytes"
            )));
        }
        let kind = match &snippet_doc {
            Document::Schematic(_) => "schematic",
            Document::Symbol(_) => "symbol",
        };
        self.clipboard = Some(text.clone());

        // Delete selection as one "Cut selection" undo step.
        let prev_in_batch = self.in_batch;
        self.in_batch = true;
        let del_res = self.cmd_edit_delete();
        self.in_batch = prev_in_batch;
        del_res?;
        self.commit_edit("Cut selection", "edit.cut", false, 1);

        Ok(json!({
            "snippet": text,
            "kind": kind,
            "counts": counts.to_json(),
            "anchor": [anchor.x, anchor.y],
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_edit_paste(&mut self, params: &Value) -> Result<Value, EngineError> {
        let snippet_text = match params.get("snippet") {
            None | Some(Value::Null) => self
                .clipboard
                .clone()
                .ok_or_else(|| EngineError::InvalidParams("clipboard is empty".into()))?,
            Some(v) => {
                let s = v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("`snippet` must be a string".into())
                })?;
                if s.len() > MAX_CLIPBOARD_BYTES {
                    return Err(EngineError::InvalidParams(
                        "`snippet` exceeds maximum clipboard size".into(),
                    ));
                }
                s.to_owned()
            }
        };

        let parsed = lunarschem_format::parse_document(&snippet_text)?;
        self.paste_document_snippet(parsed, params, "Paste", "edit.paste")
    }

    pub(crate) fn cmd_edit_duplicate(&mut self, params: &Value) -> Result<Value, EngineError> {
        let (snippet_doc, _) = build_selected_snippet_doc(&self.document, &self.selection)?;
        self.paste_document_snippet(snippet_doc, params, "Duplicate", "edit.duplicate")
    }

    fn paste_document_snippet(
        &mut self,
        mut snippet: Document,
        params: &Value,
        history_label: &str,
        command_id: &str,
    ) -> Result<Value, EngineError> {
        let rot = match params.get("rot") {
            None | Some(Value::Null) => Rotation::Deg0,
            Some(v) => v
                .as_i64()
                .map(|n| Rotation::Deg0.rotate_quarter_turns(n.rem_euclid(4) as i32))
                .ok_or_else(|| EngineError::InvalidParams("`rot` must be an integer".into()))?,
        };
        let flip = parse_bool_param(params, "flip", false)?;
        let renumber = parse_bool_param(params, "renumber", true)?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;

        let anchor = document_snippet_anchor(&snippet, &self.resolver());
        let has_pos = params.get("pos").is_some_and(|v| !v.is_null());
        let has_dx = params.get("dx").is_some_and(|v| !v.is_null());
        let has_dy = params.get("dy").is_some_and(|v| !v.is_null());

        let delta = if has_pos {
            let target = self.snap_point(parse_point_param(params, "pos")?, snap)?;
            Point::new(target.x - anchor.x, target.y - anchor.y)
        } else if has_dx || has_dy {
            let dx = parse_f64_param(params, "dx", 0.0)?;
            let dy = parse_f64_param(params, "dy", 0.0)?;
            self.snap_point(Point::new(dx, dy), snap)?
        } else {
            let step = (self.grid_spacing * 2.0).max(10.0);
            Point::new(step, step)
        };

        let mut new_sel = SelectionSet::default();
        let mut counts = CopyCounts::default();

        match (&mut self.document, &mut snippet) {
            (Document::Schematic(dst), Document::Schematic(src)) => {
                let xform = Transform2d::new(Point::new(0.0, 0.0), rot, flip);
                let xform_pt = |pt: Point| -> Point {
                    let local = Point::new(pt.x - anchor.x, pt.y - anchor.y);
                    let mapped = xform.apply_point(local);
                    let moved =
                        Point::new(anchor.x + mapped.x + delta.x, anchor.y + mapped.y + delta.y);
                    if snap {
                        moved.snap_to_grid(self.grid_spacing).unwrap_or(moved)
                    } else {
                        moved
                    }
                };

                src.drop_cached_wire_labels();
                for mut wire in src.wires.drain(..) {
                    wire.a = xform_pt(wire.a);
                    wire.b = xform_pt(wire.b);
                    let idx = dst.wires.len();
                    dst.wires.push(wire);
                    dst.mark_wire_label(idx);
                    new_sel.wires.insert(idx);
                    counts.wires += 1;
                }

                for mut inst in src.instances.drain(..) {
                    let child = Transform2d::new(
                        Point::new(inst.pos.x - anchor.x, inst.pos.y - anchor.y),
                        inst.rot,
                        inst.flip,
                    );
                    let composed = xform.compose(child);
                    let raw_pos = Point::new(
                        anchor.x + composed.origin.x + delta.x,
                        anchor.y + composed.origin.y + delta.y,
                    );
                    inst.pos = if snap {
                        raw_pos.snap_to_grid(self.grid_spacing).unwrap_or(raw_pos)
                    } else {
                        raw_pos
                    };
                    inst.rot = composed.rot;
                    inst.flip = composed.flip;
                    if renumber && let Some(existing_name) = inst.instance_name().map(str::to_owned)
                    {
                        let fresh = next_auto_designator(&existing_name, &dst.instances);
                        inst.props.set("name", fresh);
                    }
                    let idx = dst.instances.len();
                    dst.instances.push(inst);
                    new_sel.instances.insert(idx);
                    counts.instances += 1;
                }

                let snap_grid = snap.then_some(self.grid_spacing);
                transform_graphics(&mut src.graphics, anchor, rot, flip, delta, snap_grid);
                append_graphics(
                    &mut dst.graphics,
                    &mut src.graphics,
                    &mut new_sel,
                    &mut counts,
                );
            }
            (Document::Symbol(dst), Document::Symbol(src)) => {
                let xform = Transform2d::new(Point::new(0.0, 0.0), rot, flip);
                for mut pin in src.pins.drain(..) {
                    let local = Point::new(pin.pos.x - anchor.x, pin.pos.y - anchor.y);
                    let mapped = xform.apply_point(local);
                    let raw_pos =
                        Point::new(anchor.x + mapped.x + delta.x, anchor.y + mapped.y + delta.y);
                    pin.pos = if snap {
                        raw_pos.snap_to_grid(self.grid_spacing).unwrap_or(raw_pos)
                    } else {
                        raw_pos
                    };
                    if renumber {
                        pin.name = next_unique_pin_name(&pin.name, &dst.pins);
                    }
                    let idx = dst.pins.len();
                    dst.pins.push(pin);
                    new_sel.pins.insert(idx);
                    counts.pins += 1;
                }
                let snap_grid = snap.then_some(self.grid_spacing);
                transform_graphics(&mut src.graphics, anchor, rot, flip, delta, snap_grid);
                append_graphics(
                    &mut dst.graphics,
                    &mut src.graphics,
                    &mut new_sel,
                    &mut counts,
                );
            }
            _ => {
                return Err(EngineError::InvalidParams(
                    "clipboard document kind does not match active document".into(),
                ));
            }
        }

        // Ensure referenced symbols exist in external cache when pasting into schematic.
        let mut syms_to_load = Vec::new();
        if let Document::Schematic(sch) = &self.document {
            for &idx in &new_sel.instances {
                if let Some(inst) = sch.instances.get(idx) {
                    syms_to_load.push(inst.symbol.clone());
                }
            }
        }
        for sym_ref in syms_to_load {
            self.ensure_symbol_loaded(&sym_ref);
        }

        self.selection = new_sel;
        self.commit_edit(history_label, command_id, false, 1);

        Ok(json!({
            "counts": counts.to_json(),
            "selection": self.cmd_sel_get(),
            "revision": self.revision(),
        }))
    }
}

pub(crate) fn append_graphics(
    dst: &mut Graphics,
    src: &mut Graphics,
    new_sel: &mut SelectionSet,
    counts: &mut CopyCounts,
) {
    for line in src.lines.drain(..) {
        let idx = dst.lines.len();
        dst.lines.push(line);
        new_sel.lines.insert(idx);
        counts.lines += 1;
    }
    for rect in src.rects.drain(..) {
        let idx = dst.rects.len();
        dst.rects.push(rect);
        new_sel.rects.insert(idx);
        counts.rects += 1;
    }
    for arc in src.arcs.drain(..) {
        let idx = dst.arcs.len();
        dst.arcs.push(arc);
        new_sel.arcs.insert(idx);
        counts.arcs += 1;
    }
    for poly in src.polygons.drain(..) {
        let idx = dst.polygons.len();
        dst.polygons.push(poly);
        new_sel.polygons.insert(idx);
        counts.polygons += 1;
    }
    for text in src.texts.drain(..) {
        let idx = dst.texts.len();
        dst.texts.push(text);
        new_sel.texts.insert(idx);
        counts.texts += 1;
    }
}
