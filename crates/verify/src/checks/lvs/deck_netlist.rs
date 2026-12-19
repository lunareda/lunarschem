// SPDX-License-Identifier: GPL-3.0-or-later
//! A schematic netlist in the words KLayout's LVS decks can read.
//!
//! Netgen reads nearly any SPICE. KLayout stops at the first line it does not know, so three things are
//! put right first: only the cells in use are kept, 0 V sources become plain wires, and resistors name
//! their substrate as an ordinary pin.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{Names, cards, key};

/// The netlist and the way back from KLayout's names, which are in capitals, to ours.
#[derive(Debug, Default)]
pub(super) struct DeckNetlist {
    pub text: String,
    /// What cannot be expressed, so that the comparison would not be complete.
    pub problems: Vec<String>,
    pub joined: usize,
    cells: BTreeMap<String, Cell>,
    /// Cells that are placed but not defined.
    missing: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct Cell {
    name: String,
    /// Net names by [`key`].
    nets: BTreeMap<String, String>,
    /// The words of every part, its name first.
    parts: Vec<Vec<String>>,
}

impl DeckNetlist {
    /// `top` and every cell below it, taken from `spice`.
    pub(super) fn new(spice: &str, top: &str) -> Self {
        let mut out = Self::default();
        let mut bodies: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut globals = BTreeSet::from(["0".to_owned()]);
        let mut open: Option<String> = None;
        for card in cards(spice) {
            let first = card
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            match (first.as_str(), &open) {
                (".subckt", _) => {
                    let name = key(card.split_whitespace().nth(1).unwrap_or_default());
                    // The first definition counts, as for the simulator's own libraries.
                    open = (!bodies.contains_key(&name)).then(|| name.clone());
                    bodies.entry(name).or_insert_with(|| vec![card]);
                }
                (".ends", _) => open = None,
                (".global" | ".param", None) => {
                    if first == ".global" {
                        globals.extend(card.split_whitespace().skip(1).map(key));
                    }
                    out.text.push_str(&card);
                    out.text.push('\n');
                }
                (_, Some(name)) => {
                    if let Some(body) = bodies.get_mut(name) {
                        body.push(card);
                    }
                }
                _ => {}
            }
        }
        let mut waiting = VecDeque::from([key(top)]);
        let mut done = BTreeSet::new();
        while let Some(name) = waiting.pop_front() {
            if !done.insert(name.clone()) {
                continue;
            }
            let Some(body) = bodies.get(&name) else {
                out.missing.insert(name);
                continue;
            };
            waiting.extend(Names::of(&body.join("\n")).used);
            out.cell(body, &globals);
        }
        out
    }

    fn cell(&mut self, body: &[String], globals: &BTreeSet<String>) {
        let Some((head, body)) = body.split_first() else {
            return;
        };
        let mut head_words = head.split_whitespace().skip(1);
        let mut cell = Cell {
            name: head_words.next().unwrap_or_default().to_owned(),
            ..Cell::default()
        };
        let mut nets = Nets::default();
        for pin in head_words.take_while(|w| !w.contains('=')) {
            nets.fixed.insert(key(pin));
            cell.nets.insert(key(pin), pin.to_owned());
        }
        nets.fixed.extend(globals.iter().cloned());
        let mut kept = Vec::new();
        for card in body {
            match zero_volts(card) {
                Some((a, b)) if nets.join(a, b) => self.joined += 1,
                Some((a, b)) => {
                    let part = card.split_whitespace().next().unwrap_or_default();
                    self.problems.push(format!(
                        "the 0 V source `{part}` in `{}` ties the pins `{a}` and `{b}` together, \
                         which KLayout's netlists cannot say",
                        cell.name
                    ));
                }
                None => kept.push(card),
            }
        }
        self.text.push_str(head);
        self.text.push('\n');
        for card in kept {
            let words = nets.rename(card, &mut cell.nets);
            self.text.push_str(&words.join(" "));
            self.text.push('\n');
            cell.parts.push(words);
        }
        self.text.push_str(".ends\n");
        self.cells.insert(key(&cell.name), cell);
    }

    /// Cells nobody described: placed but not defined, or defined with nothing inside. `devices` are the
    /// models KLayout knew, which are written like cells in some PDKs.
    pub(super) fn without_contents(&self, devices: &BTreeSet<String>) -> Vec<String> {
        let empty = self.cells.values().filter(|c| c.parts.is_empty());
        self.missing
            .iter()
            .filter(|m| !devices.contains(*m))
            .cloned()
            .chain(empty.map(|c| c.name.clone()))
            .collect()
    }

    /// Write the top cell under the layout cell's name, so that the deck pairs the two top cells
    /// as Netgen does when their names differ; reports still give `top`. Not done when another
    /// cell of the netlist already has that name. Whether it was done.
    pub(super) fn name_top_as(&mut self, top: &str, layout_cell: &str) -> bool {
        let (from, to) = (key(top), key(layout_cell));
        if from == to || self.cells.contains_key(&to) {
            return false;
        }
        let Some(cell) = self.cells.remove(&from) else {
            return false;
        };
        let mut renamed = false;
        let mut text = String::with_capacity(self.text.len() + layout_cell.len());
        for line in self.text.lines() {
            let mut words = line.split_whitespace();
            let is_top = words
                .next()
                .is_some_and(|w| w.eq_ignore_ascii_case(".subckt"))
                && words.next().is_some_and(|w| key(w) == from);
            if is_top && !renamed {
                renamed = true;
                text.push_str(".subckt ");
                text.push_str(layout_cell);
                for word in words {
                    text.push(' ');
                    text.push_str(word);
                }
            } else {
                text.push_str(line);
            }
            text.push('\n');
        }
        self.text = text;
        self.cells.insert(to, cell);
        renamed
    }

    /// Our spelling of a cell's name.
    pub(super) fn cell_name(&self, klayout: &str) -> String {
        self.cells
            .get(&key(klayout))
            .map_or(klayout, |c| &c.name)
            .to_owned()
    }

    pub(super) fn net_name(&self, cell: &str, klayout: &str) -> String {
        self.cells
            .get(&key(cell))
            .and_then(|c| c.nets.get(&key(klayout)))
            .map_or(klayout, String::as_str)
            .to_owned()
    }

    /// `model:M1` for a part, or `model:x1/M1` when KLayout took the cell `x1` apart.
    ///
    /// KLayout and the decks take up to two letters off a name: `XM1` can come back as `1`. With several
    /// candidates the model decides.
    pub(super) fn part_name(&self, cell: &str, class: &str, klayout: &str) -> String {
        let find = |name: &str, class: Option<&str>| {
            let parts = &self.cells.get(&key(cell))?.parts;
            let fits = |words: &&Vec<String>| {
                let Some(card) = words.first() else {
                    return false;
                };
                (0..=2).any(|n| card.get(n..).is_some_and(|c| c.eq_ignore_ascii_case(name)))
            };
            let mut found = parts.iter().filter(fits);
            let by_model = class.and_then(|class| {
                found
                    .clone()
                    .find(|words| words.iter().skip(1).any(|w| w.eq_ignore_ascii_case(class)))
            });
            by_model
                .or_else(|| found.next())
                .and_then(|w| w.first().cloned())
        };
        if let Some(card) = find(klayout, Some(class)) {
            return format!("{class}:{card}");
        }
        match klayout.split_once('.') {
            Some((first, rest)) => {
                let first = find(first, None).unwrap_or_else(|| first.to_owned());
                format!("{class}:{first}/{}", rest.replace('.', "/"))
            }
            None => format!("{class}:{klayout}"),
        }
    }

    /// Whether any part uses one of these models.
    pub(super) fn uses(&self, models: &[&str]) -> bool {
        self.cells
            .values()
            .flat_map(|c| &c.parts)
            .flatten()
            .any(|w| models.iter().any(|m| w.eq_ignore_ascii_case(m)))
    }
}

/// The two nets of a 0 V source, the usual way to measure a current in a schematic.
fn zero_volts(card: &str) -> Option<(&str, &str)> {
    let words: Vec<&str> = card.split_whitespace().collect();
    let (name, a, b, value) = match words.as_slice() {
        [name, a, b, value] => (name, a, b, value),
        [name, a, b, dc, value] if dc.eq_ignore_ascii_case("dc") => (name, a, b, value),
        _ => return None,
    };
    let is_source = name.starts_with(['V', 'v']);
    let zero = value.trim_end_matches(['V', 'v']).parse::<f64>() == Ok(0.0);
    (is_source && zero).then_some((a, b))
}

/// Nets that are one and the same.
#[derive(Debug, Default)]
struct Nets {
    /// Pins and global nets, whose names have to stay.
    fixed: BTreeSet<String>,
    /// A net and the one that stands for it, both by [`key`].
    parent: BTreeMap<String, String>,
}

impl Nets {
    fn find(&self, net: &str) -> String {
        let mut at = key(net);
        // Every step leads to a different net, so this ends after at most all of them.
        for _ in 0..=self.parent.len() {
            match self.parent.get(&at) {
                Some(next) => at.clone_from(next),
                None => break,
            }
        }
        at
    }

    /// False when both names have to stay.
    fn join(&mut self, a: &str, b: &str) -> bool {
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return true;
        }
        match (self.fixed.contains(&a), self.fixed.contains(&b)) {
            (true, true) => return false,
            (false, true) => self.parent.insert(a, b),
            _ => self.parent.insert(b, a),
        };
        true
    }

    /// The words of a card with joined nets renamed and the substrate of a resistor as its third pin.
    fn rename(&self, card: &str, names: &mut BTreeMap<String, String>) -> Vec<String> {
        let mut words: Vec<String> = card.split_whitespace().map(str::to_owned).collect();
        let is_resistor = card.starts_with(['R', 'r']);
        let is_cell = card.starts_with(['X', 'x']);
        // `R1 a b 10k $SUB=s $[model] ...` as `R1 a b s model ...`: KLayout drops `$SUB=s`, and the
        // IHP deck then takes the value for the substrate.
        if is_resistor
            && let [_, _, _, value, sub, model, ..] = words.as_mut_slice()
            && let Some(net) = strip_prefix_ci(sub, "$SUB=").map(str::to_owned)
            && let Some(plain) = model
                .strip_prefix("$[")
                .and_then(|m| m.strip_suffix(']'))
                .map(str::to_owned)
        {
            *value = net;
            *sub = plain;
            words.remove(5);
        }
        // Nets stand between the name and the model or value, which is the last word before the
        // parameters. A two-pin part can do without one, as in `R1 a b R=1k`.
        let plain = words
            .iter()
            .skip(1)
            .take_while(|w| !w.contains('=') && !w.starts_with('$') && *w != "/")
            .count();
        let last = plain.saturating_sub(1);
        let nets = if is_cell {
            last
        } else {
            last.max(2).min(plain)
        };
        for word in words.iter_mut().skip(1).take(nets) {
            let found = self.find(word);
            if found == key(word) {
                names.entry(found).or_insert_with(|| word.clone());
            } else {
                word.clone_from(names.entry(found.clone()).or_insert(found));
            }
        }
        words
    }
}

fn strip_prefix_ci<'a>(word: &'a str, prefix: &str) -> Option<&'a str> {
    word.get(..prefix.len())
        .filter(|p| p.eq_ignore_ascii_case(prefix))
        .and_then(|_| word.get(prefix.len()..))
}

#[cfg(test)]
mod tests;
