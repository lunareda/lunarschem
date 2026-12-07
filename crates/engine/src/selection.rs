// SPDX-License-Identifier: GPL-3.0-or-later
//! Canonical multi-object selection (`SelectionSet`) and `sel.*` commands in `L2 engine`.

use std::collections::BTreeSet;

use ferroschem_core::{Document, Point, SymbolResolver};
use ferroschem_render::{BoundingBox, HasBounds, symbol_body_bounds};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{EngineError, Session, parse_bool_param, parse_point_param};

/// Canonical selection state owned by [`Session`] across UI, CLI, and agent callers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionSet {
    pub wires: BTreeSet<usize>,
    pub instances: BTreeSet<usize>,
    pub pins: BTreeSet<usize>,
}

/// How incoming indices combine with the existing [`SelectionSet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMode {
    Replace,
    Add,
    Remove,
    Toggle,
}

impl SelectionMode {
    /// Parse `"replace"`, `"add"`, `"remove"`, or `"toggle"`.
    pub fn parse(s: &str) -> Result<Self, EngineError> {
        match s {
            "replace" => Ok(Self::Replace),
            "add" => Ok(Self::Add),
            "remove" => Ok(Self::Remove),
            "toggle" => Ok(Self::Toggle),
            other => Err(EngineError::InvalidParams(format!(
                "unknown selection mode `{other}` (expected replace, add, remove, or toggle)"
            ))),
        }
    }
}

impl SelectionSet {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.wires.is_empty() && self.instances.is_empty() && self.pins.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.wires.len() + self.instances.len() + self.pins.len()
    }

    pub fn clear(&mut self) {
        self.wires.clear();
        self.instances.clear();
        self.pins.clear();
    }

    /// Prune any out-of-bounds indices or object kinds incompatible with `doc`.
    pub fn sanitize(&mut self, doc: &Document) {
        match doc {
            Document::Schematic(sch) => {
                self.wires.retain(|&idx| idx < sch.wires.len());
                self.instances.retain(|&idx| idx < sch.instances.len());
                self.pins.clear();
            }
            Document::Symbol(sym) => {
                self.wires.clear();
                self.instances.clear();
                self.pins.retain(|&idx| idx < sym.pins.len());
            }
        }
    }

    /// Combine `incoming` into `self` according to `mode`.
    pub fn apply(&mut self, incoming: &Self, mode: SelectionMode) {
        match mode {
            SelectionMode::Replace => {
                *self = incoming.clone();
            }
            SelectionMode::Add => {
                self.wires.extend(&incoming.wires);
                self.instances.extend(&incoming.instances);
                self.pins.extend(&incoming.pins);
            }
            SelectionMode::Remove => {
                for idx in &incoming.wires {
                    self.wires.remove(idx);
                }
                for idx in &incoming.instances {
                    self.instances.remove(idx);
                }
                for idx in &incoming.pins {
                    self.pins.remove(idx);
                }
            }
            SelectionMode::Toggle => {
                toggle_set(&mut self.wires, &incoming.wires);
                toggle_set(&mut self.instances, &incoming.instances);
                toggle_set(&mut self.pins, &incoming.pins);
            }
        }
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "wires": self.wires.iter().copied().collect::<Vec<_>>(),
            "instances": self.instances.iter().copied().collect::<Vec<_>>(),
            "pins": self.pins.iter().copied().collect::<Vec<_>>(),
            "count": self.len(),
        })
    }
}

fn toggle_set(target: &mut BTreeSet<usize>, incoming: &BTreeSet<usize>) {
    for &idx in incoming {
        if !target.remove(&idx) {
            target.insert(idx);
        }
    }
}

/// Exact parametric slab-clipping test checking whether segment `a..=b` intersects `rect`.
fn segment_intersects_box(a: Point, b: Point, rect: BoundingBox) -> bool {
    if !a.is_finite() || !b.is_finite() {
        return false;
    }
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;

    let edges = [
        (-dx, a.x - rect.min.x),
        (dx, rect.max.x - a.x),
        (-dy, a.y - rect.min.y),
        (dy, rect.max.y - a.y),
    ];

    for (p, q) in edges {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            if r > t1 {
                return false;
            }
            t0 = t0.max(r);
        } else {
            if r < t0 {
                return false;
            }
            t1 = t1.min(r);
        }
    }
    t0 <= t1
}

/// Select all objects inside `rect` (or touching `rect` when `crossing` is `true`).
#[must_use]
pub(crate) fn select_in_box(
    doc: &Document,
    resolver: &dyn SymbolResolver,
    rect: BoundingBox,
    crossing: bool,
) -> SelectionSet {
    let mut result = SelectionSet::default();
    match doc {
        Document::Schematic(sch) => {
            for (idx, wire) in sch.wires.iter().enumerate() {
                let hit = if crossing {
                    segment_intersects_box(wire.a, wire.b, rect)
                } else {
                    rect.contains(wire.a) && rect.contains(wire.b)
                };
                if hit {
                    result.wires.insert(idx);
                }
            }
            for (idx, inst) in sch.instances.iter().enumerate() {
                let inst_box = inst
                    .embedded_symbol
                    .as_ref()
                    .or_else(|| resolver.resolve_symbol(&inst.symbol))
                    .and_then(|s| symbol_body_bounds(s).or_else(|| s.bounds()))
                    .and_then(|b| b.transform(inst.pos, inst.rot, inst.flip))
                    .or_else(|| BoundingBox::from_point(inst.pos).map(|b| b.pad(10.0)));
                let Some(b) = inst_box else {
                    continue;
                };
                let hit = if crossing {
                    rect.intersects(&b)
                } else {
                    rect.contains(b.min) && rect.contains(b.max)
                };
                if hit {
                    result.instances.insert(idx);
                }
            }
        }
        Document::Symbol(sym) => {
            for (idx, pin) in sym.pins.iter().enumerate() {
                let Some(b) = HasBounds::bounds(pin) else {
                    continue;
                };
                let hit = if crossing {
                    rect.intersects(&b)
                } else {
                    rect.contains(b.min) && rect.contains(b.max)
                };
                if hit {
                    result.pins.insert(idx);
                }
            }
        }
    }
    result
}

impl Session {
    pub(crate) fn cmd_sel_get(&self) -> Value {
        self.selection.to_json()
    }

    pub(crate) fn cmd_sel_set(&mut self, params: &Value) -> Result<Value, EngineError> {
        let mode = parse_mode_param(params)?;
        let mut incoming = SelectionSet::default();

        match &self.document {
            Document::Schematic(sch) => {
                incoming.wires = parse_index_array(params, "wires", sch.wires.len(), "wire")?;
                incoming.instances =
                    parse_index_array(params, "instances", sch.instances.len(), "instance")?;
                let pins = parse_index_array(params, "pins", 0, "pin")?;
                if !pins.is_empty() {
                    return Err(EngineError::InvalidParams(
                        "cannot select pins in a schematic document".into(),
                    ));
                }
            }
            Document::Symbol(sym) => {
                let wires = parse_index_array(params, "wires", 0, "wire")?;
                let instances = parse_index_array(params, "instances", 0, "instance")?;
                if !wires.is_empty() || !instances.is_empty() {
                    return Err(EngineError::InvalidParams(
                        "cannot select wires or instances in a symbol document".into(),
                    ));
                }
                incoming.pins = parse_index_array(params, "pins", sym.pins.len(), "pin")?;
            }
        }

        self.selection.apply(&incoming, mode);
        self.selection.sanitize(&self.document);
        Ok(self.selection.to_json())
    }

    pub(crate) fn cmd_sel_clear(&mut self) -> Value {
        self.selection.clear();
        self.selection.to_json()
    }

    pub(crate) fn cmd_sel_all(&mut self) -> Value {
        self.selection.clear();
        match &self.document {
            Document::Schematic(sch) => {
                self.selection.wires.extend(0..sch.wires.len());
                self.selection.instances.extend(0..sch.instances.len());
            }
            Document::Symbol(sym) => {
                self.selection.pins.extend(0..sym.pins.len());
            }
        }
        self.selection.to_json()
    }

    pub(crate) fn cmd_sel_box(&mut self, params: &Value) -> Result<Value, EngineError> {
        let min = parse_point_param(params, "min")?;
        let max = parse_point_param(params, "max")?;
        let rect = BoundingBox::from_points(min, max).ok_or_else(|| {
            EngineError::InvalidParams("selection box must have finite coordinates".into())
        })?;
        let crossing = parse_bool_param(params, "crossing", true)?;
        let mode = parse_mode_param(params)?;

        let incoming = select_in_box(&self.document, &self.resolver(), rect, crossing);
        self.selection.apply(&incoming, mode);
        self.selection.sanitize(&self.document);
        Ok(self.selection.to_json())
    }
}

fn parse_mode_param(params: &Value) -> Result<SelectionMode, EngineError> {
    match params.get("mode") {
        None | Some(Value::Null) => Ok(SelectionMode::Replace),
        Some(v) => {
            let s = v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`mode` must be a string".into()))?;
            SelectionMode::parse(s)
        }
    }
}

fn parse_index_array(
    params: &Value,
    key: &str,
    len: usize,
    kind: &str,
) -> Result<BTreeSet<usize>, EngineError> {
    let Some(raw) = params.get(key) else {
        return Ok(BTreeSet::new());
    };
    if raw.is_null() {
        return Ok(BTreeSet::new());
    }
    let arr = raw
        .as_array()
        .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be an array")))?;
    let mut set = BTreeSet::new();
    for item in arr {
        let idx_u64 = item.as_u64().ok_or_else(|| {
            EngineError::InvalidParams(format!("`{key}` entries must be non-negative integers"))
        })?;
        let idx = usize::try_from(idx_u64)
            .map_err(|_| EngineError::InvalidParams(format!("{kind} index overflow")))?;
        if len == 0 {
            return Err(EngineError::InvalidParams(format!(
                "no {kind}s exist in active document (index {idx} out of bounds)"
            )));
        }
        if idx >= len {
            return Err(EngineError::InvalidParams(format!(
                "{kind} index {idx} out of bounds (len {len})"
            )));
        }
        set.insert(idx);
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{Instance, Properties, Rotation, Schematic, Symbol, Wire};

    use super::*;

    fn sample_session() -> Result<Session, EngineError> {
        let mut s = Session::new();
        let sch_text = "v {xschem version=3.4.8}\n\
            N 0 0 100 0 {lab=A}\n\
            N 0 100 100 0 {lab=DIAG}\n\
            C {res.sym} 40 40 0 0 {name=R1}\n\
            C {res.sym} 200 40 0 0 {name=R2}\n";
        s.execute("doc.load", &json!({ "text": sch_text }))?;
        Ok(s)
    }

    #[test]
    fn selection_modes_set_all_and_clear_work_cleanly() -> Result<(), EngineError> {
        let mut s = sample_session()?;

        let res = s.execute("sel.set", &json!({ "wires": [0], "instances": [1] }))?;
        assert_eq!(res["wires"], json!([0]));
        assert_eq!(res["instances"], json!([1]));
        assert_eq!(res["count"], json!(2));

        let toggled = s.execute(
            "sel.set",
            &json!({ "wires": [0, 1], "instances": [0], "mode": "toggle" }),
        )?;
        assert_eq!(toggled["wires"], json!([1]));
        assert_eq!(toggled["instances"], json!([0, 1]));

        let removed = s.execute("sel.set", &json!({ "instances": [1], "mode": "remove" }))?;
        assert_eq!(removed["instances"], json!([0]));

        let all = s.execute("sel.all", &Value::Null)?;
        assert_eq!(all["wires"], json!([0, 1]));
        assert_eq!(all["instances"], json!([0, 1]));

        let cleared = s.execute("sel.clear", &Value::Null)?;
        assert_eq!(cleared["count"], json!(0));
        assert_eq!(s.execute("sel.get", &Value::Null)?["count"], json!(0));
        Ok(())
    }

    #[test]
    fn sel_box_distinguishes_crossing_vs_enclosed_and_clips_diagonals() -> Result<(), EngineError> {
        let mut s = sample_session()?;

        // Wire 1 runs diagonally from (0, 100) to (100, 0). A small box at (0,0)-(20,20)
        // shares its bounding box with the diagonal, so exact slab clipping must NOT hit wire 1,
        // while wire 0 ((0,0)-(100,0)) passes right along its top edge.
        let corner_crossing = s.execute(
            "sel.box",
            &json!({ "min": [0.0, 0.0], "max": [20.0, 20.0], "crossing": true }),
        )?;
        assert_eq!(corner_crossing["wires"], json!([0]));
        assert_eq!(corner_crossing["instances"], json!([]));

        // Non-crossing (enclosed) mode requires the whole wire/instance inside the box.
        let enclosed_small = s.execute(
            "sel.box",
            &json!({ "min": [0.0, 0.0], "max": [75.0, 75.0], "crossing": false }),
        )?;
        assert_eq!(enclosed_small["wires"], json!([]));
        assert_eq!(enclosed_small["instances"], json!([0]));

        // Full box encloses wire 0 & 1 and instance 0, leaving instance 1 at x=200 out.
        let enclosed_wide = s.execute(
            "sel.box",
            &json!({ "min": [-10.0, -10.0], "max": [110.0, 110.0], "crossing": false }),
        )?;
        assert_eq!(enclosed_wide["wires"], json!([0, 1]));
        assert_eq!(enclosed_wide["instances"], json!([0]));
        Ok(())
    }

    #[test]
    fn rejects_invalid_selection_indices_modes_and_coords() -> Result<(), EngineError> {
        let mut s = sample_session()?;
        assert!(matches!(
            s.execute("sel.set", &json!({ "wires": [99] })),
            Err(EngineError::InvalidParams(_))
        ));
        assert!(matches!(
            s.execute("sel.set", &json!({ "pins": [0] })),
            Err(EngineError::InvalidParams(_))
        ));
        assert!(matches!(
            s.execute("sel.set", &json!({ "mode": "bogus" })),
            Err(EngineError::InvalidParams(_))
        ));
        assert!(matches!(
            s.execute("sel.box", &json!({ "min": [0.0, 0.0], "max": "bad" })),
            Err(EngineError::InvalidParams(_))
        ));

        // Sanitize prunes stale indices when document shrinks or switches kind.
        let mut sel = SelectionSet {
            wires: [0, 5].into_iter().collect(),
            instances: [0, 3].into_iter().collect(),
            pins: [0].into_iter().collect(),
        };
        let mut sch = Schematic::default();
        sch.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(20.0, 0.0),
            props: Properties::default(),
        });
        sch.instances.push(Instance {
            symbol: "res.sym".to_owned(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
        });
        sel.sanitize(&Document::Schematic(sch));
        assert_eq!(sel.wires, [0].into_iter().collect());
        assert_eq!(sel.instances, [0].into_iter().collect());
        assert!(sel.pins.is_empty());

        sel.sanitize(&Document::Symbol(Symbol::default()));
        assert!(sel.is_empty());
        Ok(())
    }
}
