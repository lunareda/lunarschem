// SPDX-License-Identifier: GPL-3.0-or-later
//! Schematic instance placement, move, D4 rotate/flip, deletion, template
//! property seeding, and auto-designator numbering (`sch.instance.*`).

use std::collections::BTreeSet;

use lunarschem_core::{
    Instance, Point, Properties, Rotation, Schematic, Symbol, SymbolResolver, Wire,
    inverse_symbol_delta, parse_template_props, resolve_instance_symbol,
};
use lunarschem_netlist::SymbolRole;
use serde_json::{Value, json};

use super::placement::auto_place;
use crate::{
    EngineError, Session, parse_bool_param, parse_point_param, parse_props_object,
    parse_required_f64_param, resolve_target_indices,
};

fn split_designator_prefix(seed: &str) -> (&str, u64) {
    let digit_start = seed
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_ascii_digit())
        .last()
        .map_or(seed.len(), |(idx, _)| idx);

    if digit_start == 0 || digit_start == seed.len() {
        return (seed, 1);
    }
    let num = seed[digit_start..].parse::<u64>().unwrap_or(1).max(1);
    (&seed[..digit_start], num)
}

/// The next free name of the kind of `seed`. SPICE takes `r1` and `R1` for the same part.
pub(crate) fn next_auto_designator(seed: &str, existing: &[Instance]) -> String {
    let used: BTreeSet<String> = existing
        .iter()
        .filter_map(Instance::instance_name)
        .map(str::to_ascii_lowercase)
        .collect();
    let (prefix, start) = split_designator_prefix(seed);
    for offset in 0..100_000_u64 {
        let candidate = format!("{prefix}{}", start.saturating_add(offset));
        if !used.contains(&candidate.to_ascii_lowercase()) {
            return candidate;
        }
    }
    format!("{prefix}{}", start.saturating_add(100_000))
}

/// Another part already has `name`. Net labels and ports are not parts: their names
/// never reach the netlist, so they may repeat.
fn name_is_taken(
    name: &str,
    symbol: &str,
    existing: &[Instance],
    resolver: &dyn SymbolResolver,
) -> bool {
    let is_part = |sym: Option<&Symbol>| {
        sym.is_none_or(|sym| SymbolRole::classify(sym) == SymbolRole::Device)
    };
    is_part(resolver.resolve_symbol(symbol))
        && existing.iter().any(|inst| {
            inst.instance_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
                && is_part(resolve_instance_symbol(inst, resolver))
        })
}

/// The name a new label or port starts with: its symbol's own (`NET`, `IN`), or that name
/// numbered when the sheet uses it already. Equal names join nets, so two labels that nobody
/// has named yet would short whatever they sit on. Supplies (`global`) share a name on purpose.
fn free_net_name(sym: &Symbol, default: &str, sch: &Schematic) -> Option<String> {
    let names_a_net = matches!(
        SymbolRole::classify(sym),
        SymbolRole::Label | SymbolRole::InputPort | SymbolRole::OutputPort | SymbolRole::InOutPort
    );
    if !names_a_net || default.is_empty() || sym.props.get("global").is_some() {
        return None;
    }
    let used: BTreeSet<String> = sch
        .instances
        .iter()
        .filter_map(|inst| inst.props.get("lab"))
        .chain(sch.wires.iter().filter_map(Wire::label))
        .map(str::to_ascii_lowercase)
        .collect();
    let is_free = |name: &String| !used.contains(&name.to_ascii_lowercase());
    std::iter::once(default.to_owned())
        .chain((1..=used.len()).map(|n| format!("{default}{n}")))
        .find(is_free)
}

fn build_instance_props(
    symbol: &str,
    resolver: &dyn SymbolResolver,
    user_props: Option<&Properties>,
    auto_name: bool,
    sch: &Schematic,
) -> Properties {
    let sym = resolver.resolve_symbol(symbol);
    let mut props = sym
        .and_then(|sym| sym.props.get("template"))
        .map(parse_template_props)
        .unwrap_or_default();

    if let Some(free) =
        sym.and_then(|sym| free_net_name(sym, props.get("lab").unwrap_or_default(), sch))
    {
        props.set("lab", free);
    }

    if let Some(up) = user_props {
        for (k, v) in up.iter() {
            props.set(k, v);
        }
    }

    let user_supplied_name = user_props.is_some_and(|up| up.get("name").is_some());
    if auto_name && !user_supplied_name {
        let seed = props.get("name").filter(|s| !s.is_empty()).unwrap_or("U1");
        let unique = next_auto_designator(seed, &sch.instances);
        props.set("name", unique);
    }
    props
}

fn mirror_d4(rot: Rotation, flip: bool, axis: &str) -> Result<(Rotation, bool), EngineError> {
    let q = rot.quarter_turns();
    let next_q = match axis {
        "x" => (4 - q) % 4,
        "y" => (6 - q) % 4,
        other => {
            return Err(EngineError::InvalidParams(format!(
                "unknown flip axis `{other}` (expected \"x\" or \"y\")"
            )));
        }
    };
    let next_rot = Rotation::from_quarter_turns(next_q).unwrap_or(Rotation::Deg0);
    Ok((next_rot, !flip))
}

impl Session {
    pub(crate) fn cmd_sch_instance_place(&mut self, params: &Value) -> Result<Value, EngineError> {
        if self.document.as_schematic().is_none() {
            return Err(EngineError::InvalidParams(
                "active document is not a schematic".into(),
            ));
        }

        let symbol = params
            .get("symbol")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing non-empty string parameter `symbol`".into())
            })?
            .to_owned();
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let rot = match params.get("rot") {
            None | Some(Value::Null) => Rotation::Deg0,
            Some(v) => v
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .and_then(Rotation::from_quarter_turns)
                .ok_or_else(|| {
                    EngineError::InvalidParams("`rot` must be an integer 0..=3".into())
                })?,
        };
        let flip = parse_bool_param(params, "flip", false)?;
        let near = match params.get("near") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_str().ok_or_else(|| {
                EngineError::InvalidParams("`near` must be an instance name string".into())
            })?),
        };
        // `pos` may be left out or set to "auto": the part then goes into free space
        // (next to `near` when given) so it never lands on top of another part.
        let auto_pos = match params.get("pos") {
            None | Some(Value::Null) => true,
            Some(Value::String(s)) if s.eq_ignore_ascii_case("auto") => true,
            Some(_) => false,
        };
        if !auto_pos && near.is_some() {
            return Err(EngineError::InvalidParams(
                "`near` only applies when `pos` is \"auto\" or left out".into(),
            ));
        }
        self.ensure_symbol_loaded(&symbol);
        let pos = if auto_pos {
            let sch = self.document.as_schematic().ok_or_else(|| {
                EngineError::InvalidParams("active document is not a schematic".into())
            })?;
            // Free space as drawn, so compact helper badges leave their old room free.
            let resolver = self.display_resolver();
            let sym = resolver.resolve_symbol(&symbol);
            auto_place(sch, &resolver, sym, rot, flip, near, self.grid_spacing)?
        } else {
            self.snap_point(parse_point_param(params, "pos")?, snap)?
        };
        let auto_name = parse_bool_param(params, "auto_name", true)?;
        let mut user_props = parse_props_object(params, "props")?;
        if let Some(name_val) = params.get("name").filter(|v| !v.is_null()) {
            let explicit_name = name_val
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    EngineError::InvalidParams("`name` must be a non-empty string".into())
                })?;
            if let Some(existing) = user_props.as_ref().and_then(|p| p.get("name"))
                && existing != explicit_name
            {
                return Err(EngineError::InvalidParams(format!(
                    "conflicting instance names in `name` (`{explicit_name}`) and `props.name` (`{existing}`)"
                )));
            }
            user_props
                .get_or_insert_with(Properties::default)
                .set("name", explicit_name);
        }

        let existing_len = self
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a schematic".into()))?
            .instances
            .len();

        let next_free_name = match params.get("name_in_use").map(Value::as_str) {
            None | Some(Some("error")) => false,
            Some(Some("next")) => true,
            Some(_) => {
                return Err(EngineError::InvalidParams(
                    "`name_in_use` must be \"error\" or \"next\"".into(),
                ));
            }
        };
        let props = {
            let sch = self.document.as_schematic().ok_or_else(|| {
                EngineError::InvalidParams("active document is not a schematic".into())
            })?;
            let resolver = self.resolver();
            if let Some(props) = user_props.as_mut()
                && let Some(name) = props.get("name").map(str::to_owned)
                && name_is_taken(&name, &symbol, &sch.instances, &resolver)
            {
                let free = next_auto_designator(&name, &sch.instances);
                if !next_free_name {
                    return Err(EngineError::InvalidParams(format!(
                        "a part named `{name}` already exists; use another name such as `{free}`, or leave `name` out"
                    )));
                }
                props.set("name", free);
            }
            build_instance_props(&symbol, &resolver, user_props.as_ref(), auto_name, sch)
        };
        let label_name = props
            .get("name")
            .map(str::to_owned)
            .unwrap_or_else(|| symbol.clone());

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        sch_mut.instances.push(Instance {
            symbol: symbol.clone(),
            pos,
            rot,
            flip,
            props,
            raw_text: None,
            embedded_symbol: None,
            label_offsets: Default::default(),
            hidden_labels: Default::default(),
        });

        self.selection.clear();
        self.selection.instances.insert(existing_len);
        self.commit_edit(
            format!("Place {label_name}"),
            "sch.instance.place",
            false,
            1,
        );

        let placed_name = self
            .document
            .as_schematic()
            .and_then(|s| s.instances.get(existing_len))
            .and_then(Instance::instance_name)
            .map(str::to_owned);

        Ok(json!({
            "index": existing_len,
            "name": placed_name,
            "symbol": symbol,
            "pos": [pos.x, pos.y],
            "rot": rot.quarter_turns(),
            "flip": flip,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sch_instance_move(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = self
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a schematic".into()))?
            .instances
            .len();
        let targets = resolve_target_indices(
            params,
            "indices",
            &self.selection.instances,
            len,
            "instance",
        )?;

        let has_pos = params.get("pos").is_some_and(|v| !v.is_null());
        let has_delta = params.get("dx").is_some_and(|v| !v.is_null())
            || params.get("dy").is_some_and(|v| !v.is_null());

        if has_pos == has_delta {
            return Err(EngineError::InvalidParams(
                "provide either absolute `pos` or relative `dx`/`dy` (not both)".into(),
            ));
        }

        let updates: Vec<(usize, Point)> = if has_pos {
            if targets.len() != 1 {
                return Err(EngineError::InvalidParams(
                    "absolute `pos` move requires exactly one target instance".into(),
                ));
            }
            let raw_pos = parse_point_param(params, "pos")?;
            let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
            let snapped = self.snap_point(raw_pos, snap)?;
            targets.iter().map(|&idx| (idx, snapped)).collect()
        } else {
            let dx = parse_required_f64_param(params, "dx")?;
            let dy = parse_required_f64_param(params, "dy")?;
            let snap = parse_bool_param(params, "snap", false)?;
            let sch = self.document.as_schematic().ok_or_else(|| {
                EngineError::InvalidParams("active document is not a schematic".into())
            })?;
            let mut out = Vec::with_capacity(targets.len());
            for &idx in &targets {
                let inst = sch.instances.get(idx).ok_or_else(|| {
                    EngineError::InvalidParams("instance index out of bounds".into())
                })?;
                let next_pos =
                    self.snap_point(Point::new(inst.pos.x + dx, inst.pos.y + dy), snap)?;
                out.push((idx, next_pos));
            }
            out
        };

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        for (idx, pos) in updates {
            if let Some(inst) = sch_mut.instances.get_mut(idx) {
                inst.pos = pos;
            }
        }

        let label = instance_targets_label("Move", self.document.as_schematic(), &targets);
        self.selection.instances = targets.clone();
        self.commit_edit(label, "sch.instance.move", false, 1);

        Ok(json!({
            "moved": targets.into_iter().collect::<Vec<_>>(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sch_instance_rotate(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = self
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a schematic".into()))?
            .instances
            .len();
        let targets = resolve_target_indices(
            params,
            "indices",
            &self.selection.instances,
            len,
            "instance",
        )?;
        let turns = match params.get("turns") {
            None | Some(Value::Null) => 1_i32,
            Some(v) => v
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| {
                    EngineError::InvalidParams("`turns` must be a 32-bit integer".into())
                })?,
        };

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let mut rotated = Vec::with_capacity(targets.len());
        for &idx in &targets {
            if let Some(inst) = sch_mut.instances.get_mut(idx) {
                inst.rot = inst.rot.rotate_quarter_turns(turns);
                rotated.push(json!({ "index": idx, "rot": inst.rot.quarter_turns() }));
            }
        }

        let label = instance_targets_label("Rotate", self.document.as_schematic(), &targets);
        self.selection.instances = targets;
        self.commit_edit(label, "sch.instance.rotate", false, 1);

        Ok(json!({
            "rotated": rotated,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sch_instance_flip(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = self
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a schematic".into()))?
            .instances
            .len();
        let targets = resolve_target_indices(
            params,
            "indices",
            &self.selection.instances,
            len,
            "instance",
        )?;
        let axis = match params.get("axis") {
            None | Some(Value::Null) => "x",
            Some(v) => v.as_str().ok_or_else(|| {
                EngineError::InvalidParams("`axis` must be \"x\" or \"y\"".into())
            })?,
        };

        // Validate axis before mutating any instance.
        let _ = mirror_d4(Rotation::Deg0, false, axis)?;

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let mut flipped = Vec::with_capacity(targets.len());
        for &idx in &targets {
            if let Some(inst) = sch_mut.instances.get_mut(idx) {
                let (next_rot, next_flip) = mirror_d4(inst.rot, inst.flip, axis)?;
                inst.rot = next_rot;
                inst.flip = next_flip;
                flipped.push(json!({
                    "index": idx,
                    "rot": inst.rot.quarter_turns(),
                    "flip": inst.flip,
                }));
            }
        }

        let label = instance_targets_label("Flip", self.document.as_schematic(), &targets);
        self.selection.instances = targets;
        self.commit_edit(label, "sch.instance.flip", false, 1);

        Ok(json!({
            "flipped": flipped,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sch_instance_delete(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = self
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a schematic".into()))?
            .instances
            .len();
        let targets = resolve_target_indices(
            params,
            "indices",
            &self.selection.instances,
            len,
            "instance",
        )?;

        let label = instance_targets_label("Delete", self.document.as_schematic(), &targets);
        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        for &idx in targets.iter().rev() {
            sch_mut.instances.remove(idx);
        }
        let instance_count = sch_mut.instances.len();

        self.selection.instances.clear();
        self.selection.sanitize(&self.document);
        self.commit_edit(label, "sch.instance.delete", false, 1);

        Ok(json!({
            "deleted": targets.len(),
            "instance_count": instance_count,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sch_instance_move_label(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let inst_idx = params
            .get("instance")
            .and_then(|v| v.as_u64())
            .and_then(|n| usize::try_from(n).ok())
            .or_else(|| {
                (self.selection.instances.len() == 1)
                    .then(|| self.selection.instances.iter().next().copied())
                    .flatten()
            })
            .ok_or_else(|| {
                EngineError::InvalidParams(
                    "missing `instance` index (or single selected instance)".into(),
                )
            })?;

        let label_index = params
            .get("label_index")
            .and_then(|v| v.as_u64())
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing non-negative `label_index`".into())
            })?;

        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let grid_step = params
            .get("grid")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(self.grid_spacing);

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let inst = sch_mut
            .instances
            .get_mut(inst_idx)
            .ok_or_else(|| EngineError::InvalidParams("instance index out of bounds".into()))?;

        let new_local = if params.get("offset").is_some_and(|v| !v.is_null()) {
            let pt = parse_point_param(params, "offset")?;
            if snap {
                pt.snap_to_grid(grid_step).unwrap_or(pt)
            } else {
                pt
            }
        } else {
            let dx = parse_required_f64_param(params, "dx")?;
            let dy = parse_required_f64_param(params, "dy")?;
            let local_delta = inverse_symbol_delta(Point::new(dx, dy), inst.rot, inst.flip);
            let prev = inst
                .label_offsets
                .get(&label_index)
                .copied()
                .unwrap_or(Point::new(0.0, 0.0));
            let raw = Point::new(prev.x + local_delta.x, prev.y + local_delta.y);
            if snap {
                raw.snap_to_grid(grid_step).unwrap_or(raw)
            } else {
                raw
            }
        };

        if !new_local.is_finite() {
            return Err(EngineError::InvalidParams(
                "resulting label offset must be finite".into(),
            ));
        }

        if new_local.x.abs() <= 1e-6 && new_local.y.abs() <= 1e-6 {
            inst.label_offsets.remove(&label_index);
        } else {
            inst.label_offsets.insert(
                label_index,
                Point::new(
                    if new_local.x == 0.0 { 0.0 } else { new_local.x },
                    if new_local.y == 0.0 { 0.0 } else { new_local.y },
                ),
            );
        }

        let stored = inst
            .label_offsets
            .get(&label_index)
            .copied()
            .unwrap_or(Point::new(0.0, 0.0));

        self.commit_edit("Move component label", "sch.instance.move_label", false, 1);

        Ok(json!({
            "instance": inst_idx,
            "label_index": label_index,
            "offset": [stored.x, stored.y],
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sch_instance_reset_labels(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let inst_idx = params
            .get("instance")
            .and_then(|v| v.as_u64())
            .and_then(|n| usize::try_from(n).ok())
            .or_else(|| {
                (self.selection.instances.len() == 1)
                    .then(|| self.selection.instances.iter().next().copied())
                    .flatten()
            })
            .ok_or_else(|| {
                EngineError::InvalidParams(
                    "missing `instance` index (or single selected instance)".into(),
                )
            })?;

        let label_index = match params.get("label_index") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| {
                        EngineError::InvalidParams(
                            "`label_index` must be a non-negative integer".into(),
                        )
                    })?,
            ),
        };

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let inst = sch_mut
            .instances
            .get_mut(inst_idx)
            .ok_or_else(|| EngineError::InvalidParams("instance index out of bounds".into()))?;

        let cleared = if let Some(idx) = label_index {
            usize::from(inst.label_offsets.remove(&idx).is_some())
        } else {
            let count = inst.label_offsets.len();
            inst.label_offsets.clear();
            count
        };

        if cleared > 0 {
            self.commit_edit(
                "Reset component labels",
                "sch.instance.reset_labels",
                false,
                1,
            );
        }

        Ok(json!({
            "instance": inst_idx,
            "cleared": cleared,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sch_instance_set_label_visibility(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let inst_idx = params
            .get("instance")
            .and_then(|v| v.as_u64())
            .and_then(|n| usize::try_from(n).ok())
            .or_else(|| {
                (self.selection.instances.len() == 1)
                    .then(|| self.selection.instances.iter().next().copied())
                    .flatten()
            })
            .ok_or_else(|| {
                EngineError::InvalidParams(
                    "missing `instance` index (or single selected instance)".into(),
                )
            })?;

        let visible = params
            .get("visible")
            .and_then(Value::as_bool)
            .ok_or_else(|| EngineError::InvalidParams("missing boolean `visible`".into()))?;
        let apply_all = parse_bool_param(params, "all", false)?;

        let mut target_indices = BTreeSet::new();
        if let Some(v) = params.get("label_index").filter(|v| !v.is_null()) {
            let idx = v
                .as_u64()
                .filter(|&n| n <= u64::from(u32::MAX))
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| {
                    EngineError::InvalidParams(
                        "`label_index` must be a non-negative u32 integer".into(),
                    )
                })?;
            target_indices.insert(idx);
        }
        if let Some(arr) = params.get("label_indices").and_then(|v| v.as_array()) {
            for v in arr {
                let idx = v
                    .as_u64()
                    .filter(|&n| n <= u64::from(u32::MAX))
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| {
                        EngineError::InvalidParams(
                            "`label_indices` entries must be non-negative u32 integers".into(),
                        )
                    })?;
                target_indices.insert(idx);
            }
        }
        if target_indices.is_empty() && !(apply_all && visible) {
            return Err(EngineError::InvalidParams(
                "provide `label_index`, `label_indices`, or `all: true` with `visible: true`"
                    .into(),
            ));
        }

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let inst = sch_mut
            .instances
            .get_mut(inst_idx)
            .ok_or_else(|| EngineError::InvalidParams("instance index out of bounds".into()))?;

        let mut changed = 0usize;
        if apply_all {
            if visible {
                changed = inst.hidden_labels.len();
                inst.hidden_labels.clear();
            } else {
                for &idx in &target_indices {
                    if inst.hidden_labels.insert(idx) {
                        changed += 1;
                    }
                }
            }
        } else {
            for idx in target_indices {
                let did_change = if visible {
                    inst.hidden_labels.remove(&idx)
                } else {
                    inst.hidden_labels.insert(idx)
                };
                if did_change {
                    changed += 1;
                }
            }
        }

        let hidden_snapshot: Vec<usize> = inst.hidden_labels.iter().copied().collect();
        if changed > 0 {
            let label = if visible {
                "Show component labels"
            } else {
                "Hide component labels"
            };
            self.commit_edit(label, "sch.instance.set_label_visibility", false, 1);
        }

        Ok(json!({
            "instance": inst_idx,
            "changed": changed,
            "hidden_labels": hidden_snapshot,
            "revision": self.revision(),
        }))
    }
}

fn instance_targets_label(
    verb: &str,
    sch: Option<&lunarschem_core::Schematic>,
    targets: &std::collections::BTreeSet<usize>,
) -> String {
    if targets.len() == 1
        && let Some(&idx) = targets.first()
        && let Some(inst) = sch.and_then(|s| s.instances.get(idx))
        && let Some(name) = inst.instance_name().filter(|n| !n.is_empty())
    {
        return format!("{verb} {name}");
    }
    if targets.len() > 1 {
        format!("{verb} {} instances", targets.len())
    } else {
        format!("{verb} instance")
    }
}

#[cfg(test)]
mod tests;
