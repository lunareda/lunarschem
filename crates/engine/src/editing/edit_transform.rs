// SPDX-License-Identifier: GPL-3.0-or-later
//! Rigid multi-object D4 transforms (`edit.rotate`, `edit.flip`), rubberband
//! wire stretching (`edit.move` with `rubberband`), and live preview geometry.

use lunarschem_core::{
    Document, Graphics, Instance, LIVE_WIRE_LABEL, Point, Properties, Rotation, Schematic,
    SymbolResolver, Wire, transform_symbol_point,
};
use lunarschem_netlist::{COORD_EPSILON, points_coincident};
use lunarschem_render::{BoundingBox, HasBounds, Transform2d};
use serde_json::{Value, json};

use super::wire_route::{Obstacles, Placement, WireElbowMode, along, l_path, on_segment, same};
use crate::selection::SelectionSet;
use crate::{
    EngineError, Session, parse_bool_param, parse_f64_param, parse_point_param,
    parse_required_f64_param,
};

/// Rubberband wire stretching mode for [`Session::cmd_edit_move`] and UI drag-move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RubberbandMode {
    #[default]
    Off,
    Straight,
    Orthogonal,
}

impl RubberbandMode {
    /// Parse `"off"`, `"straight"`, or `"orthogonal"` (case-insensitive).
    pub fn parse(raw: &str) -> Result<Self, EngineError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Ok(Self::Off),
            "straight" => Ok(Self::Straight),
            "orthogonal" | "ortho" => Ok(Self::Orthogonal),
            other => Err(EngineError::InvalidParams(format!(
                "unknown rubberband mode `{other}` (expected off, straight, or orthogonal)"
            ))),
        }
    }
}

/// Build a combined D4 `Transform2d` around `(0, 0)` from quarter turns + optional X/Y flips.
#[must_use]
pub fn compose_group_transform(rot_turns: i32, flip_x: bool, flip_y: bool) -> Transform2d {
    let rot = Rotation::Deg0.rotate_quarter_turns(rot_turns);
    let mut xform = Transform2d::new(Point::new(0.0, 0.0), rot, false);
    if flip_x {
        xform = Transform2d::new(Point::new(0.0, 0.0), Rotation::Deg0, true).compose(xform);
    }
    if flip_y {
        xform = Transform2d::new(Point::new(0.0, 0.0), Rotation::Deg180, true).compose(xform);
    }
    xform
}

/// Determine the canonical pivot point for rotating/flipping `selection` in `doc`.
///
/// If `selection` contains only a single instance (and no wires or graphics), uses that
/// instance's origin so in-place component rotation/flip feels natural. Otherwise uses
/// the bounding-box center (snapped to `grid_spacing` if `snap` is true).
#[must_use]
pub fn default_selection_pivot(
    doc: &Document,
    resolver: &dyn SymbolResolver,
    selection: &SelectionSet,
    snap: bool,
    grid_spacing: f64,
) -> Point {
    if selection.instances.len() == 1
        && selection.wires.is_empty()
        && selection.pins.is_empty()
        && selection.lines.is_empty()
        && selection.rects.is_empty()
        && selection.arcs.is_empty()
        && selection.polygons.is_empty()
        && selection.texts.is_empty()
        && let (Document::Schematic(sch), Some(&idx)) = (doc, selection.instances.first())
        && let Some(inst) = sch.instances.get(idx)
    {
        return inst.pos;
    }

    let mut acc: Option<BoundingBox> = None;
    let merge = |acc: &mut Option<BoundingBox>, b: Option<BoundingBox>| {
        if let Some(bb) = b {
            *acc = Some(match *acc {
                Some(prev) => prev.union(bb),
                None => bb,
            });
        }
    };

    let graphics = match doc {
        Document::Schematic(sch) => {
            for &idx in &selection.wires {
                if let Some(w) = sch.wires.get(idx) {
                    merge(&mut acc, w.bounds());
                }
            }
            for &idx in &selection.instances {
                if let Some(inst) = sch.instances.get(idx) {
                    let ib = lunarschem_core::resolve_instance_symbol(inst, resolver)
                        .and_then(|s| s.bounds())
                        .and_then(|sb| sb.transform(inst.pos, inst.rot, inst.flip))
                        .or_else(|| BoundingBox::from_point(inst.pos));
                    merge(&mut acc, ib);
                }
            }
            &sch.graphics
        }
        Document::Symbol(sym) => {
            for &idx in &selection.pins {
                if let Some(p) = sym.pins.get(idx) {
                    merge(&mut acc, HasBounds::bounds(p));
                }
            }
            &sym.graphics
        }
    };

    for &idx in &selection.lines {
        if let Some(item) = graphics.lines.get(idx) {
            merge(&mut acc, item.bounds());
        }
    }
    for &idx in &selection.rects {
        if let Some(item) = graphics.rects.get(idx) {
            merge(&mut acc, item.bounds());
        }
    }
    for &idx in &selection.arcs {
        if let Some(item) = graphics.arcs.get(idx) {
            merge(&mut acc, item.bounds());
        }
    }
    for &idx in &selection.polygons {
        if let Some(item) = graphics.polygons.get(idx) {
            merge(&mut acc, item.bounds());
        }
    }
    for &idx in &selection.texts {
        if let Some(item) = graphics.texts.get(idx) {
            merge(&mut acc, item.bounds());
        }
    }

    let center = acc.map_or(Point::new(0.0, 0.0), |b| b.center());
    if snap {
        center.snap_to_grid(grid_spacing).unwrap_or(center)
    } else {
        center
    }
}

fn map_point_with_xform(
    pt: Point,
    pivot: Point,
    xform: Transform2d,
    delta: Point,
    snap_grid: Option<f64>,
) -> Point {
    let moved = if xform.rot == Rotation::Deg0 && !xform.flip {
        Point::new(pt.x + delta.x, pt.y + delta.y)
    } else {
        let local = Point::new(pt.x - pivot.x, pt.y - pivot.y);
        let mapped = xform.apply_point(local);
        Point::new(pivot.x + mapped.x + delta.x, pivot.y + mapped.y + delta.y)
    };
    let clean = match snap_grid {
        Some(step) => moved.snap_to_grid(step).unwrap_or(moved),
        None => moved,
    };
    Point::new(
        if clean.x == 0.0 { 0.0 } else { clean.x },
        if clean.y == 0.0 { 0.0 } else { clean.y },
    )
}

fn collect_selection_anchors(
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
    selection: &SelectionSet,
) -> Vec<Point> {
    let mut anchors = Vec::new();
    for &idx in &selection.wires {
        if let Some(w) = sch.wires.get(idx) {
            anchors.push(w.a);
            anchors.push(w.b);
        }
    }
    for &idx in &selection.instances {
        if let Some(inst) = sch.instances.get(idx)
            && let Some(sym) = lunarschem_core::resolve_instance_symbol(inst, resolver)
        {
            for pin in &sym.pins {
                let wp = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
                if wp.is_finite() {
                    anchors.push(wp);
                }
            }
        }
    }
    anchors
}

/// A rigid move of the selection: turned about `pivot`, then shifted by `delta`.
#[derive(Debug, Clone, Copy)]
struct RigidMove {
    pivot: Point,
    xform: Transform2d,
    delta: Point,
    snap_grid: Option<f64>,
}

impl RigidMove {
    fn point(&self, pt: Point) -> Point {
        map_point_with_xform(pt, self.pivot, self.xform, self.delta, self.snap_grid)
    }

    fn part(&self, inst: &Instance) -> Placement {
        let child = Transform2d::new(
            Point::new(inst.pos.x - self.pivot.x, inst.pos.y - self.pivot.y),
            inst.rot,
            inst.flip,
        );
        let composed = self.xform.compose(child);
        let moved = Point::new(
            self.pivot.x + composed.origin.x + self.delta.x,
            self.pivot.y + composed.origin.y + self.delta.y,
        );
        let pos = match self.snap_grid {
            Some(step) => moved.snap_to_grid(step).unwrap_or(moved),
            None => moved,
        };
        (pos, composed.rot, composed.flip)
    }
}

#[derive(Debug, Clone, Default)]
struct RubberbandPlan {
    /// Updated endpoints for existing unselected wires: `(wire_idx, new_a, new_b)`.
    updates: Vec<(usize, Point, Point)>,
    /// Extra wires to append where a stretched wire turns.
    additions: Vec<Wire>,
    /// Indices of unselected wires that became zero-length and should be removed.
    degenerate: Vec<usize>,
    /// A stretched wire has no way that keeps off every other pin and wire.
    blocked: bool,
}

/// Work out where the unselected wires go that end on something being moved.
///
/// Each is planned on the sheet as it will be after the move, so a wire keeps off the
/// pins of the moved parts as well as the others, and off the wires planned before it.
fn plan_rubberband_updates(
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
    selection: &SelectionSet,
    rigid: &RigidMove,
    mode: RubberbandMode,
) -> RubberbandPlan {
    let mut plan = RubberbandPlan::default();
    if mode == RubberbandMode::Off {
        return plan;
    }
    let anchors = collect_selection_anchors(sch, resolver, selection);
    let moves = |p: Point| {
        anchors
            .iter()
            .any(|&a| points_coincident(p, a, COORD_EPSILON))
    };
    let stretched: Vec<(usize, &Wire)> = sch
        .wires
        .iter()
        .enumerate()
        .filter(|(wi, w)| !selection.wires.contains(wi) && (moves(w.a) || moves(w.b)))
        .collect();
    if stretched.is_empty() {
        return plan;
    }

    let mut obstacles = Obstacles::placed(
        sch,
        resolver,
        |idx, inst| {
            if selection.instances.contains(&idx) {
                rigid.part(inst)
            } else {
                (inst.pos, inst.rot, inst.flip)
            }
        },
        |idx, wire| {
            if selection.wires.contains(&idx) {
                Some((rigid.point(wire.a), rigid.point(wire.b)))
            } else {
                (!moves(wire.a) && !moves(wire.b)).then_some((wire.a, wire.b))
            }
        },
    );
    // The ends that stay are still where they were, whatever way their wire takes.
    for (_, wire) in &stretched {
        for end in [wire.a, wire.b].into_iter().filter(|&p| !moves(p)) {
            obstacles.add_wire(end, end);
        }
    }

    let joints = wire_joints(sch, resolver);
    for (wi, wire) in stretched {
        // Start from the end that stays, so the first piece keeps its direction.
        let from_a = !moves(wire.a);
        let (first, last) = if from_a {
            (wire.a, wire.b)
        } else {
            (wire.b, wire.a)
        };
        let Some(path) = stretch_wire(first, last, &joints, &moves, rigid, &obstacles, mode) else {
            plan.blocked = true;
            continue;
        };
        let mut pieces = path.iter().copied().zip(path.iter().copied().skip(1));
        let Some((a, b)) = pieces.next() else {
            plan.degenerate.push(wi);
            continue;
        };
        obstacles.add_wire(a, b);
        plan.updates
            .push(if from_a { (wi, a, b) } else { (wi, b, a) });
        for (a, b) in pieces {
            obstacles.add_wire(a, b);
            plan.additions.push(Wire {
                a,
                b,
                props: clone_jog_props(&wire.props),
            });
        }
    }
    plan
}

/// Every point where something can join a wire half way: all pins and wire ends.
fn wire_joints(sch: &Schematic, resolver: &dyn SymbolResolver) -> Vec<Point> {
    let pins = sch.instances.iter().flat_map(|inst| {
        lunarschem_core::resolve_instance_symbol(inst, resolver)
            .into_iter()
            .flat_map(|sym| &sym.pins)
            .map(|pin| transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip))
    });
    pins.chain(sch.wires.iter().flat_map(|w| [w.a, w.b]))
        .filter(|p| p.is_finite())
        .collect()
}

/// The corners of a wire after the move, starting at `first`; `None` when it is blocked.
///
/// What already joined the wire half way stays joined: the wire is taken from joint to
/// joint. A stretch between two joints that stay is left alone, and one that has an end
/// on something moved is planned again.
fn stretch_wire(
    first: Point,
    last: Point,
    joints: &[Point],
    moves: &impl Fn(Point) -> bool,
    rigid: &RigidMove,
    obstacles: &Obstacles<'_>,
    mode: RubberbandMode,
) -> Option<Vec<Point>> {
    let mut stops: Vec<Point> = joints
        .iter()
        .copied()
        .filter(|&p| on_segment(p, first, last) && !same(p, first) && !same(p, last))
        .collect();
    stops.sort_by(|p, q| along(*p, first, last).total_cmp(&along(*q, first, last)));
    stops.dedup_by(|p, q| same(*p, *q));
    stops.push(last);

    let elbow = if (first.x - last.x).abs() <= COORD_EPSILON {
        WireElbowMode::VerticalFirst
    } else {
        WireElbowMode::HorizontalFirst
    };
    let was_diagonal =
        (first.x - last.x).abs() > COORD_EPSILON && (first.y - last.y).abs() > COORD_EPSILON;
    let mut from_moves = moves(first);
    let mut from = if from_moves {
        rigid.point(first)
    } else {
        first
    };
    let mut path = vec![from];
    for stop in stops {
        let stop_moves = moves(stop);
        let to = if stop_moves { rigid.point(stop) } else { stop };
        let stays = !from_moves && !stop_moves;
        // Carried along whole, slanted before, or asked to be straight: a straight
        // line will do while it joins nothing on its way.
        let may_be_straight =
            (from_moves && stop_moves) || was_diagonal || mode == RubberbandMode::Straight;
        if same(from, to) {
            // The stretch closed up.
        } else if stays || (may_be_straight && obstacles.is_free(from, to)) {
            path.push(to);
        } else {
            let grid = rigid.snap_grid.unwrap_or(0.0);
            let routed = obstacles
                .route(from, to, elbow, grid)
                .or_else(|| {
                    obstacles
                        .draw(from, to, elbow, grid)
                        .and_then(|mut parts| parts.pop())
                })
                .unwrap_or_else(|| l_path(from, to, elbow));
            path.extend(routed.into_iter().skip(1));
        }
        (from, from_moves) = (to, stop_moves);
    }
    Some(path)
}

fn clone_jog_props(src: &Properties) -> Properties {
    let mut out = Properties::new();
    for key in ["lab", LIVE_WIRE_LABEL] {
        if let Some(value) = src.get(key) {
            out.set(key, value);
        }
    }
    out
}

/// Pure read-only preview of rubberband wire segments for `L4 ui-egui` drag-move & modal move.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn preview_rubberband_wires(
    doc: &Document,
    resolver: &dyn SymbolResolver,
    selection: &SelectionSet,
    pivot: Point,
    rot_turns: i32,
    flip_x: bool,
    flip_y: bool,
    dx: f64,
    dy: f64,
    snap_grid: Option<f64>,
    mode: RubberbandMode,
) -> Vec<(Point, Point)> {
    let Document::Schematic(sch) = doc else {
        return Vec::new();
    };
    let rigid = RigidMove {
        pivot,
        xform: compose_group_transform(rot_turns, flip_x, flip_y),
        delta: Point::new(dx, dy),
        snap_grid,
    };
    let plan = plan_rubberband_updates(sch, resolver, selection, &rigid, mode);
    let mut segs = Vec::with_capacity(plan.updates.len() + plan.additions.len());
    for &(_, a, b) in &plan.updates {
        segs.push((a, b));
    }
    for w in &plan.additions {
        segs.push((w.a, w.b));
    }
    segs
}

fn apply_transform_to_graphics(
    g: &mut Graphics,
    selection: &SelectionSet,
    pivot: Point,
    xform: Transform2d,
    delta: Point,
    snap_grid: Option<f64>,
) -> Result<(), EngineError> {
    let map = |pt: Point| map_point_with_xform(pt, pivot, xform, delta, snap_grid);

    for &idx in &selection.lines {
        let line = g
            .lines
            .get_mut(idx)
            .ok_or_else(|| EngineError::InvalidParams("selected line out of bounds".into()))?;
        line.a = map(line.a);
        line.b = map(line.b);
    }
    for &idx in &selection.rects {
        let rect = g
            .rects
            .get_mut(idx)
            .ok_or_else(|| EngineError::InvalidParams("selected rect out of bounds".into()))?;
        rect.a = map(rect.a);
        rect.b = map(rect.b);
    }
    for &idx in &selection.arcs {
        let arc = g
            .arcs
            .get_mut(idx)
            .ok_or_else(|| EngineError::InvalidParams("selected arc out of bounds".into()))?;
        arc.center = map(arc.center);
        arc.start_angle = xform.apply_arc_start_angle(arc.start_angle, arc.arc_angle);
    }
    for &idx in &selection.polygons {
        let poly = g
            .polygons
            .get_mut(idx)
            .ok_or_else(|| EngineError::InvalidParams("selected polygon out of bounds".into()))?;
        for pt in &mut poly.points {
            *pt = map(*pt);
        }
    }
    for &idx in &selection.texts {
        let text = g
            .texts
            .get_mut(idx)
            .ok_or_else(|| EngineError::InvalidParams("selected text out of bounds".into()))?;
        text.pos = map(text.pos);
        let (nr, nf) = xform.apply_text_orient(text.rot, text.flip);
        text.rot = nr;
        text.flip = nf;
    }
    Ok(())
}

impl Session {
    /// Execute a combined move + optional D4 rigid transform + optional rubberband wire stretch.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn execute_move_transform_rubberband(
        &mut self,
        dx: f64,
        dy: f64,
        snap: bool,
        rot_turns: i32,
        flip_x: bool,
        flip_y: bool,
        explicit_pivot: Option<Point>,
        rubberband: RubberbandMode,
        history_label: &str,
        history_cmd_id: &str,
    ) -> Result<Value, EngineError> {
        if self.selection.is_empty() {
            return Err(EngineError::InvalidParams(
                "nothing selected to transform or move".into(),
            ));
        }

        let snap_grid = snap.then_some(self.grid_spacing);
        let xform = compose_group_transform(rot_turns, flip_x, flip_y);
        let delta = if snap {
            self.snap_point(Point::new(dx, dy), true)?
        } else {
            Point::new(dx, dy)
        };

        let pivot = match explicit_pivot {
            Some(p) => p,
            None => {
                let resolver = self.resolver();
                default_selection_pivot(
                    &self.document,
                    &resolver,
                    &self.selection,
                    snap,
                    self.grid_spacing,
                )
            }
        };

        let rigid = RigidMove {
            pivot,
            xform,
            delta,
            snap_grid,
        };
        let rubberband_plan = if let Document::Schematic(sch) = &self.document {
            let resolver = self.resolver();
            Some(plan_rubberband_updates(
                sch,
                &resolver,
                &self.selection,
                &rigid,
                rubberband,
            ))
        } else {
            None
        };
        if rubberband_plan.as_ref().is_some_and(|plan| plan.blocked) {
            return Err(EngineError::InvalidParams(
                "a wire of the moved part has no clear way here without touching another pin or wire; \
                 move it somewhere else, or turn rubberband off"
                    .into(),
            ));
        }

        // Validate indices before mutating.
        let sel = self.selection.clone();
        match &self.document {
            Document::Schematic(sch) => {
                for &idx in &sel.wires {
                    if idx >= sch.wires.len() {
                        return Err(EngineError::InvalidParams(
                            "selected wire out of bounds".into(),
                        ));
                    }
                }
                for &idx in &sel.instances {
                    if idx >= sch.instances.len() {
                        return Err(EngineError::InvalidParams(
                            "selected instance out of bounds".into(),
                        ));
                    }
                }
            }
            Document::Symbol(sym) => {
                for &idx in &sel.pins {
                    if idx >= sym.pins.len() {
                        return Err(EngineError::InvalidParams(
                            "selected pin out of bounds".into(),
                        ));
                    }
                }
            }
        }

        let map = |pt: Point| rigid.point(pt);
        let mut stretched_wires = 0usize;
        let mut added_wires = 0usize;

        match &mut self.document {
            Document::Schematic(sch) => {
                for &idx in &sel.wires {
                    if let Some(w) = sch.wires.get_mut(idx) {
                        w.a = map(w.a);
                        w.b = map(w.b);
                    }
                }
                for &idx in &sel.instances {
                    if let Some(inst) = sch.instances.get_mut(idx) {
                        (inst.pos, inst.rot, inst.flip) = rigid.part(inst);
                    }
                }
                apply_transform_to_graphics(
                    &mut sch.graphics,
                    &sel,
                    pivot,
                    xform,
                    delta,
                    snap_grid,
                )?;

                if let Some(plan) = rubberband_plan {
                    for (wi, na, nb) in plan.updates {
                        if let Some(w) = sch.wires.get_mut(wi) {
                            w.a = na;
                            w.b = nb;
                            stretched_wires += 1;
                        }
                    }
                    for w in plan.additions {
                        sch.wires.push(w);
                        added_wires += 1;
                    }
                    // Remove degenerate unselected wires in descending order and remap selected wire indices.
                    if !plan.degenerate.is_empty() {
                        let mut deg = plan.degenerate;
                        deg.sort_unstable();
                        deg.dedup();
                        for &wi in deg.iter().rev() {
                            if wi < sch.wires.len() {
                                sch.wires.remove(wi);
                            }
                        }
                        self.selection.wires = self
                            .selection
                            .wires
                            .iter()
                            .copied()
                            .map(|idx| {
                                let shift = deg.iter().filter(|&&d| d < idx).count();
                                idx.saturating_sub(shift)
                            })
                            .collect();
                    }
                }
            }
            Document::Symbol(sym) => {
                for &idx in &sel.pins {
                    if let Some(pin) = sym.pins.get_mut(idx) {
                        pin.pos = map(pin.pos);
                    }
                }
                apply_transform_to_graphics(
                    &mut sym.graphics,
                    &sel,
                    pivot,
                    xform,
                    delta,
                    snap_grid,
                )?;
            }
        }

        self.commit_edit(history_label, history_cmd_id, false, 1);

        Ok(json!({
            "moved_wires": sel.wires.len(),
            "moved_instances": sel.instances.len(),
            "moved_pins": sel.pins.len(),
            "moved_lines": sel.lines.len(),
            "moved_rects": sel.rects.len(),
            "moved_arcs": sel.arcs.len(),
            "moved_polygons": sel.polygons.len(),
            "moved_texts": sel.texts.len(),
            "stretched_wires": stretched_wires,
            "added_wires": added_wires,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_edit_rotate(&mut self, params: &Value) -> Result<Value, EngineError> {
        let turns = match params.get("quarter_turns").or_else(|| params.get("turns")) {
            None | Some(Value::Null) => 1_i32,
            Some(v) => v
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| {
                    EngineError::InvalidParams("`quarter_turns` must be an integer".into())
                })?,
        };
        let snap = parse_bool_param(params, "snap", false)?;
        let pivot = if params.get("pivot").is_some_and(|v| !v.is_null()) {
            Some(parse_point_param(params, "pivot")?)
        } else {
            None
        };
        let label = self.selection_action_label("Rotate");
        self.execute_move_transform_rubberband(
            0.0,
            0.0,
            snap,
            turns,
            false,
            false,
            pivot,
            RubberbandMode::Off,
            &label,
            "edit.rotate",
        )
    }

    pub(crate) fn cmd_edit_flip(&mut self, params: &Value) -> Result<Value, EngineError> {
        let axis = match params.get("axis") {
            None | Some(Value::Null) => "x",
            Some(v) => v.as_str().ok_or_else(|| {
                EngineError::InvalidParams("`axis` must be \"x\" or \"y\"".into())
            })?,
        };
        let (flip_x, flip_y) = match axis {
            "x" => (true, false),
            "y" => (false, true),
            other => {
                return Err(EngineError::InvalidParams(format!(
                    "unknown flip axis `{other}` (expected \"x\" or \"y\")"
                )));
            }
        };
        let snap = parse_bool_param(params, "snap", false)?;
        let pivot = if params.get("pivot").is_some_and(|v| !v.is_null()) {
            Some(parse_point_param(params, "pivot")?)
        } else {
            None
        };
        let label = self.selection_action_label("Flip");
        self.execute_move_transform_rubberband(
            0.0,
            0.0,
            snap,
            0,
            flip_x,
            flip_y,
            pivot,
            RubberbandMode::Off,
            &label,
            "edit.flip",
        )
    }

    pub(crate) fn cmd_edit_move_full(&mut self, params: &Value) -> Result<Value, EngineError> {
        let dx = parse_required_f64_param(params, "dx")?;
        let dy = parse_required_f64_param(params, "dy")?;
        let snap = parse_bool_param(params, "snap", false)?;
        let rubberband = match params.get("rubberband") {
            None | Some(Value::Null) => RubberbandMode::Off,
            Some(v) => {
                let s = v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("`rubberband` must be a string".into())
                })?;
                RubberbandMode::parse(s)?
            }
        };
        let rot_turns = match params.get("rot") {
            None | Some(Value::Null) => 0_i32,
            Some(v) => v
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| EngineError::InvalidParams("`rot` must be an integer".into()))?,
        };
        let flip_x = parse_bool_param(params, "flip_x", false)?;
        let flip_y = parse_bool_param(params, "flip_y", false)?;
        let pivot = if params.get("pivot").is_some_and(|v| !v.is_null()) {
            Some(parse_point_param(params, "pivot")?)
        } else {
            None
        };
        let _ = parse_f64_param(params, "dx", 0.0)?;
        let label = self.selection_action_label("Move");
        self.execute_move_transform_rubberband(
            dx,
            dy,
            snap,
            rot_turns,
            flip_x,
            flip_y,
            pivot,
            rubberband,
            &label,
            "edit.move",
        )
    }
}
