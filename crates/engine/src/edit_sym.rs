// SPDX-License-Identifier: GPL-3.0-or-later
//! Symbol pin editing commands (`sym.pin.*`) in `L2 engine`.

use std::collections::BTreeSet;

use ferroschem_core::{DEFAULT_PIN_SIZE, Pin, PinDirection, Point};
use serde_json::{Value, json};

use crate::edit_gfx::resolve_single_or_multi_indices;
use crate::{
    EngineError, Session, parse_bool_param, parse_point_param, parse_props_object,
    parse_required_f64_param, resolve_target_indices,
};

fn parse_pin_index(params: &Value, len: usize) -> Result<usize, EngineError> {
    let idx_u64 = params
        .get("index")
        .and_then(Value::as_u64)
        .ok_or_else(|| EngineError::InvalidParams("missing non-negative integer `index`".into()))?;
    let idx = usize::try_from(idx_u64)
        .map_err(|_| EngineError::InvalidParams("pin index overflow".into()))?;
    if idx >= len {
        return Err(EngineError::InvalidParams(format!(
            "pin index {idx} out of bounds (len {len})"
        )));
    }
    Ok(idx)
}

fn parse_pin_size(params: &Value, default: Point) -> Result<Point, EngineError> {
    if params.get("size").is_none_or(Value::is_null) {
        return Ok(default);
    }
    let pt = parse_point_param(params, "size")?;
    if pt.x <= 0.0 || pt.y <= 0.0 {
        return Err(EngineError::InvalidParams(
            "`size` width and height must be positive finite numbers".into(),
        ));
    }
    Ok(pt)
}

fn parse_non_empty_pin_name(params: &Value) -> Result<String, EngineError> {
    params
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            EngineError::InvalidParams("missing non-empty string parameter `name`".into())
        })
}

fn parse_pin_direction(params: &Value, default: PinDirection) -> Result<PinDirection, EngineError> {
    match params.get("dir") {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_str()
            .map(PinDirection::from_str_lossless)
            .ok_or_else(|| EngineError::InvalidParams("`dir` must be a string".into())),
    }
}

pub(crate) fn pin_to_json(index: usize, pin: &Pin) -> Value {
    json!({
        "index": index,
        "name": pin.name,
        "dir": pin.dir.as_str(),
        "pos": [pin.pos.x, pin.pos.y],
        "size": [pin.size.x, pin.size.y],
    })
}

impl Session {
    pub(crate) fn cmd_sym_pin_add(&mut self, params: &Value) -> Result<Value, EngineError> {
        if self.document.as_symbol().is_none() {
            return Err(EngineError::InvalidParams(
                "active document is not a symbol".into(),
            ));
        }

        let name = parse_non_empty_pin_name(params)?;
        let dir = parse_pin_direction(params, PinDirection::InOut)?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let pos = self.snap_point(parse_point_param(params, "pos")?, snap)?;
        let size = parse_pin_size(params, DEFAULT_PIN_SIZE)?;
        let props = parse_props_object(params, "props")?.unwrap_or_default();

        let sym = self
            .document
            .as_symbol_mut()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a symbol".into()))?;
        let index = sym.pins.len();
        let pin = Pin {
            name: name.clone(),
            dir,
            pos,
            size,
            props,
        };
        let summary = pin_to_json(index, &pin);
        sym.pins.push(pin);

        self.selection.clear();
        self.selection.pins.insert(index);
        self.commit_edit(format!("Add pin {name}"), "sym.pin.add", false, 1);

        let mut out = summary;
        out["revision"] = json!(self.revision());
        Ok(out)
    }

    pub(crate) fn cmd_sym_pin_update(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = self
            .document
            .as_symbol()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a symbol".into()))?
            .pins
            .len();
        let idx = parse_pin_index(params, len)?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;

        let existing = self
            .document
            .as_symbol()
            .and_then(|s| s.pins.get(idx))
            .ok_or_else(|| EngineError::InvalidParams("pin index out of bounds".into()))?
            .clone();

        let name = if params.get("name").is_some_and(|v| !v.is_null()) {
            parse_non_empty_pin_name(params)?
        } else {
            existing.name
        };
        let dir = parse_pin_direction(params, existing.dir)?;
        let pos = if params.get("pos").is_some_and(|v| !v.is_null()) {
            self.snap_point(parse_point_param(params, "pos")?, snap)?
        } else {
            existing.pos
        };
        let size = parse_pin_size(params, existing.size)?;
        let props = parse_props_object(params, "props")?.unwrap_or(existing.props);

        let sym = self
            .document
            .as_symbol_mut()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a symbol".into()))?;
        let updated = Pin {
            name: name.clone(),
            dir,
            pos,
            size,
            props,
        };
        let summary = pin_to_json(idx, &updated);
        if let Some(slot) = sym.pins.get_mut(idx) {
            *slot = updated;
        }
        self.commit_edit(format!("Update pin {name}"), "sym.pin.update", false, 1);

        let mut out = summary;
        out["revision"] = json!(self.revision());
        Ok(out)
    }

    pub(crate) fn cmd_sym_pin_move(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = self
            .document
            .as_symbol()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a symbol".into()))?
            .pins
            .len();
        let targets = resolve_target_indices(params, "indices", &self.selection.pins, len, "pin")?;
        let dx = parse_required_f64_param(params, "dx")?;
        let dy = parse_required_f64_param(params, "dy")?;
        let snap = parse_bool_param(params, "snap", false)?;

        let sym = self
            .document
            .as_symbol()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a symbol".into()))?;
        let mut updates = Vec::with_capacity(targets.len());
        for &idx in &targets {
            let pin = sym
                .pins
                .get(idx)
                .ok_or_else(|| EngineError::InvalidParams("pin index out of bounds".into()))?;
            let next_pos = self.snap_point(Point::new(pin.pos.x + dx, pin.pos.y + dy), snap)?;
            updates.push((idx, next_pos));
        }

        let sym_mut = self
            .document
            .as_symbol_mut()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a symbol".into()))?;
        for (idx, pos) in updates {
            if let Some(pin) = sym_mut.pins.get_mut(idx) {
                pin.pos = pos;
            }
        }
        self.selection.pins = targets.clone();
        self.commit_edit("Move pins", "sym.pin.move", false, 1);

        Ok(json!({
            "moved": targets.into_iter().collect::<Vec<_>>(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sym_pin_delete(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = self
            .document
            .as_symbol()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a symbol".into()))?
            .pins
            .len();
        let targets = resolve_single_or_multi_indices(params, &self.selection.pins, len, "pin")?;
        let sym_mut = self
            .document
            .as_symbol_mut()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a symbol".into()))?;
        for &idx in targets.iter().rev() {
            sym_mut.pins.remove(idx);
        }
        let pin_count = sym_mut.pins.len();

        self.selection.pins.clear();
        self.selection.sanitize(&self.document);
        self.commit_edit("Delete pins", "sym.pin.delete", false, 1);

        Ok(json!({
            "deleted": targets.len(),
            "pin_count": pin_count,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sym_pin_reorder(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = self
            .document
            .as_symbol()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a symbol".into()))?
            .pins
            .len();

        let new_order: Vec<usize> =
            if let Some(raw_order) = params.get("order").filter(|v| !v.is_null()) {
                let arr = raw_order.as_array().ok_or_else(|| {
                    EngineError::InvalidParams("`order` must be an array of pin indices".into())
                })?;
                if arr.len() != len {
                    return Err(EngineError::InvalidParams(format!(
                        "`order` length ({}) must equal pin count ({len})",
                        arr.len()
                    )));
                }
                let mut seen = vec![false; len];
                let mut perm = Vec::with_capacity(len);
                for item in arr {
                    let idx_u64 = item.as_u64().ok_or_else(|| {
                        EngineError::InvalidParams("`order` entries must be pin indices".into())
                    })?;
                    let idx = usize::try_from(idx_u64)
                        .map_err(|_| EngineError::InvalidParams("`order` index overflow".into()))?;
                    let Some(flag) = seen.get_mut(idx) else {
                        return Err(EngineError::InvalidParams(format!(
                            "`order` index {idx} out of bounds (len {len})"
                        )));
                    };
                    if *flag {
                        return Err(EngineError::InvalidParams(format!(
                            "`order` contains duplicate index {idx}"
                        )));
                    }
                    *flag = true;
                    perm.push(idx);
                }
                perm
            } else {
                let from_u64 = params.get("from").and_then(Value::as_u64).ok_or_else(|| {
                    EngineError::InvalidParams("provide `order` or `from` and `to`".into())
                })?;
                let to_u64 = params.get("to").and_then(Value::as_u64).ok_or_else(|| {
                    EngineError::InvalidParams("provide `order` or `from` and `to`".into())
                })?;
                let from = usize::try_from(from_u64)
                    .map_err(|_| EngineError::InvalidParams("`from` index overflow".into()))?;
                let to = usize::try_from(to_u64)
                    .map_err(|_| EngineError::InvalidParams("`to` index overflow".into()))?;
                if from >= len || to >= len {
                    return Err(EngineError::InvalidParams(format!(
                        "pin reorder indices ({from} -> {to}) out of bounds (len {len})"
                    )));
                }
                let mut perm: Vec<usize> = (0..len).collect();
                let item = perm.remove(from);
                perm.insert(to, item);
                perm
            };

        let unchanged = new_order.iter().enumerate().all(|(i, &old)| i == old);
        if unchanged {
            let names = self
                .document
                .as_symbol()
                .map(|s| s.pins.iter().map(|p| p.name.clone()).collect::<Vec<_>>())
                .unwrap_or_default();
            return Ok(json!({
                "pins": names,
                "changed": false,
                "revision": self.revision(),
            }));
        }

        let mut old_to_new = vec![0usize; len];
        for (new_idx, &old_idx) in new_order.iter().enumerate() {
            if let Some(slot) = old_to_new.get_mut(old_idx) {
                *slot = new_idx;
            }
        }

        let sym_mut = self
            .document
            .as_symbol_mut()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a symbol".into()))?;
        let old_pins = std::mem::take(&mut sym_mut.pins);
        let mut reordered = Vec::with_capacity(len);
        for old_idx in new_order {
            if let Some(pin) = old_pins.get(old_idx) {
                reordered.push(pin.clone());
            }
        }
        sym_mut.pins = reordered;

        let remapped_sel: BTreeSet<usize> = self
            .selection
            .pins
            .iter()
            .filter_map(|&old_idx| old_to_new.get(old_idx).copied())
            .collect();
        self.selection.pins = remapped_sel;
        self.commit_edit("Reorder pins", "sym.pin.reorder", false, 1);

        let names = self
            .document
            .as_symbol()
            .map(|s| s.pins.iter().map(|p| p.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default();
        Ok(json!({
            "pins": names,
            "changed": true,
            "revision": self.revision(),
        }))
    }
}
