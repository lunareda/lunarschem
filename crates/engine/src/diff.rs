// SPDX-License-Identifier: GPL-3.0-or-later
//! Deterministic structural diff between two [`Document`] snapshots.
//!
//! Used by the M6 review-before-apply staging queue (`review.rs`) so humans and
//! agents can inspect added, removed, and modified wires, instances, pins, and
//! document properties before approving a staged edit batch.

use std::collections::BTreeMap;

use ferroschem_core::{Document, Instance, Pin, Point, Properties, Wire};
use serde::Serialize;

/// Change to a single `key=value` property entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PropChange {
    pub key: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// Summary of an added or removed wire segment.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WireSummary {
    pub index: usize,
    pub a: Point,
    pub b: Point,
    pub label: Option<String>,
}

/// Summary of a wire whose endpoints stayed the same while its properties changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WireMod {
    pub before_index: usize,
    pub after_index: usize,
    pub a: Point,
    pub b: Point,
    pub prop_changes: Vec<PropChange>,
}

/// Summary of an added or removed component instance.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InstanceSummary {
    pub index: usize,
    pub name: Option<String>,
    pub symbol: String,
    pub pos: Point,
    pub rot: u16,
    pub flip: bool,
}

/// Summary of a component instance whose placement, symbol, or properties changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InstanceMod {
    pub before_index: usize,
    pub after_index: usize,
    pub name: Option<String>,
    pub symbol_before: String,
    pub symbol_after: String,
    pub moved: Option<(Point, Point)>,
    pub rotated: Option<(u16, u16)>,
    pub flipped: Option<(bool, bool)>,
    pub prop_changes: Vec<PropChange>,
}

/// Summary of an added or removed symbol pin.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PinSummary {
    pub index: usize,
    pub name: String,
    pub dir: String,
    pub pos: Point,
}

/// Summary of a symbol pin whose position, direction, or properties changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PinMod {
    pub before_index: usize,
    pub after_index: usize,
    pub name: String,
    pub moved: Option<(Point, Point)>,
    pub dir_changed: Option<(String, String)>,
    pub prop_changes: Vec<PropChange>,
}

/// Structured diff between two [`Document`] snapshots.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DocumentDiff {
    pub kind_changed: bool,
    pub added_wires: Vec<WireSummary>,
    pub removed_wires: Vec<WireSummary>,
    pub modified_wires: Vec<WireMod>,
    pub added_instances: Vec<InstanceSummary>,
    pub removed_instances: Vec<InstanceSummary>,
    pub modified_instances: Vec<InstanceMod>,
    pub added_pins: Vec<PinSummary>,
    pub removed_pins: Vec<PinSummary>,
    pub modified_pins: Vec<PinMod>,
    pub doc_prop_changes: Vec<PropChange>,
}

impl DocumentDiff {
    /// Return `true` if no tracked electrical or document-property differences exist.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.kind_changed
            && self.added_wires.is_empty()
            && self.removed_wires.is_empty()
            && self.modified_wires.is_empty()
            && self.added_instances.is_empty()
            && self.removed_instances.is_empty()
            && self.modified_instances.is_empty()
            && self.added_pins.is_empty()
            && self.removed_pins.is_empty()
            && self.modified_pins.is_empty()
            && self.doc_prop_changes.is_empty()
    }

    /// Compact one-line human summary (e.g. `"+2 instances, +3 wires, ~1 property"`).
    #[must_use]
    pub fn summary(&self) -> String {
        if self.kind_changed {
            return "document kind changed".to_owned();
        }
        let mut parts: Vec<String> = Vec::new();
        push_count(&mut parts, "+", self.added_instances.len(), "instance");
        push_count(&mut parts, "-", self.removed_instances.len(), "instance");
        push_count(&mut parts, "~", self.modified_instances.len(), "instance");
        push_count(&mut parts, "+", self.added_wires.len(), "wire");
        push_count(&mut parts, "-", self.removed_wires.len(), "wire");
        push_count(&mut parts, "~", self.modified_wires.len(), "wire");
        push_count(&mut parts, "+", self.added_pins.len(), "pin");
        push_count(&mut parts, "-", self.removed_pins.len(), "pin");
        push_count(&mut parts, "~", self.modified_pins.len(), "pin");
        push_count(&mut parts, "~", self.doc_prop_changes.len(), "doc property");
        if parts.is_empty() {
            "no changes".to_owned()
        } else {
            parts.join(", ")
        }
    }
}

fn push_count(out: &mut Vec<String>, prefix: &str, count: usize, singular: &str) {
    if count == 0 {
        return;
    }
    if count == 1 {
        out.push(format!("{prefix}1 {singular}"));
    } else if let Some(stem) = singular.strip_suffix('y') {
        out.push(format!("{prefix}{count} {stem}ies"));
    } else {
        out.push(format!("{prefix}{count} {singular}s"));
    }
}

/// Compute a deterministic structural diff between `before` and `after`.
#[must_use]
pub fn compute_document_diff(before: &Document, after: &Document) -> DocumentDiff {
    let mut diff = DocumentDiff::default();
    match (before, after) {
        (Document::Schematic(b), Document::Schematic(a)) => {
            diff_wires(&b.wires, &a.wires, &mut diff);
            diff_instances(&b.instances, &a.instances, &mut diff);
            diff.doc_prop_changes = diff_properties(&b.props, &a.props);
        }
        (Document::Symbol(b), Document::Symbol(a)) => {
            diff_pins(&b.pins, &a.pins, &mut diff);
            diff.doc_prop_changes = diff_properties(&b.props, &a.props);
        }
        _ => {
            diff.kind_changed = true;
        }
    }
    diff
}

/// Compute sorted key-by-key differences between two [`Properties`] collections.
#[must_use]
pub fn diff_properties(before: &Properties, after: &Properties) -> Vec<PropChange> {
    let mut b_map: BTreeMap<&str, &str> = BTreeMap::new();
    for (k, v) in before.iter() {
        b_map.insert(k, v);
    }
    let mut a_map: BTreeMap<&str, &str> = BTreeMap::new();
    for (k, v) in after.iter() {
        a_map.insert(k, v);
    }

    let mut changes = Vec::new();
    for (&k, &b_val) in &b_map {
        match a_map.get(k) {
            Some(&a_val) if a_val == b_val => {}
            Some(&a_val) => changes.push(PropChange {
                key: k.to_owned(),
                before: Some(b_val.to_owned()),
                after: Some(a_val.to_owned()),
            }),
            None => changes.push(PropChange {
                key: k.to_owned(),
                before: Some(b_val.to_owned()),
                after: None,
            }),
        }
    }
    for (&k, &a_val) in &a_map {
        if !b_map.contains_key(k) {
            changes.push(PropChange {
                key: k.to_owned(),
                before: None,
                after: Some(a_val.to_owned()),
            });
        }
    }
    changes.sort_by(|l, r| l.key.cmp(&r.key));
    changes
}

fn same_wire_endpoints(lhs: &Wire, rhs: &Wire) -> bool {
    (lhs.a == rhs.a && lhs.b == rhs.b) || (lhs.a == rhs.b && lhs.b == rhs.a)
}

fn is_used(flags: &[bool], idx: usize) -> bool {
    flags.get(idx).copied().unwrap_or(false)
}

fn mark_used(flags: &mut [bool], idx: usize) {
    if let Some(slot) = flags.get_mut(idx) {
        *slot = true;
    }
}

fn diff_wires(before: &[Wire], after: &[Wire], diff: &mut DocumentDiff) {
    let mut used_before = vec![false; before.len()];
    let mut used_after = vec![false; after.len()];

    // Pass 1: pair exact unchanged wires one-to-one so index shifts after deletion create no noise.
    for (bi, bw) in before.iter().enumerate() {
        if let Some((ai, _)) = after
            .iter()
            .enumerate()
            .find(|(ai, aw)| !is_used(&used_after, *ai) && *aw == bw)
        {
            mark_used(&mut used_before, bi);
            mark_used(&mut used_after, ai);
        }
    }

    // Pass 2: pair remaining wires sharing endpoints whose properties (e.g. `lab=`) changed.
    for (bi, bw) in before.iter().enumerate() {
        if is_used(&used_before, bi) {
            continue;
        }
        if let Some((ai, aw)) = after
            .iter()
            .enumerate()
            .find(|(ai, aw)| !is_used(&used_after, *ai) && same_wire_endpoints(bw, aw))
        {
            mark_used(&mut used_before, bi);
            mark_used(&mut used_after, ai);
            let prop_changes = diff_properties(&bw.props, &aw.props);
            if !prop_changes.is_empty() {
                diff.modified_wires.push(WireMod {
                    before_index: bi,
                    after_index: ai,
                    a: aw.a,
                    b: aw.b,
                    prop_changes,
                });
            }
        }
    }

    for (bi, bw) in before.iter().enumerate() {
        if !is_used(&used_before, bi) {
            diff.removed_wires.push(WireSummary {
                index: bi,
                a: bw.a,
                b: bw.b,
                label: bw.label().map(str::to_owned),
            });
        }
    }
    for (ai, aw) in after.iter().enumerate() {
        if !is_used(&used_after, ai) {
            diff.added_wires.push(WireSummary {
                index: ai,
                a: aw.a,
                b: aw.b,
                label: aw.label().map(str::to_owned),
            });
        }
    }
}

fn diff_instances(before: &[Instance], after: &[Instance], diff: &mut DocumentDiff) {
    let mut used_before = vec![false; before.len()];
    let mut used_after = vec![false; after.len()];

    // Pass 1: pair exact unchanged instances one-to-one.
    for (bi, b_inst) in before.iter().enumerate() {
        if let Some((ai, _)) = after
            .iter()
            .enumerate()
            .find(|(ai, a_inst)| !is_used(&used_after, *ai) && *a_inst == b_inst)
        {
            mark_used(&mut used_before, bi);
            mark_used(&mut used_after, ai);
        }
    }

    // Pass 2: pair remaining instances that share a non-empty designator (`name=`).
    for (bi, b_inst) in before.iter().enumerate() {
        if is_used(&used_before, bi) {
            continue;
        }
        let Some(name) = b_inst.instance_name().filter(|n| !n.is_empty()) else {
            continue;
        };
        if let Some((ai, a_inst)) = after
            .iter()
            .enumerate()
            .find(|(ai, a_inst)| !is_used(&used_after, *ai) && a_inst.instance_name() == Some(name))
        {
            mark_used(&mut used_before, bi);
            mark_used(&mut used_after, ai);
            diff.modified_instances.push(InstanceMod {
                before_index: bi,
                after_index: ai,
                name: Some(name.to_owned()),
                symbol_before: b_inst.symbol.clone(),
                symbol_after: a_inst.symbol.clone(),
                moved: (b_inst.pos != a_inst.pos).then_some((b_inst.pos, a_inst.pos)),
                rotated: (b_inst.rot != a_inst.rot)
                    .then_some((b_inst.rot.quarter_turns(), a_inst.rot.quarter_turns())),
                flipped: (b_inst.flip != a_inst.flip).then_some((b_inst.flip, a_inst.flip)),
                prop_changes: {
                    let mut changes = diff_properties(&b_inst.props, &a_inst.props);
                    if b_inst.raw_text != a_inst.raw_text {
                        changes.push(PropChange {
                            key: "(raw)".to_owned(),
                            before: b_inst.raw_text.clone(),
                            after: a_inst.raw_text.clone(),
                        });
                    }
                    changes
                },
            });
        }
    }

    for (bi, b_inst) in before.iter().enumerate() {
        if !is_used(&used_before, bi) {
            diff.removed_instances.push(InstanceSummary {
                index: bi,
                name: b_inst.instance_name().map(str::to_owned),
                symbol: b_inst.symbol.clone(),
                pos: b_inst.pos,
                rot: b_inst.rot.quarter_turns(),
                flip: b_inst.flip,
            });
        }
    }
    for (ai, a_inst) in after.iter().enumerate() {
        if !is_used(&used_after, ai) {
            diff.added_instances.push(InstanceSummary {
                index: ai,
                name: a_inst.instance_name().map(str::to_owned),
                symbol: a_inst.symbol.clone(),
                pos: a_inst.pos,
                rot: a_inst.rot.quarter_turns(),
                flip: a_inst.flip,
            });
        }
    }
}

fn diff_pins(before: &[Pin], after: &[Pin], diff: &mut DocumentDiff) {
    let mut used_before = vec![false; before.len()];
    let mut used_after = vec![false; after.len()];

    for (bi, b_pin) in before.iter().enumerate() {
        if let Some((ai, _)) = after
            .iter()
            .enumerate()
            .find(|(ai, a_pin)| !is_used(&used_after, *ai) && *a_pin == b_pin)
        {
            mark_used(&mut used_before, bi);
            mark_used(&mut used_after, ai);
        }
    }

    for (bi, b_pin) in before.iter().enumerate() {
        if is_used(&used_before, bi) || b_pin.name.is_empty() {
            continue;
        }
        if let Some((ai, a_pin)) = after
            .iter()
            .enumerate()
            .find(|(ai, a_pin)| !is_used(&used_after, *ai) && a_pin.name == b_pin.name)
        {
            mark_used(&mut used_before, bi);
            mark_used(&mut used_after, ai);
            diff.modified_pins.push(PinMod {
                before_index: bi,
                after_index: ai,
                name: a_pin.name.clone(),
                moved: (b_pin.pos != a_pin.pos).then_some((b_pin.pos, a_pin.pos)),
                dir_changed: (b_pin.dir != a_pin.dir)
                    .then_some((b_pin.dir.as_str().to_owned(), a_pin.dir.as_str().to_owned())),
                prop_changes: diff_properties(&b_pin.props, &a_pin.props),
            });
        }
    }

    for (bi, b_pin) in before.iter().enumerate() {
        if !is_used(&used_before, bi) {
            diff.removed_pins.push(PinSummary {
                index: bi,
                name: b_pin.name.clone(),
                dir: b_pin.dir.as_str().to_owned(),
                pos: b_pin.pos,
            });
        }
    }
    for (ai, a_pin) in after.iter().enumerate() {
        if !is_used(&used_after, ai) {
            diff.added_pins.push(PinSummary {
                index: ai,
                name: a_pin.name.clone(),
                dir: a_pin.dir.as_str().to_owned(),
                pos: a_pin.pos,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{PinDirection, Rotation, Schematic, Symbol};

    use super::*;

    fn mk_instance(name: &str, symbol: &str, pos: Point, val: &str) -> Instance {
        let mut props = Properties::new();
        props.set("name", name);
        props.set("value", val);
        Instance {
            symbol: symbol.to_owned(),
            pos,
            rot: Rotation::Deg0,
            flip: false,
            props,
            raw_text: None,
            embedded_symbol: None,
        }
    }

    #[test]
    fn identical_documents_produce_empty_diff() {
        let mut sch = Schematic::default();
        sch.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(40.0, 0.0),
            props: Properties::default(),
        });
        sch.instances.push(mk_instance(
            "R1",
            "devices/res.sym",
            Point::new(60.0, 0.0),
            "1k",
        ));
        let doc = Document::Schematic(sch);
        let diff = compute_document_diff(&doc, &doc);
        assert!(diff.is_empty());
        assert_eq!(diff.summary(), "no changes");
    }

    #[test]
    fn tracks_instance_modifications_despite_index_shifts_and_wire_label_edits() {
        let mut before = Schematic::default();
        before.instances.push(mk_instance(
            "R1",
            "devices/res.sym",
            Point::new(0.0, 0.0),
            "1k",
        ));
        before.instances.push(mk_instance(
            "R2",
            "devices/res.sym",
            Point::new(80.0, 0.0),
            "2k",
        ));
        before.wires.push(Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(40.0, 0.0),
            props: Properties::default(),
        });

        let mut after = Schematic::default();
        // R1 removed, R2 shifted to index 0, moved, rotated, and value edited; C1 added.
        let mut r2_after = mk_instance("R2", "devices/res.sym", Point::new(100.0, 20.0), "10k");
        r2_after.rot = Rotation::Deg90;
        after.instances.push(r2_after);
        after.instances.push(mk_instance(
            "C1",
            "devices/capa.sym",
            Point::new(140.0, 40.0),
            "1n",
        ));

        // Existing wire had `lab=VIN` attached; one new wire added.
        let mut w_labeled = Wire {
            a: Point::new(0.0, 0.0),
            b: Point::new(40.0, 0.0),
            props: Properties::default(),
        };
        w_labeled.props.set("lab", "VIN");
        after.wires.push(w_labeled);
        after.wires.push(Wire {
            a: Point::new(40.0, 0.0),
            b: Point::new(80.0, 0.0),
            props: Properties::default(),
        });
        after.props.set("author", "ferroschem");

        let diff = compute_document_diff(&Document::Schematic(before), &Document::Schematic(after));
        assert!(!diff.is_empty());
        assert_eq!(diff.removed_instances.len(), 1);
        assert_eq!(diff.removed_instances[0].name.as_deref(), Some("R1"));
        assert_eq!(diff.added_instances.len(), 1);
        assert_eq!(diff.added_instances[0].name.as_deref(), Some("C1"));
        assert_eq!(diff.modified_instances.len(), 1);
        let r2_mod = &diff.modified_instances[0];
        assert_eq!(r2_mod.name.as_deref(), Some("R2"));
        assert_eq!(
            r2_mod.moved,
            Some((Point::new(80.0, 0.0), Point::new(100.0, 20.0)))
        );
        assert_eq!(r2_mod.rotated, Some((0, 1)));
        assert_eq!(
            r2_mod.prop_changes,
            vec![PropChange {
                key: "value".to_owned(),
                before: Some("2k".to_owned()),
                after: Some("10k".to_owned()),
            }]
        );
        assert_eq!(diff.modified_wires.len(), 1);
        assert_eq!(diff.modified_wires[0].prop_changes.len(), 1);
        assert_eq!(diff.added_wires.len(), 1);
        assert_eq!(diff.doc_prop_changes.len(), 1);
        assert_eq!(
            diff.summary(),
            "+1 instance, -1 instance, ~1 instance, +1 wire, ~1 wire, ~1 doc property"
        );
    }

    #[test]
    fn tracks_symbol_pin_diffs() {
        let mut before = Symbol::default();
        before
            .pins
            .push(Pin::new("IN", PinDirection::In, Point::new(-20.0, 0.0)));
        let mut after = Symbol::default();
        after
            .pins
            .push(Pin::new("IN", PinDirection::InOut, Point::new(-20.0, 10.0)));
        after
            .pins
            .push(Pin::new("OUT", PinDirection::Out, Point::new(20.0, 0.0)));

        let diff = compute_document_diff(&Document::Symbol(before), &Document::Symbol(after));
        assert_eq!(diff.added_pins.len(), 1);
        assert_eq!(diff.added_pins[0].name, "OUT");
        assert_eq!(diff.modified_pins.len(), 1);
        assert_eq!(
            diff.modified_pins[0].dir_changed,
            Some(("in".into(), "inout".into()))
        );
        assert_eq!(diff.summary(), "+1 pin, ~1 pin");
    }
}
