// SPDX-License-Identifier: GPL-3.0-or-later
//! Multi-net color-coded highlighting (`net.highlight.*`) and cross-sheet
//! propagation across `hier.descend` and `hier.ascend`.

use std::collections::{BTreeMap, BTreeSet};

use ferroschem_core::{Schematic, SymbolResolver};
use ferroschem_netlist::{ConnectivityGraph, expand_label, extract_connectivity};
use serde_json::{Value, json};

use crate::{EngineError, Session};

/// Number of distinct highlight color slots (`0..8`).
pub const HIGHLIGHT_PALETTE_LEN: u8 = 8;

fn expand_signal_set(name: &str) -> BTreeSet<String> {
    expand_label(name)
        .map(|e| e.items.into_iter().collect())
        .unwrap_or_else(|_| [name.to_owned()].into_iter().collect())
}

fn nets_share_signal(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let sa = expand_signal_set(a);
    let sb = expand_signal_set(b);
    !sa.is_disjoint(&sb)
}

fn pin_matches_port(pin_name: &str, port_name: &str) -> bool {
    pin_name == port_name || nets_share_signal(pin_name, port_name)
}

/// Propagate parent `highlighted_nets` into a descended child sheet through instance `inst_idx`
/// (matching port names + bus bits and global nets).
#[must_use]
pub(crate) fn propagate_highlights_on_descend(
    parent_sch: &Schematic,
    resolver: &dyn SymbolResolver,
    parent_highlights: &BTreeMap<String, u8>,
    inst_idx: usize,
    child_sch: &Schematic,
) -> BTreeMap<String, u8> {
    let mut out = BTreeMap::new();
    if parent_highlights.is_empty() {
        return out;
    }
    let Ok(parent_graph) = extract_connectivity(parent_sch, resolver) else {
        return out;
    };
    let Ok(child_graph) = extract_connectivity(child_sch, resolver) else {
        return out;
    };

    // 1. Propagate global nets directly.
    for (p_net_name, &color) in parent_highlights {
        if let Some(p_net) = parent_graph.net(p_net_name)
            && p_net.is_global
            && let Some(c_net) = child_graph.net(p_net_name)
            && c_net.is_global
        {
            out.insert(c_net.name.clone(), color);
        }
    }

    // 2. Map pins on `inst_idx` to child sheet ports.
    let mut inst_pins: Vec<(String, String)> = Vec::new();
    for (&(ii, pi), net_name) in &parent_graph.pin_to_net {
        if ii == inst_idx
            && let Some(net) = parent_graph.net(net_name)
            && let Some(pr) = net
                .device_pins
                .iter()
                .find(|p| p.instance_index == inst_idx && p.pin_index == pi)
        {
            inst_pins.push((pr.pin_name.clone(), net_name.clone()));
        }
    }

    for (pin_name, parent_net_name) in &inst_pins {
        let Some(&color) = parent_highlights
            .iter()
            .find(|(hl_net, _)| nets_share_signal(hl_net, parent_net_name))
            .map(|(_, c)| c)
        else {
            continue;
        };

        for port in &child_graph.ports {
            if pin_matches_port(pin_name, &port.name) {
                out.entry(port.net.clone()).or_insert(color);
            }
        }
    }

    out
}

/// Propagate child sheet highlighted port/global nets back up to the parent sheet on `hier.ascend`.
#[must_use]
pub(crate) fn propagate_highlights_on_ascend(
    parent_sch: &Schematic,
    resolver: &dyn SymbolResolver,
    parent_inst_idx: usize,
    child_sch: &Schematic,
    child_highlights: &BTreeMap<String, u8>,
    mut parent_highlights: BTreeMap<String, u8>,
) -> BTreeMap<String, u8> {
    if child_highlights.is_empty() {
        return parent_highlights;
    }
    let Ok(parent_graph) = extract_connectivity(parent_sch, resolver) else {
        return parent_highlights;
    };
    let Ok(child_graph) = extract_connectivity(child_sch, resolver) else {
        return parent_highlights;
    };

    // 1. Propagate highlighted global nets back up.
    for (c_net_name, &color) in child_highlights {
        if let Some(c_net) = child_graph.net(c_net_name)
            && c_net.is_global
            && let Some(p_net) = parent_graph.net(c_net_name)
            && p_net.is_global
        {
            parent_highlights.entry(p_net.name.clone()).or_insert(color);
        }
    }

    // 2. Propagate highlighted child port nets back to connected parent nets on `parent_inst_idx`.
    let parent_inst_pins = collect_instance_pins(&parent_graph, parent_inst_idx);
    for port in &child_graph.ports {
        let Some(&color) = child_highlights
            .iter()
            .find(|(hl_net, _)| nets_share_signal(hl_net, &port.net))
            .map(|(_, c)| c)
        else {
            continue;
        };
        for (pin_name, parent_net_name) in &parent_inst_pins {
            if pin_matches_port(pin_name, &port.name) {
                parent_highlights
                    .entry(parent_net_name.clone())
                    .or_insert(color);
            }
        }
    }

    parent_highlights
}

fn collect_instance_pins(graph: &ConnectivityGraph, inst_idx: usize) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for net in graph.nets.values() {
        for pr in &net.device_pins {
            if pr.instance_index == inst_idx {
                out.push((pr.pin_name.clone(), net.name.clone()));
            }
        }
    }
    out
}

impl Session {
    /// Active highlighted net -> color index (`0..8`) map for the current sheet.
    #[must_use]
    pub const fn highlighted_nets(&self) -> &BTreeMap<String, u8> {
        &self.highlighted_nets
    }

    pub(crate) fn cmd_net_highlight_add(&mut self, params: &Value) -> Result<Value, EngineError> {
        let net = params
            .get("net")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing non-empty string parameter `net`".into())
            })?
            .to_owned();

        let explicit_color = match params.get("color") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let raw = v.as_u64().ok_or_else(|| {
                    EngineError::InvalidParams("`color` must be a non-negative integer".into())
                })?;
                let c = u8::try_from(raw % u64::from(HIGHLIGHT_PALETTE_LEN)).unwrap_or(0);
                Some(c)
            }
        };

        let color = if let Some(c) = explicit_color {
            self.highlighted_nets.insert(net.clone(), c);
            c
        } else if let Some(&existing) = self.highlighted_nets.get(&net) {
            existing
        } else {
            let c = self.next_highlight_color % HIGHLIGHT_PALETTE_LEN;
            self.next_highlight_color =
                self.next_highlight_color.wrapping_add(1) % HIGHLIGHT_PALETTE_LEN;
            self.highlighted_nets.insert(net.clone(), c);
            c
        };

        self.bump_revision();
        Ok(json!({
            "net": net,
            "color": color,
            "highlighted": self.highlighted_nets_json(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_net_highlight_remove(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let net = params
            .get("net")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing non-empty string parameter `net`".into())
            })?;
        let removed = self.highlighted_nets.remove(net).is_some();
        self.bump_revision();
        Ok(json!({
            "net": net,
            "removed": removed,
            "highlighted": self.highlighted_nets_json(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_net_highlight_clear(&mut self) -> Value {
        let cleared = self.highlighted_nets.len();
        self.highlighted_nets.clear();
        self.bump_revision();
        json!({
            "cleared": cleared,
            "highlighted": [],
            "revision": self.revision(),
        })
    }

    /// Highlight, in one colour, every net of the active sheet where the netlister put a
    /// converter between a Verilog or VHDL block and the analog circuit.
    pub(crate) fn cmd_net_highlight_boundary(&mut self) -> Result<Value, EngineError> {
        let netlist = self.cmd_netlist_spice(&json!({}))?;
        let top = netlist
            .get("top_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let report: ferroschem_netlist::CosimReport = netlist
            .get("cosim")
            .filter(|v| !v.is_null())
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| EngineError::InvalidParams(format!("unreadable converter report: {e}")))?
            .unwrap_or_default();
        let bits: Vec<&str> = report
            .bridges
            .iter()
            .filter(|b| b.sheet == top)
            .map(|b| b.net.as_str())
            .collect();
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let resolver = self.resolver();
        let graph = extract_connectivity(sch, &resolver)?;
        let nets: BTreeSet<String> = graph
            .nets
            .values()
            .filter(|net| bits.iter().any(|bit| nets_share_signal(&net.name, bit)))
            .map(|net| net.name.clone())
            .collect();
        if !nets.is_empty() {
            let color = self.next_highlight_color % HIGHLIGHT_PALETTE_LEN;
            self.next_highlight_color =
                self.next_highlight_color.wrapping_add(1) % HIGHLIGHT_PALETTE_LEN;
            for net in &nets {
                self.highlighted_nets.insert(net.clone(), color);
            }
            self.bump_revision();
        }
        Ok(json!({
            "converters": bits.len(),
            "nets": nets,
            "highlighted": self.highlighted_nets_json(),
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_net_highlight_list(&self) -> Value {
        json!({
            "nets": self.highlighted_nets_json(),
            "revision": self.revision(),
        })
    }

    fn highlighted_nets_json(&self) -> Vec<Value> {
        self.highlighted_nets
            .iter()
            .map(|(net, &color)| json!({ "net": net, "color": color }))
            .collect()
    }
}
