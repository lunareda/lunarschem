// SPDX-License-Identifier: GPL-3.0-or-later
//! Naming a net on the sheet: `sch.wire.label`, and the `lab` option of
//! `sch.wire.add`.
//!
//! A net is named on the sheet in one way only: a label part, the one the
//! Net Label tool places (`devices/lab_pin.sym`, turned and mirrored as the
//! tool leaves it by default), set to the name. Both commands place that part
//! through `sch.instance.place`, as the tool does, on the middle of the wire
//! (moved along it onto the grid), and neither writes `lab` on the wire
//! itself: a name kept there as well would stay behind when the label is
//! renamed. When the net already has the name (from a label placed before,
//! or a ground or supply part), no second label is placed, so a net drawn in
//! several `add_wire` calls is labelled once.

use lunarschem_core::{Point, Schematic};
use lunarschem_netlist::{ConnectivityGraph, extract_connectivity};
use serde_json::{Value, json};

use crate::{EngineError, Session};

/// The part the Net Label tool places.
pub(crate) const NET_LABEL_SYMBOL: &str = "devices/lab_pin.sym";

impl Session {
    /// `sch.wire.label`: name the net of wire `index`. With `lab`, the net is
    /// given that name unless it has it already. Without, the label already on
    /// the net is found, or a new one with the part's default name is placed,
    /// for the user to rename. The label ends up selected either way.
    pub(crate) fn cmd_sch_wire_label(&mut self, params: &Value) -> Result<Value, EngineError> {
        let index = params
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|i| usize::try_from(i).ok())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing integer parameter `index`".into())
            })?;
        let lab = match params.get("lab").filter(|v| !v.is_null()) {
            Some(v) => Some(
                v.as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        EngineError::InvalidParams("`lab` must be a non-empty string".into())
                    })?
                    .to_owned(),
            ),
            None => None,
        };
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        if index >= sch.wires.len() {
            return Err(EngineError::InvalidParams(format!(
                "no wire {index} (the schematic has {})",
                sch.wires.len()
            )));
        }
        let (net, existing) = self.net_label_of(&[index]);
        let named_already = lab.as_deref().is_none_or(|l| net.as_deref() == Some(l));
        if named_already && (existing.is_some() || lab.is_some()) {
            if let Some(found) = existing {
                self.selection.clear();
                self.selection.instances.insert(found);
            }
            return Ok(json!({ "instance": existing, "placed": false, "net": net }));
        }
        let placed = self.place_net_label(&[index], lab.as_deref())?;
        let shown = lab.as_deref().unwrap_or("net label");
        self.commit_edit(format!("Add {shown}"), "sch.wire.label", false, 1);
        Ok(json!({ "instance": placed, "placed": true, "net": lab.or(net) }))
    }

    /// For `sch.wire.add`: name the net of the wires just added (`added`)
    /// `lab` with a label part, unless it already has that name. Runs inside
    /// the caller's edit, so it adds no undo step of its own.
    pub(crate) fn label_new_wires(
        &mut self,
        added: &[usize],
        lab: &str,
    ) -> Result<(), EngineError> {
        let lab = lab.trim();
        if lab.is_empty() {
            return Ok(());
        }
        let (net, _) = self.net_label_of(added);
        if net.as_deref() == Some(lab) {
            return Ok(());
        }
        self.place_net_label(added, Some(lab)).map(|_| ())
    }

    /// Place the Net Label tool's part on the longest of `wires`, without an
    /// undo step of its own; returns its instance index.
    fn place_net_label(
        &mut self,
        wires: &[usize],
        lab: Option<&str>,
    ) -> Result<usize, EngineError> {
        let spot = self
            .document
            .as_schematic()
            .and_then(|sch| label_spot(sch, wires, self.grid_spacing))
            .ok_or_else(|| EngineError::InvalidParams("no wire to label".into()))?;
        let mut params = json!({
            "symbol": NET_LABEL_SYMBOL,
            "pos": [spot.x, spot.y],
            "rot": 0,
            "flip": false,
            "snap": false,
            "name_in_use": "next",
        });
        if let (Some(lab), Some(obj)) = (lab, params.as_object_mut()) {
            obj.insert("props".to_owned(), json!({ "lab": lab }));
        }
        let in_batch = std::mem::replace(&mut self.in_batch, true);
        let placed = self.cmd_sch_instance_place(&params);
        self.in_batch = in_batch;
        placed?;
        let count = self
            .document
            .as_schematic()
            .map_or(0, |sch| sch.instances.len());
        Ok(count.saturating_sub(1))
    }

    /// The net of `wires` and a label part already on it, if any.
    fn net_label_of(&mut self, wires: &[usize]) -> (Option<String>, Option<usize>) {
        self.ensure_all_sheet_symbols_loaded();
        let Some(sch) = self.document.as_schematic() else {
            return (None, None);
        };
        let resolver = self.resolver();
        let Ok(graph) = extract_connectivity(sch, &resolver) else {
            return (None, None);
        };
        let Some(net) = wires
            .iter()
            .find_map(|&i| graph.net_for_wire(i))
            .map(str::to_owned)
        else {
            return (None, None);
        };
        let label = label_on_net(sch, &graph, &net, |inst| {
            lunarschem_core::resolve_instance_symbol(inst, &resolver)
                .and_then(|sym| sym.props.get("type"))
                .is_some_and(|t| t == "label")
        });
        (Some(net), label)
    }
}

/// The first label part (by `is_label`) with a pin on `net`.
fn label_on_net(
    sch: &Schematic,
    graph: &ConnectivityGraph,
    net: &str,
    is_label: impl Fn(&lunarschem_core::Instance) -> bool,
) -> Option<usize> {
    graph
        .pin_to_net
        .iter()
        .filter(|(_, n)| n.as_str() == net)
        .map(|(&(inst, _), _)| inst)
        .find(|&inst| sch.instances.get(inst).is_some_and(&is_label))
}

/// The middle of the longest of `wires`, moved along the wire onto the grid
/// when that keeps it on the wire.
fn label_spot(sch: &Schematic, wires: &[usize], grid: f64) -> Option<Point> {
    let wire = wires
        .iter()
        .filter_map(|&i| sch.wires.get(i))
        .max_by(|a, b| length(a.a, a.b).total_cmp(&length(b.a, b.b)))?;
    let (a, b) = (wire.a, wire.b);
    let mid = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    if !(grid.is_finite() && grid > 0.0) {
        return Some(mid);
    }
    let on_grid = |v: f64| (v / grid).round() * grid;
    let within = |v: f64, lo: f64, hi: f64| v >= lo.min(hi) && v <= lo.max(hi);
    let snapped = if (a.y - b.y).abs() < f64::EPSILON {
        Point::new(on_grid(mid.x), mid.y)
    } else if (a.x - b.x).abs() < f64::EPSILON {
        Point::new(mid.x, on_grid(mid.y))
    } else {
        mid
    };
    let kept = within(snapped.x, a.x, b.x) && within(snapped.y, a.y, b.y);
    Some(if kept { snapped } else { mid })
}

fn length(a: Point, b: Point) -> f64 {
    let l = (b.x - a.x).hypot(b.y - a.y);
    if l.is_finite() { l } else { 0.0 }
}
