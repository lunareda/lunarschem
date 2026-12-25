// SPDX-License-Identifier: GPL-3.0-or-later
//! Nets inside a cell that a testbench names in `.nodeset`, `.ic` and `.meas`.
//!
//! ngspice only warns about a net that is not there. A regulator whose starting values are lost can settle in
//! another state, so its results would be wrong without a word. The layout has the same nets under other
//! names: extraction calls a net after a pin of a cell inside, so `fb` of the schematic can be `XEA.inp`.

use std::collections::{BTreeMap, BTreeSet};

use super::in_deck::of_cell;

/// Commands that name nets, and that ngspice goes on without.
const COMMANDS: [&str; 5] = [".nodeset", ".ic", ".meas", ".measure", ".four"];
/// Deepest path that is followed. A cell can be inside itself in a broken deck.
const MAX_DEPTH: usize = 32;
/// Most names looked at for one net.
const MAX_NAMES: usize = 4096;

struct Placed {
    name: String,
    nets: Vec<String>,
    cell: String,
}

#[derive(Default)]
struct Cell {
    ports: Vec<String>,
    placed: Vec<Placed>,
}

/// The subcircuits of a deck in lower case. The testbench itself is `""`.
pub(super) struct Cells(BTreeMap<String, Cell>);

impl Cells {
    pub(super) fn of(deck: &str) -> Self {
        let mut cells = BTreeMap::from([(String::new(), Cell::default())]);
        let mut inside = String::new();
        for line in logical_lines(deck) {
            let words = names_of(&line);
            let Some((first, rest)) = words.split_first() else {
                continue;
            };
            if first == ".subckt" {
                let Some((name, ports)) = rest.split_first() else {
                    continue;
                };
                inside.clone_from(name);
                cells.entry(inside.clone()).or_default().ports = ports.to_vec();
            } else if first == ".ends" {
                inside.clear();
            } else if first.starts_with('x')
                && let Some((cell, nets)) = rest.split_last()
            {
                cells
                    .entry(inside.clone())
                    .or_default()
                    .placed
                    .push(Placed {
                        name: first.clone(),
                        nets: nets.to_vec(),
                        cell: cell.clone(),
                    });
            }
        }
        Self(cells)
    }

    /// Follow `path` (`x1.xea.nb1`) down to `cell`: the path to it, and the rest.
    fn split<'a>(&self, path: &'a str, cell: &str) -> Option<(&'a str, &'a str)> {
        let (mut here, mut at) = ("", 0);
        for _ in 0..MAX_DEPTH {
            let rest = path.get(at..)?;
            let (name, _) = rest.split_once('.')?;
            let mut placed = self.0.get(here)?.placed.iter();
            here = &placed.find(|p| p.name == name)?.cell;
            at += name.len() + 1;
            if here == cell {
                return Some((path.get(..at)?, path.get(at..)?));
            }
        }
        None
    }

    /// Every name that the net `path` of `cell` has, seen from `cell`: its own, and those of the pins it is
    /// joined to further down.
    fn names(&self, cell: &str, path: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let (mut here, mut before, mut net) = (cell, String::new(), path);
        while let Some((name, rest)) = net.split_once('.') {
            let placed = self.0.get(here).map(|c| c.placed.iter());
            let Some(below) = placed.and_then(|mut p| p.find(|p| p.name == name)) else {
                break;
            };
            here = &below.cell;
            before.push_str(name);
            before.push('.');
            net = rest;
        }
        let mut next = vec![(here.to_owned(), before, net.to_owned(), 0)];
        while let Some((here, before, net, depth)) = next.pop() {
            let new = found.insert(format!("{before}{net}"));
            if !new || depth >= MAX_DEPTH || found.len() >= MAX_NAMES {
                continue;
            }
            for placed in self.0.get(&here).into_iter().flat_map(|c| &c.placed) {
                let Some(below) = self.0.get(&placed.cell) else {
                    continue;
                };
                for (_, port) in placed
                    .nets
                    .iter()
                    .zip(&below.ports)
                    .filter(|(n, _)| **n == net)
                {
                    let before = format!("{before}{}.", placed.name);
                    next.push((placed.cell.clone(), before, port.clone(), depth + 1));
                }
            }
        }
        found
    }
}

/// `after`, the deck with the layout of `cell` in it, with the names that the layout has for the nets inside.
/// Also gives the names that it has none for. `before` is the deck with the schematic, `netlist` the layout's.
pub(super) fn rename(
    before: &str,
    after: &str,
    cell: &str,
    port_map: &BTreeMap<String, String>,
    netlist: &str,
) -> (String, Vec<String>) {
    let named = |line: &str| {
        let first = line.split_whitespace().next().unwrap_or_default();
        COMMANDS.iter().any(|c| first.eq_ignore_ascii_case(c))
    };
    if !after.lines().any(named) {
        return (after.to_owned(), Vec::new());
    }
    let cell = cell.to_ascii_lowercase();
    let cells = Cells::of(before);
    let layout: BTreeSet<String> = logical_lines(netlist)
        .iter()
        .flat_map(|line| names_of(line).into_iter().skip(1))
        .collect();
    let mut lost = Vec::new();
    let mut new_name = |name: &str| -> Option<String> {
        let lower = name.to_ascii_lowercase();
        let (path, net) = cells.split(&lower, &cell)?;
        // A pin has the name of the net outside, with the schematic too.
        let ports = &cells.0.get(&cell)?.ports;
        if ports.iter().any(|p| p == net) {
            return None;
        }
        let names = cells.names(&cell, net);
        let found = names
            .iter()
            .map(|n| of_cell(port_map, n).map_or(n.clone(), |m| m.to_ascii_lowercase()))
            .find(|n| layout.contains(n));
        if found.is_none() && !lost.contains(&lower) {
            lost.push(lower.clone());
        }
        Some(format!("{path}xlayout.{}", found?))
    };
    let mut out = String::with_capacity(after.len());
    let mut command = false;
    for line in after.lines() {
        if !line.starts_with('+') {
            command = named(line);
        }
        if command {
            rename_voltages(line, &mut new_name, &mut out);
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    (out, lost)
}

/// Copy `line`, with `new_name` for the nets in each `v(a)` and `v(a,b)`.
fn rename_voltages(
    line: &str,
    new_name: &mut impl FnMut(&str) -> Option<String>,
    out: &mut String,
) {
    let mut rest = line;
    while let Some(open) = rest.find('(') {
        let (head, tail) = rest.split_at(open + 1);
        out.push_str(head);
        rest = tail;
        let function = head.trim_end_matches('(');
        let start = function.rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        let function = function
            .get(start.map_or(0, |s| s + 1)..)
            .unwrap_or_default();
        let is_voltage = ["v", "vm", "vp", "vr", "vi", "vdb"]
            .iter()
            .any(|v| function.eq_ignore_ascii_case(v));
        let Some((nets, _)) = tail.split_once(')').filter(|_| is_voltage) else {
            continue;
        };
        for (i, net) in nets.split(',').enumerate() {
            if i > 0 {
                out.push(',');
            }
            match new_name(net.trim()) {
                Some(new) => out.push_str(&new),
                None => out.push_str(net),
            }
        }
        rest = tail.get(nets.len()..).unwrap_or_default();
    }
    out.push_str(rest);
}

/// The lines of a deck in lower case, each with its continuations, without comments.
fn logical_lines(deck: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in deck.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        if let Some(more) = line.strip_prefix('+')
            && let Some(last) = out.last_mut()
        {
            last.push(' ');
            last.push_str(&more.to_ascii_lowercase());
        } else {
            out.push(line.to_ascii_lowercase());
        }
    }
    out
}

/// The words of a line up to its parameters.
fn names_of(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    for word in line.split_whitespace() {
        if word == "params:" {
            break;
        }
        if let Some(at) = word.find('=') {
            // In `w = 1` the name of the parameter is already taken in.
            if at == 0 {
                words.pop();
            }
            break;
        }
        words.push(word.to_owned());
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The regulator of the examples settled in another state: its starting values were lost.
    #[test]
    fn starting_values_go_to_the_net_of_the_layout_and_lost_ones_are_named() {
        let schematic = "* t\nX1 vin vout ldo\n.nodeset v(vout)=1.8 V(x1.FB)=1.2\n\
            + v(x1.xea.nb1)=0.95 v(x1.vout)=1\n.meas tran d find v(vout,x1.fb) at=1u\n\
            .save v(x1.fb)\n.subckt ldo vin vout\nXEA fb vin ea w=1\nR1 vout fb 1k\n.ends\n\
            .subckt ea inp vdd\nM1 nb1 inp vdd vdd m\n.ends\n.end\n";
        let layout = ".subckt ldo vin vout\nX0 a_1# XEA.inp vin vin pfet\n.ends\n";
        let (deck, lost) = rename(schematic, schematic, "ldo", &BTreeMap::new(), layout);
        let nodeset = ".nodeset v(vout)=1.8 V(x1.xlayout.xea.inp)=1.2\n";
        assert!(deck.contains(nodeset), "{deck}");
        assert!(
            deck.contains("find v(vout,x1.xlayout.xea.inp) at=1u"),
            "{deck}"
        );
        assert!(deck.contains("v(x1.vout)=1") && deck.contains(".save v(x1.fb)"));
        assert_eq!(lost, ["x1.xea.nb1"]);
        // A cell that holds itself ends.
        let looped = "X1 a c\n.nodeset v(x1.n)=1\n.subckt c p\nX2 n c\nX3 p c\n.ends\n";
        let (_, lost) = rename(looped, looped, "c", &BTreeMap::new(), "");
        assert_eq!(lost, ["x1.n"]);
    }
}
