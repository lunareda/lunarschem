// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 LunarSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! What the names on the lines of one instance of a subcircuit stand for in the flat netlist.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::SubcktDef;

/// The names given in the flat netlist, so that no two things get the same one: `x1_a` can be the net
/// `a` of `x1` and a net of the sheet above.
#[derive(Default)]
pub(super) struct Names {
    /// What was added to the name of a thing, by its instance and its own name.
    given: BTreeMap<(String, String), String>,
    /// In lower case.
    taken: BTreeSet<String>,
}

impl Names {
    /// The top sheet uses `name`.
    pub(super) fn reserve(&mut self, name: &str) {
        self.taken.insert(name.to_ascii_lowercase());
    }

    /// `flat`, the name of `own` of the instance `key`, or that with a number.
    fn give(&mut self, key: &str, own: &str, flat: &str) -> String {
        let thing = (key.to_owned(), own.to_ascii_lowercase());
        if let Some(added) = self.given.get(&thing) {
            return format!("{flat}{added}");
        }
        let lower = flat.to_ascii_lowercase();
        let mut added = String::new();
        let mut number = 2u32;
        while !self.taken.insert(format!("{lower}{added}")) {
            added = format!("_{number}");
            number = number.saturating_add(1);
        }
        let name = format!("{flat}{added}");
        self.given.insert(thing, added);
        name
    }
}

/// The names of the whole flat netlist.
#[derive(Default)]
pub(super) struct AllNames {
    pub(super) nodes: RefCell<Names>,
    pub(super) parts: RefCell<Names>,
    pub(super) models: RefCell<Names>,
}

/// One instance of a subcircuit, or the top sheet.
pub(super) struct Scope<'a> {
    pub(super) def: &'a SubcktDef,
    /// The names of the instances down to this one, joined with `_`; empty for the top sheet.
    pub(super) path: String,
    /// The same with `/`, which tells `a_b` from `b` in `a`.
    pub(super) key: String,
    pub(super) actual_ports: &'a [String],
    pub(super) globals_ci: &'a BTreeSet<String>,
    pub(super) names: &'a AllNames,
    /// The values of the parameters, by their names in lower case.
    pub(super) params_ci: BTreeMap<String, String>,
    /// The models that this subcircuit has to itself, in lower case.
    pub(super) models_ci: BTreeSet<String>,
}

impl Scope<'_> {
    pub(super) fn is_top(&self) -> bool {
        self.path.is_empty()
    }

    /// The net `node` of this subcircuit.
    pub(super) fn node(&self, node: &str) -> String {
        let trimmed = node.trim();
        if self.is_top() {
            return trimmed.to_owned();
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(&port) = self.def.port_index_ci.get(&lower)
            && let Some(actual) = self.actual_ports.get(port)
        {
            return actual.clone();
        }
        if self.globals_ci.contains(&lower) {
            return trimmed.to_owned();
        }
        let flat = format!("{}_{trimmed}", self.path);
        self.names
            .nodes
            .borrow_mut()
            .give(&self.key, trimmed, &flat)
    }

    /// The element `part` of this subcircuit.
    pub(super) fn part(&self, part: &str) -> String {
        if self.is_top() {
            return part.to_owned();
        }
        let flat = format!("{part}_{}", self.path);
        self.names.parts.borrow_mut().give(&self.key, part, &flat)
    }

    /// The model `name`, when it is one of this subcircuit alone.
    pub(super) fn model(&self, name: &str) -> Option<String> {
        if self.is_top() || !self.models_ci.contains(&name.to_ascii_lowercase()) {
            return None;
        }
        let flat = format!("{name}_{}", self.path);
        Some(self.names.models.borrow_mut().give(&self.key, name, &flat))
    }

    /// A word after the nodes of an element: a model, a value or an expression.
    pub(super) fn word(&self, word: &str) -> String {
        if let Some(model) = self.model(word) {
            return model;
        }
        let bare = word.trim_matches(['{', '}', '\'']);
        if let Some(value) = self.params_ci.get(&bare.trim().to_ascii_lowercase()) {
            return value.clone();
        }
        let is_expression = word.starts_with(['{', '\'']);
        let value = if is_expression {
            self.value(word)
        } else {
            word.to_owned()
        };
        self.probes(&value)
    }

    /// `value` with the parameters of this subcircuit put in. The names of functions stay, and so do the
    /// nets and parts in `v(...)` and `i(...)`.
    pub(super) fn value(&self, value: &str) -> String {
        if self.params_ci.is_empty() || value.starts_with('"') {
            return value.to_owned();
        }
        if is_ident_only(value)
            && let Some(known) = self.params_ci.get(&value.to_ascii_lowercase())
        {
            return known.clone();
        }
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let mut out = String::with_capacity(value.len());
        let mut rest = value;
        while let Some(start) = rest.find(is_word) {
            let (head, tail) = rest.split_at(start);
            let end = tail.find(|c| !is_word(c)).unwrap_or(tail.len());
            let (word, after) = tail.split_at(end);
            out.push_str(head);
            rest = after;
            let probe = word.eq_ignore_ascii_case("v") || word.eq_ignore_ascii_case("i");
            if let Some(inner) = after.strip_prefix('(') {
                out.push_str(word);
                if let Some(close) = find_matching_paren(inner).filter(|_| probe) {
                    let (names, after) = after.split_at(close + 2);
                    out.push_str(names);
                    rest = after;
                }
                continue;
            }
            match self.params_ci.get(&word.to_ascii_lowercase()) {
                Some(known) if !after.starts_with('=') && !head.ends_with('.') => {
                    out.push_str(&in_expression(known));
                }
                _ => out.push_str(word),
            }
        }
        out.push_str(rest);
        out
    }

    /// `text` with the nets in `v(...)` and the parts in `i(...)` of this subcircuit.
    pub(super) fn probes(&self, text: &str) -> String {
        if self.is_top() {
            return text.to_owned();
        }
        let text = rewrite_paren_call_args(text, b'v', |nets| {
            let nets = nets.split(',').map(str::trim).map(|net| {
                if net.is_empty() {
                    String::new()
                } else {
                    self.node(net)
                }
            });
            nets.collect::<Vec<_>>().join(",")
        });
        rewrite_paren_call_args(&text, b'i', |part| {
            let part = part.trim();
            if part.is_empty() || part.contains('.') {
                part.to_owned()
            } else {
                self.part(part)
            }
        })
    }
}

/// The value of a parameter as a part of an expression: `{a+b}` is `(a+b)` there.
fn in_expression(value: &str) -> String {
    let pairs = [('{', '}'), ('\'', '\'')];
    let inner = pairs.iter().find_map(|(open, close)| {
        let inner = value.strip_prefix(*open)?;
        inner.strip_suffix(*close)
    });
    let inner = inner.unwrap_or(value).trim();
    // The sign of an exponent, as in `1e-6`, is no operator.
    let mut before = ' ';
    let mut second = ' ';
    let plain = inner.chars().all(|c| {
        let exponent = matches!(before, 'e' | 'E') && (second.is_ascii_digit() || second == '.');
        let ok = c.is_ascii_alphanumeric()
            || matches!(c, '.' | '_')
            || (matches!(c, '+' | '-') && exponent);
        (second, before) = (before, c);
        ok
    });
    if plain {
        inner.to_owned()
    } else {
        format!("({inner})")
    }
}

fn is_ident_only(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn rewrite_paren_call_args<F>(input: &str, func_char: u8, mut map_arg: F) -> String
where
    F: FnMut(&str) -> String,
{
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes.get(i).copied().unwrap_or(0);
        let prev_is_ident = i > 0
            && bytes
                .get(i - 1)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_');
        if !prev_is_ident
            && b.to_ascii_lowercase() == func_char
            && bytes.get(i + 1).copied() == Some(b'(')
            && let Some(close_rel) = find_matching_paren(input.get(i + 2..).unwrap_or(""))
        {
            let prefix_char = input.get(i..i + 1).unwrap_or("");
            let arg = input.get(i + 2..i + 2 + close_rel).unwrap_or("");
            out.push_str(prefix_char);
            out.push('(');
            out.push_str(&map_arg(arg));
            out.push(')');
            i = i + 2 + close_rel + 1;
            continue;
        }
        let ch = input[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn find_matching_paren(rest: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (idx, ch) in rest.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}
