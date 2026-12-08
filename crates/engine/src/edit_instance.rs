// SPDX-License-Identifier: GPL-3.0-or-later
//! Schematic instance placement, move, D4 rotate/flip, deletion, template
//! property seeding, and auto-designator numbering (`sch.instance.*`).

use std::collections::BTreeSet;

use ferroschem_core::{
    Instance, Point, Properties, Rotation, SymbolResolver, parse_template_props,
};
use serde_json::{Value, json};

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

pub(crate) fn next_auto_designator(seed: &str, existing: &[Instance]) -> String {
    let used: BTreeSet<&str> = existing
        .iter()
        .filter_map(Instance::instance_name)
        .collect();
    let (prefix, start) = split_designator_prefix(seed);
    for offset in 0..100_000_u64 {
        let candidate = format!("{prefix}{}", start.saturating_add(offset));
        if !used.contains(candidate.as_str()) {
            return candidate;
        }
    }
    format!("{prefix}{}", start.saturating_add(100_000))
}

fn build_instance_props(
    symbol: &str,
    resolver: &dyn SymbolResolver,
    user_props: Option<&Properties>,
    auto_name: bool,
    existing: &[Instance],
) -> Properties {
    let mut props = resolver
        .resolve_symbol(symbol)
        .and_then(|sym| sym.props.get("template"))
        .map(parse_template_props)
        .unwrap_or_default();

    if let Some(up) = user_props {
        for (k, v) in up.iter() {
            props.set(k, v);
        }
    }

    let user_supplied_name = user_props.is_some_and(|up| up.get("name").is_some());
    if auto_name && !user_supplied_name {
        let seed = props.get("name").filter(|s| !s.is_empty()).unwrap_or("U1");
        let unique = next_auto_designator(seed, existing);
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
        let raw_pos = parse_point_param(params, "pos")?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let pos = self.snap_point(raw_pos, snap)?;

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

        self.ensure_symbol_loaded(&symbol);
        let props = {
            let sch = self.document.as_schematic().ok_or_else(|| {
                EngineError::InvalidParams("active document is not a schematic".into())
            })?;
            let resolver = self.resolver();
            build_instance_props(
                &symbol,
                &resolver,
                user_props.as_ref(),
                auto_name,
                &sch.instances,
            )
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

        self.selection.instances = targets.clone();
        self.commit_edit("Move instances", "sch.instance.move", false, 1);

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

        self.selection.instances = targets;
        self.commit_edit("Rotate instances", "sch.instance.rotate", false, 1);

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

        self.selection.instances = targets;
        self.commit_edit("Flip instances", "sch.instance.flip", false, 1);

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

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        for &idx in targets.iter().rev() {
            sch_mut.instances.remove(idx);
        }
        let instance_count = sch_mut.instances.len();

        self.selection.instances.clear();
        self.selection.sanitize(&self.document);
        self.commit_edit("Delete instances", "sch.instance.delete", false, 1);

        Ok(json!({
            "deleted": targets.len(),
            "instance_count": instance_count,
            "revision": self.revision(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_core::transform_symbol_point;

    use super::*;

    fn session_with_resistor() -> Result<Session, EngineError> {
        let mut s = Session::new();
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/res.sym",
                "text": "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k m=1\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
            }),
        )?;
        Ok(s)
    }

    #[test]
    fn places_with_template_seeding_and_auto_designators() -> Result<(), EngineError> {
        let mut s = session_with_resistor()?;

        let r1 = s.execute(
            "sch.instance.place",
            &json!({ "symbol": "devices/res.sym", "pos": [38.0, 21.0] }),
        )?;
        assert_eq!(r1["name"], json!("R1"));
        assert_eq!(r1["pos"], json!([40.0, 20.0]));

        let r2 = s.execute(
            "sch.instance.place",
            &json!({ "symbol": "devices/res.sym", "pos": [100.0, 20.0], "props": { "value": "4.7k" } }),
        )?;
        assert_eq!(r2["name"], json!("R2"));

        let custom = s.execute(
            "sch.instance.place",
            &json!({ "symbol": "devices/res.sym", "pos": [160.0, 20.0], "props": { "name": "R_LOAD" } }),
        )?;
        assert_eq!(custom["name"], json!("R_LOAD"));

        let top_name = s.execute(
            "sch.instance.place",
            &json!({ "symbol": "devices/res.sym", "pos": [220.0, 20.0], "name": "QR1" }),
        )?;
        assert_eq!(top_name["name"], json!("QR1"));

        let sch = s
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
        assert_eq!(sch.instances[1].props.get("value"), Some("4.7k"));
        assert_eq!(sch.instances[1].props.get("m"), Some("1"));
        Ok(())
    }

    #[test]
    fn moves_rotates_flips_and_deletes_instances_accurately() -> Result<(), EngineError> {
        let mut s = session_with_resistor()?;
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": "devices/res.sym", "pos": [40.0, 40.0] }),
        )?;

        // Absolute & relative move.
        s.execute("sch.instance.move", &json!({ "pos": [82.0, 58.0] }))?;
        s.execute("sch.instance.move", &json!({ "dx": 20.0, "dy": -20.0 }))?;
        let sch = s
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
        assert_eq!(sch.instances[0].pos, Point::new(100.0, 40.0));

        // Rotate clockwise & counter-clockwise.
        s.execute("sch.instance.rotate", &json!({ "turns": 1 }))?;
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances[0].rot),
            Some(Rotation::Deg90)
        );
        s.execute("sch.instance.rotate", &json!({ "turns": -2 }))?;
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances[0].rot),
            Some(Rotation::Deg270)
        );

        // Verify exact D4 world-axis mirror across all 4 rotations and both flip states.
        let local = Point::new(10.0, 20.0);
        let origin = Point::new(0.0, 0.0);
        for q in 0..4_u16 {
            let Some(rot) = Rotation::from_quarter_turns(q) else {
                continue;
            };
            for flip in [false, true] {
                let before = transform_symbol_point(local, origin, rot, flip);
                let (rx, fx) = mirror_d4(rot, flip, "x")?;
                let after_x = transform_symbol_point(local, origin, rx, fx);
                assert_eq!(after_x, Point::new(-before.x, before.y));

                let (ry, fy) = mirror_d4(rot, flip, "y")?;
                let after_y = transform_symbol_point(local, origin, ry, fy);
                assert_eq!(after_y, Point::new(before.x, -before.y));
            }
        }

        // Flip and delete, then undo back.
        s.execute("sch.instance.flip", &json!({ "axis": "y" }))?;
        s.execute("sch.instance.delete", &Value::Null)?;
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances.len()),
            Some(0)
        );
        s.execute("edit.undo", &Value::Null)?;
        assert_eq!(
            s.document.as_schematic().map(|d| d.instances.len()),
            Some(1)
        );
        Ok(())
    }
}
