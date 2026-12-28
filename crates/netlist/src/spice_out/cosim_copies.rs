// SPDX-License-Identifier: GPL-3.0-or-later
//! A model line of its own for every Verilog and VHDL block of a netlist.
//!
//! ngspice runs several `d_cosim` instances side by side only when each has its own number in
//! `irreversible` and its own copy of the block's library: two with one number crash it, and two that
//! share a library share what the library remembers of its outputs, so both come out wrong. A model
//! line can hold neither for two instances, so a block that stands in a netlist more than once gets
//! one line for each. A subcircuit with blocks that is called more than once is written once for each
//! call, because its model lines would otherwise be the same in all of them.

use std::collections::{BTreeMap, BTreeSet};

use super::cosim::COSIM_PLACEHOLDER;

/// Most blocks one run can hold, each in every call of its subcircuit counted.
pub const MAX_COSIM_BLOCKS: usize = 64;
/// Deepest nesting of subcircuits that is followed.
const MAX_DEPTH: usize = 64;

/// One card with its continuation lines.
enum Card<'a> {
    Text(&'a str),
    /// A block: its text up to the name of its model, the module, and what follows the name.
    Block(&'a str, &'a str, &'a str),
    /// The model line of a block, written again for each.
    Model,
    /// A call of a subcircuit with blocks: the text before its name, the name's key, the text after.
    Call(&'a str, String, &'a str),
}

struct Body<'a> {
    /// The `.subckt` card split around the name; empty for the top of the netlist.
    head: (&'a str, &'a str, &'a str),
    cards: Vec<Card<'a>>,
}

/// The pieces of `deck` in order: what is outside of the subcircuits, and the subcircuits by key.
enum Piece<'a> {
    Card(Card<'a>),
    Subcircuit(String),
}

/// The words of a card with their places. A line's leading `+` counts as white space.
fn words(card: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut at = 0usize;
    for line in card.split_inclusive('\n') {
        let skip = usize::from(at > 0 && line.starts_with('+'));
        let mut start: Option<usize> = None;
        for (i, c) in line.char_indices().chain([(line.len(), ' ')]) {
            if i < skip || c.is_whitespace() {
                if let Some(from) = start.take()
                    && let Some(word) = line.get(from..i)
                {
                    found.push((at + from, word));
                }
            } else if start.is_none() {
                start = Some(i);
            }
        }
        at += line.len();
    }
    found
}

/// `card` before, at and after the word at `place`.
fn around<'a>(card: &'a str, (at, word): (usize, &'a str)) -> (&'a str, &'a str, &'a str) {
    let before = card.get(..at).unwrap_or("");
    (before, word, card.get(at + word.len()..).unwrap_or(""))
}

/// The cards of `deck`, comments and blank lines as cards of their own.
fn cards(deck: &str) -> Vec<&str> {
    let mut starts: Vec<usize> = Vec::new();
    let mut at = 0usize;
    for line in deck.split_inclusive('\n') {
        if at == 0 || !line.starts_with('+') {
            starts.push(at);
        }
        at += line.len();
    }
    let ends = starts.iter().skip(1).copied().chain([deck.len()]);
    starts
        .iter()
        .zip(ends)
        .filter_map(|(from, to)| deck.get(*from..to))
        .collect()
}

/// The word that names the called subcircuit, when it is one of `known`: the last such word before the
/// parameters.
fn called<'a>(card: &'a str, known: &BTreeSet<String>) -> Option<(usize, &'a str)> {
    words(card)
        .into_iter()
        .skip(1)
        .take_while(|(_, w)| !w.contains('='))
        .filter(|(_, w)| known.contains(&w.to_ascii_lowercase()))
        .last()
}

/// The model names of the placeholders in `deck`, lower case, with their modules.
fn block_models(deck: &str) -> BTreeMap<String, &str> {
    let marker = format!("simulation=\"{COSIM_PLACEHOLDER}");
    deck.lines()
        .filter_map(|line| {
            let (head, rest) = line.split_once(marker.as_str())?;
            let mut head = head.split_whitespace();
            head.next().filter(|w| w.eq_ignore_ascii_case(".model"))?;
            Some((
                head.next()?.to_ascii_lowercase(),
                rest.split('"').next().unwrap_or(""),
            ))
        })
        .collect()
}

struct Writer<'a> {
    bodies: BTreeMap<String, Body<'a>>,
    /// Texts written for each subcircuit, one for each call.
    written: BTreeMap<String, Vec<String>>,
    names: BTreeSet<String>,
    blocks: usize,
}

impl<'a> Writer<'a> {
    fn unused(&mut self, base: &str) -> String {
        let mut name = base.to_owned();
        let mut n = 2usize;
        while !self.names.insert(name.to_ascii_lowercase()) {
            name = format!("{base}_{n}");
            n += 1;
        }
        name
    }

    fn card(&mut self, card: &Card<'a>, out: &mut String, depth: usize) -> Result<(), String> {
        match card {
            Card::Text(text) => out.push_str(text),
            Card::Model => {}
            Card::Block(before, module, after) => {
                self.blocks += 1;
                if self.blocks > MAX_COSIM_BLOCKS {
                    return Err(format!(
                        "more than {MAX_COSIM_BLOCKS} Verilog and VHDL blocks in one run"
                    ));
                }
                let ident: String = module
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                let model = self.unused(&format!("lunar_cosim_{ident}"));
                out.push_str(&format!("{before}{model}{after}"));
                if !after.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&format!(
                    ".model {model} d_cosim simulation=\"{COSIM_PLACEHOLDER}{module}\" irreversible={}\n",
                    self.blocks
                ));
            }
            Card::Call(before, key, after) => {
                let name = self.subcircuit(key, depth + 1)?;
                out.push_str(&format!("{before}{name}{after}"));
            }
        }
        Ok(())
    }

    /// Write subcircuit `key` once more and give back the name of this copy.
    fn subcircuit(&mut self, key: &str, depth: usize) -> Result<String, String> {
        if depth > MAX_DEPTH {
            return Err("subcircuits with Verilog or VHDL blocks are nested too deep".to_owned());
        }
        let Some(body) = self.bodies.remove(key) else {
            return Err(format!("subcircuit `{key}` calls itself"));
        };
        let (before, own, after) = body.head;
        let name = if self.written.contains_key(key) {
            self.unused(&format!("{own}_lunar"))
        } else {
            own.to_owned()
        };
        let mut text = format!("{before}{name}{after}");
        let mut done = Ok(());
        for card in &body.cards {
            // The closing card may repeat the name.
            if let Card::Text(end) = card
                && end.trim_start().to_ascii_lowercase().starts_with(".ends")
            {
                text.push_str(&format!(".ends {name}\n"));
                continue;
            }
            done = self.card(card, &mut text, depth);
            if done.is_err() {
                break;
            }
        }
        self.bodies.insert(key.to_owned(), body);
        done?;
        self.written.entry(key.to_owned()).or_default().push(text);
        Ok(name)
    }
}

/// `deck` with a model line for every block, numbered from 1, when it holds more than one; as it is
/// otherwise. Blocks of one module keep naming that module, so a deck this has been done to stays as
/// it is.
///
/// # Errors
/// More than [`MAX_COSIM_BLOCKS`] blocks, or a subcircuit that calls itself.
pub fn separate_cosim_blocks(deck: &str) -> Result<String, String> {
    let models = block_models(deck);
    if models.is_empty() {
        return Ok(deck.to_owned());
    }
    let all = cards(deck);
    let first = |card: &str| -> String {
        card.split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    let block_at = |card: &'_ str| -> Option<(usize, String)> {
        let name = first(card);
        (name.starts_with('a'))
            .then(|| {
                words(card)
                    .last()
                    .map(|(at, w)| (*at, w.to_ascii_lowercase()))
            })
            .flatten()
            .filter(|(_, model)| models.contains_key(model))
    };

    // Which subcircuits hold blocks, themselves or in one that they call.
    let mut holds: BTreeSet<String> = BTreeSet::new();
    loop {
        let before = holds.len();
        let mut inside: Option<String> = None;
        for card in &all {
            let word = first(card);
            if word == ".subckt" {
                inside = words(card).get(1).map(|(_, w)| w.to_ascii_lowercase());
            } else if word == ".ends" {
                inside = None;
            } else if let Some(name) = &inside
                && (block_at(card).is_some()
                    || (word.starts_with('x') && called(card, &holds).is_some()))
            {
                holds.insert(name.clone());
            }
        }
        if holds.len() == before {
            break;
        }
    }

    let mut pieces: Vec<Piece<'_>> = Vec::new();
    let mut bodies: BTreeMap<String, Body<'_>> = BTreeMap::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut calls: BTreeSet<String> = BTreeSet::new();
    let mut inside: Option<String> = None;
    for card in all {
        let word = first(card);
        if word == ".subckt"
            && let Some(place) = words(card).get(1).copied()
        {
            let key = place.1.to_ascii_lowercase();
            names.insert(key.clone());
            if holds.contains(&key) && !bodies.contains_key(&key) {
                let head = around(card, place);
                bodies.insert(
                    key.clone(),
                    Body {
                        head,
                        cards: Vec::new(),
                    },
                );
                pieces.push(Piece::Subcircuit(key.clone()));
                inside = Some(key);
                continue;
            }
        }
        let read = if let Some((at, model)) = block_at(card) {
            let word = card.get(at..).and_then(|t| t.split_whitespace().next());
            let (before, _, after) = around(card, (at, word.unwrap_or("")));
            Card::Block(before, models.get(&model).copied().unwrap_or(""), after)
        } else if word == ".model"
            && words(card)
                .get(1)
                .is_some_and(|(_, w)| models.contains_key(&w.to_ascii_lowercase()))
        {
            Card::Model
        } else if word.starts_with('x')
            && let Some(place) = called(card, &holds)
        {
            let (before, name, after) = around(card, place);
            let key = name.to_ascii_lowercase();
            calls.insert(key.clone());
            Card::Call(before, key, after)
        } else {
            Card::Text(card)
        };
        match inside.as_ref().and_then(|key| bodies.get_mut(key)) {
            Some(body) => body.cards.push(read),
            None => pieces.push(Piece::Card(read)),
        }
        if word == ".ends" {
            inside = None;
        }
    }

    let mut writer = Writer {
        bodies,
        written: BTreeMap::new(),
        names,
        blocks: 0,
    };
    // The calls outside of subcircuits come first: they say which subcircuits are needed how often.
    let mut top: Vec<String> = Vec::new();
    for piece in &pieces {
        let mut text = String::new();
        if let Piece::Card(card) = piece {
            writer.card(card, &mut text, 0)?;
        }
        top.push(text);
    }
    // A cell exported as a subcircuit is called by nobody here.
    for piece in &pieces {
        if let Piece::Subcircuit(key) = piece
            && !writer.written.contains_key(key)
            && !calls.contains(key)
        {
            writer.subcircuit(key, 0)?;
        }
    }
    if writer.blocks < 2 {
        return Ok(deck.to_owned());
    }
    let mut out = String::with_capacity(deck.len() * 2);
    for (piece, text) in pieces.iter().zip(top) {
        match piece {
            Piece::Card(_) => out.push_str(&text),
            Piece::Subcircuit(key) => {
                for text in writer.written.get(key).into_iter().flatten() {
                    out.push_str(text);
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DECK: &str = "* two calls of a cell with a block, and one block beside them\n\
        x1 a b gate\nx2 b\n+ c gate w=2\nAU1 [a_d] [y_d] null lunar_cosim_mux\n\
        .model lunar_cosim_mux d_cosim simulation=\"lunar-cosim:mux\"\n\
        .subckt gate a y\nAU7 [a] [y] null lunar_cosim_mux\n\
        .model lunar_cosim_mux d_cosim simulation=\"lunar-cosim:mux\"\n.ends\n.end\n";

    #[test]
    fn every_block_gets_its_own_model_and_number() -> Result<(), String> {
        let done = separate_cosim_blocks(DECK)?;
        for n in 1..=3 {
            assert_eq!(
                done.matches(&format!("irreversible={n}\n")).count(),
                1,
                "{done}"
            );
        }
        assert_eq!(done.matches("lunar-cosim:mux").count(), 3, "{done}");
        // The second call has a cell of its own, and keeps its nodes and parameters.
        assert!(done.contains("x1 a b gate\n"), "{done}");
        assert!(done.contains("x2 b\n+ c gate_lunar w=2\n"), "{done}");
        assert!(done.contains(".subckt gate_lunar a y\n"), "{done}");
        assert_eq!(done.matches("AU7 [a] [y] null").count(), 2, "{done}");
        // Once more changes nothing in what a simulator sees.
        let again = separate_cosim_blocks(&done)?;
        assert_eq!(again.matches("irreversible=").count(), 3, "{again}");
        assert_eq!(again.matches(".subckt").count(), 2, "{again}");
        let one = DECK.replace(
            "x2 b\n+ c gate w=2\nAU1 [a_d] [y_d] null lunar_cosim_mux\n",
            "",
        );
        assert_eq!(separate_cosim_blocks(&one)?, one);
        Ok(())
    }
}
