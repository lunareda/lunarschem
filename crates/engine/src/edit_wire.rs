// SPDX-License-Identifier: GPL-3.0-or-later
//! Schematic wire editing commands (`sch.wire.add`, `sch.wire.move`, `sch.wire.delete`),
//! orthogonal Manhattan routing, and T-junction wire splitting.

use ferroschem_core::{Point, Wire};
use serde_json::{Value, json};

use crate::{
    EngineError, Session, parse_bool_param, parse_point_param, parse_props_object,
    parse_required_f64_param, resolve_target_indices,
};

const COORD_EPS: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WireRoute {
    Direct,
    ManhattanH,
    ManhattanV,
}

impl WireRoute {
    fn parse(s: &str) -> Result<Self, EngineError> {
        match s {
            "direct" => Ok(Self::Direct),
            "manhattan_h" => Ok(Self::ManhattanH),
            "manhattan_v" => Ok(Self::ManhattanV),
            other => Err(EngineError::InvalidParams(format!(
                "unknown wire route `{other}` (expected direct, manhattan_h, or manhattan_v)"
            ))),
        }
    }
}

fn points_equal(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= COORD_EPS && (a.y - b.y).abs() <= COORD_EPS
}

fn point_strictly_on_segment(p: Point, a: Point, b: Point) -> bool {
    if !p.is_finite() || !a.is_finite() || !b.is_finite() {
        return false;
    }
    if points_equal(p, a) || points_equal(p, b) {
        return false;
    }
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= COORD_EPS * COORD_EPS {
        return false;
    }
    let len = len_sq.sqrt();
    let cross_dist = ((p.x - a.x) * dy - (p.y - a.y) * dx).abs() / len;
    if cross_dist > COORD_EPS {
        return false;
    }
    let t = ((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq;
    t > 0.0 && t < 1.0
}

fn route_segments(a: Point, b: Point, route: WireRoute) -> Vec<(Point, Point)> {
    if points_equal(a, b) {
        return Vec::new();
    }
    if matches!(route, WireRoute::Direct)
        || (a.x - b.x).abs() <= COORD_EPS
        || (a.y - b.y).abs() <= COORD_EPS
    {
        return vec![(a, b)];
    }
    let elbow = match route {
        WireRoute::ManhattanH => Point::new(b.x, a.y),
        WireRoute::ManhattanV => Point::new(a.x, b.y),
        WireRoute::Direct => b,
    };
    vec![(a, elbow), (elbow, b)]
}

fn split_existing_wires_at(wires: &mut Vec<Wire>, pt: Point) -> usize {
    let orig_len = wires.len();
    let mut splits = 0;
    for idx in 0..orig_len {
        let Some((a, b)) = wires.get(idx).map(|w| (w.a, w.b)) else {
            continue;
        };
        if !point_strictly_on_segment(pt, a, b) {
            continue;
        }
        let Some(props) = wires.get(idx).map(|w| w.props.clone()) else {
            continue;
        };
        if let Some(w) = wires.get_mut(idx) {
            w.b = pt;
        }
        wires.push(Wire { a: pt, b, props });
        splits += 1;
    }
    splits
}

fn split_segment_at_existing_endpoints(
    seg: (Point, Point),
    existing: &[Wire],
) -> Vec<(Point, Point)> {
    let (a, b) = seg;
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= COORD_EPS * COORD_EPS {
        return Vec::new();
    }

    let mut cuts: Vec<(f64, Point)> = Vec::new();
    for w in existing {
        for pt in [w.a, w.b] {
            if point_strictly_on_segment(pt, a, b) {
                let t = ((pt.x - a.x) * dx + (pt.y - a.y) * dy) / len_sq;
                cuts.push((t, pt));
            }
        }
    }
    cuts.sort_by(|lhs, rhs| lhs.0.total_cmp(&rhs.0));

    let mut segments = Vec::new();
    let mut curr = a;
    for (_, pt) in cuts {
        if points_equal(curr, pt) || points_equal(pt, b) {
            continue;
        }
        segments.push((curr, pt));
        curr = pt;
    }
    if !points_equal(curr, b) {
        segments.push((curr, b));
    }
    segments
}

impl Session {
    pub(crate) fn cmd_sch_wire_add(&mut self, params: &Value) -> Result<Value, EngineError> {
        if self.document.as_schematic().is_none() {
            return Err(EngineError::InvalidParams(
                "active document is not a schematic".into(),
            ));
        }

        let raw_a = parse_point_param(params, "a")?;
        let raw_b = parse_point_param(params, "b")?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let split = parse_bool_param(params, "split", true)?;
        let route_str = match params.get("route") {
            None | Some(Value::Null) => "direct",
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`route` must be a string".into()))?,
        };
        let route = WireRoute::parse(route_str)?;

        let mut base_props = parse_props_object(params, "props")?.unwrap_or_default();
        if let Some(lab_val) = params.get("lab").filter(|v| !v.is_null()) {
            let lab = lab_val
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`lab` must be a string".into()))?;
            base_props.set("lab", lab);
        }

        let a = self.snap_point(raw_a, snap)?;
        let b = self.snap_point(raw_b, snap)?;
        let routed = route_segments(a, b, route);
        if routed.is_empty() {
            return Err(EngineError::InvalidParams(
                "wire endpoints cannot be identical (zero length)".into(),
            ));
        }

        let sch = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;

        let new_segments: Vec<(Point, Point)> = if split {
            routed
                .iter()
                .flat_map(|&seg| split_segment_at_existing_endpoints(seg, &sch.wires))
                .collect()
        } else {
            routed
        };

        let mut splits = 0;
        if split {
            for &(sa, sb) in &new_segments {
                splits += split_existing_wires_at(&mut sch.wires, sa);
                splits += split_existing_wires_at(&mut sch.wires, sb);
            }
        }

        let mut added = Vec::with_capacity(new_segments.len());
        for (sa, sb) in new_segments {
            let idx = sch.wires.len();
            sch.wires.push(Wire {
                a: sa,
                b: sb,
                props: base_props.clone(),
            });
            sch.mark_wire_label(idx);
            added.push(idx);
        }
        let wire_count = sch.wires.len();

        self.selection.clear();
        self.selection.wires.extend(&added);
        self.commit_edit("Add wire", "sch.wire.add", false, 1);

        Ok(json!({
            "added": added,
            "splits": splits,
            "wire_count": wire_count,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sch_wire_move(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = self
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a schematic".into()))?
            .wires
            .len();
        let targets =
            resolve_target_indices(params, "indices", &self.selection.wires, len, "wire")?;
        let dx = parse_required_f64_param(params, "dx")?;
        let dy = parse_required_f64_param(params, "dy")?;
        let snap = parse_bool_param(params, "snap", false)?;

        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let mut updates = Vec::with_capacity(targets.len());
        for &idx in &targets {
            let wire = sch
                .wires
                .get(idx)
                .ok_or_else(|| EngineError::InvalidParams("wire index out of bounds".into()))?;
            let na = self.snap_point(Point::new(wire.a.x + dx, wire.a.y + dy), snap)?;
            let nb = self.snap_point(Point::new(wire.b.x + dx, wire.b.y + dy), snap)?;
            updates.push((idx, na, nb));
        }

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        for (idx, na, nb) in updates {
            if let Some(w) = sch_mut.wires.get_mut(idx) {
                w.a = na;
                w.b = nb;
            }
        }

        self.selection.wires = targets.clone();
        self.commit_edit("Move wires", "sch.wire.move", false, 1);

        Ok(json!({
            "moved": targets.into_iter().collect::<Vec<_>>(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_sch_wire_delete(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = self
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("active document is not a schematic".into()))?
            .wires
            .len();
        let targets =
            resolve_target_indices(params, "indices", &self.selection.wires, len, "wire")?;

        let sch_mut = self.document.as_schematic_mut().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        for &idx in targets.iter().rev() {
            sch_mut.wires.remove(idx);
        }
        let wire_count = sch_mut.wires.len();

        self.selection.wires.clear();
        self.selection.sanitize(&self.document);
        self.commit_edit("Delete wires", "sch.wire.delete", false, 1);

        Ok(json!({
            "deleted": targets.len(),
            "wire_count": wire_count,
            "revision": self.revision(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_manhattan_wires_and_auto_splits_t_junctions() -> Result<(), EngineError> {
        let mut s = Session::new();

        // Horizontal trunk wire from (0, 0) to (100, 0) with label NET1.
        let trunk = s.execute(
            "sch.wire.add",
            &json!({ "a": [2.0, 1.0], "b": [99.0, -2.0], "lab": "NET1" }),
        )?;
        assert_eq!(trunk["added"], json!([0]));
        assert_eq!(trunk["splits"], json!(0));
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));

        // Check grid snap snapped (2,1)->(0,0) and (99,-2)->(100,0).
        let sch = s
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
        assert_eq!(sch.wires[0].a, Point::new(0.0, 0.0));
        assert_eq!(sch.wires[0].b, Point::new(100.0, 0.0));

        // Manhattan-V branch from (40, 0) to (80, 60) should split trunk at (40, 0) and emit 2 segments.
        let branch = s.execute(
            "sch.wire.add",
            &json!({ "a": [40.0, 0.0], "b": [80.0, 60.0], "route": "manhattan_v" }),
        )?;
        assert_eq!(branch["splits"], json!(1));
        assert_eq!(branch["wire_count"], json!(4));

        // Trunk segments both preserve lab=NET1.
        let sch = s
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
        assert_eq!(sch.wires[0].b, Point::new(40.0, 0.0));
        assert_eq!(sch.wires[0].label(), Some("NET1"));
        assert_eq!(sch.wires[1].a, Point::new(40.0, 0.0));
        assert_eq!(sch.wires[1].b, Point::new(100.0, 0.0));
        assert_eq!(sch.wires[1].label(), Some("NET1"));

        // Drawing across an existing endpoint at (80, 60) with split=true splits the new wire too.
        let cross_end = s.execute(
            "sch.wire.add",
            &json!({ "a": [80.0, 20.0], "b": [80.0, 100.0], "snap": false }),
        )?;
        assert_eq!(cross_end["added"].as_array().map(Vec::len), Some(2));

        // Unsplit mode leaves existing wires intact.
        let no_split = s.execute(
            "sch.wire.add",
            &json!({ "a": [20.0, 0.0], "b": [20.0, 40.0], "split": false }),
        )?;
        assert_eq!(no_split["splits"], json!(0));
        Ok(())
    }

    #[test]
    fn rejects_zero_length_and_supports_move_delete_and_undo_redo() -> Result<(), EngineError> {
        let mut s = Session::new();
        assert!(matches!(
            s.execute("sch.wire.add", &json!({ "a": [2.0, 3.0], "b": [4.0, 4.0] })),
            Err(EngineError::InvalidParams(_))
        ));

        s.execute(
            "sch.wire.add",
            &json!({ "a": [0.0, 0.0], "b": [60.0, 0.0] }),
        )?;
        s.execute("sch.wire.move", &json!({ "dx": 20.0, "dy": 40.0 }))?;

        let sch = s
            .document
            .as_schematic()
            .ok_or_else(|| EngineError::InvalidParams("expected schematic".into()))?;
        assert_eq!(sch.wires[0].a, Point::new(20.0, 40.0));
        assert_eq!(sch.wires[0].b, Point::new(80.0, 40.0));

        s.execute("sch.wire.delete", &Value::Null)?;
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));

        s.execute("edit.undo", &Value::Null)?;
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
        s.execute("edit.redo", &Value::Null)?;
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
        Ok(())
    }
}
