// SPDX-License-Identifier: GPL-3.0-or-later
//! Schematic wire editing commands (`sch.wire.add`, `sch.wire.move`, `sch.wire.delete`),
//! orthogonal Manhattan routing, and T-junction wire splitting.

use lunarschem_core::{Point, Wire};
use serde_json::{Value, json};

use super::placement::{EndpointSpec, endpoint_spec, resolve_pin_ref};
use super::wire_route::{Obstacles, WireElbowMode};
use crate::{
    EngineError, Session, parse_bool_param, parse_point_param, parse_props_object,
    parse_required_f64_param, resolve_target_indices,
};

const COORD_EPS: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WireRoute {
    /// Right angles that keep off every part, pin and wire in the way.
    Auto,
    Direct,
    ManhattanH,
    ManhattanV,
}

impl WireRoute {
    fn parse(s: &str) -> Result<Self, EngineError> {
        match s {
            "auto" => Ok(Self::Auto),
            "direct" => Ok(Self::Direct),
            "manhattan_h" => Ok(Self::ManhattanH),
            "manhattan_v" => Ok(Self::ManhattanV),
            other => Err(EngineError::InvalidParams(format!(
                "unknown wire route `{other}` (expected auto, direct, manhattan_h, or manhattan_v)"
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

/// The segments of a route the caller spelled out. [`WireRoute::Auto`] is planned by
/// [`Obstacles::route`] instead.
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
        WireRoute::ManhattanV => Point::new(a.x, b.y),
        _ => Point::new(b.x, a.y),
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
    /// Read wire endpoint `key` as a point or a pin reference; the flag is `true` for a pin.
    fn wire_endpoint(&self, params: &Value, key: &str) -> Result<(Point, bool), EngineError> {
        match endpoint_spec(params.get(key)) {
            EndpointSpec::Point => Ok((parse_point_param(params, key)?, false)),
            EndpointSpec::Pin(reference) => {
                let sch = self.document.as_schematic().ok_or_else(|| {
                    EngineError::InvalidParams("active document is not a schematic".into())
                })?;
                let resolver = self.resolver();
                Ok((resolve_pin_ref(sch, &resolver, &reference)?.pos, true))
            }
        }
    }

    /// The segments to draw from `a` to `b`. An automatic route joins nothing but its
    /// ends. A route the caller spelled out is kept, less any stretch that would short
    /// a part it runs through; `split: false` keeps even that.
    fn plan_wire(
        &self,
        a: Point,
        b: Point,
        route: WireRoute,
        split: bool,
    ) -> Result<Vec<(Point, Point)>, EngineError> {
        let resolver = self.resolver();
        let obstacles = Obstacles::of(&self.document, &resolver);
        if route == WireRoute::Auto {
            let path = obstacles
                .route(a, b, WireElbowMode::HorizontalFirst, self.grid_spacing)
                .ok_or_else(|| {
                    EngineError::InvalidParams(
                        "no clear way for this wire without touching another pin or wire; \
                         move a part, or draw it in steps with `route`: \"direct\""
                            .into(),
                    )
                })?;
            return Ok(path
                .iter()
                .copied()
                .zip(path.iter().copied().skip(1))
                .collect());
        }
        let segments = route_segments(a, b, route);
        if !split || obstacles.ties_edge_pins(a, b) {
            return Ok(segments);
        }
        let kept: Vec<(Point, Point)> = segments
            .iter()
            .flat_map(|&(p, q)| obstacles.cut_at_parts(p, q))
            .collect();
        if kept.is_empty() {
            return Err(EngineError::InvalidParams(
                "this wire would only short the pins of the part it runs through; \
                 use `route`: \"auto\" to join them around the part"
                    .into(),
            ));
        }
        Ok(kept)
    }

    pub(crate) fn cmd_sch_wire_add(&mut self, params: &Value) -> Result<Value, EngineError> {
        if self.document.as_schematic().is_none() {
            return Err(EngineError::InvalidParams(
                "active document is not a schematic".into(),
            ));
        }

        // Each endpoint is either coordinates or a pin reference such as `"R1:2"`.
        // A pin reference resolves to the pin's exact position and is never snapped,
        // so the wire really ends on the pin even when the pin is off the grid.
        // The pins of a PDK's parts are known only once its symbols are read.
        if ["a", "b"]
            .iter()
            .any(|end| matches!(endpoint_spec(params.get(*end)), EndpointSpec::Pin(_)))
        {
            self.ensure_all_sheet_symbols_loaded();
        }
        let (raw_a, a_on_pin) = self.wire_endpoint(params, "a")?;
        let (raw_b, b_on_pin) = self.wire_endpoint(params, "b")?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let split = parse_bool_param(params, "split", true)?;
        let route =
            match params.get("route") {
                Some(v) if !v.is_null() => WireRoute::parse(v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("`route` must be a string".into())
                })?)?,
                // A wire to a named pin finds its own way there.
                _ if a_on_pin || b_on_pin => WireRoute::Auto,
                _ => WireRoute::Direct,
            };

        let base_props = parse_props_object(params, "props")?.unwrap_or_default();
        // `lab` names the net with a label part, as the Net Label tool does
        // (see `wire_label`); it is not written on the wire.
        let lab = match params.get("lab").filter(|v| !v.is_null()) {
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| EngineError::InvalidParams("`lab` must be a string".into()))?
                    .to_owned(),
            ),
            None => None,
        };

        let a = self.snap_point(raw_a, snap && !a_on_pin)?;
        let b = self.snap_point(raw_b, snap && !b_on_pin)?;
        if points_equal(a, b) {
            return Err(EngineError::InvalidParams(
                "wire endpoints cannot be identical (zero length)".into(),
            ));
        }
        let routed = self.plan_wire(a, b, route, split)?;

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

        if let Some(lab) = lab.as_deref() {
            self.label_new_wires(&added, lab)?;
        }
        let label = lab
            .as_deref()
            .map(str::trim)
            .or_else(|| base_props.get("lab"))
            .filter(|l| !l.trim().is_empty())
            .map_or_else(|| "Add wire".to_owned(), |l| format!("Add wire ({l})"));
        self.selection.clear();
        self.selection.wires.extend(&added);
        self.commit_edit(label, "sch.wire.add", false, 1);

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

        let label = if targets.len() == 1 {
            "Delete wire".to_owned()
        } else {
            format!("Delete {} wires", targets.len())
        };
        self.selection.wires.clear();
        self.selection.sanitize(&self.document);
        self.commit_edit(label, "sch.wire.delete", false, 1);

        Ok(json!({
            "deleted": targets.len(),
            "wire_count": wire_count,
            "revision": self.revision(),
        }))
    }
}

#[cfg(test)]
mod tests;
