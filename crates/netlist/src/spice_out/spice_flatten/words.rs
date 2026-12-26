// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 LunarSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! The words of a netlist line, and what each stands for.

use std::collections::BTreeMap;

pub(super) fn split_spice_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut brace_depth = 0usize;

    for ch in line.chars() {
        if let Some(q) = quote {
            cur.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        if brace_depth > 0 {
            cur.push(ch);
            if ch == '{' {
                brace_depth += 1;
            } else if ch == '}' {
                brace_depth -= 1;
            }
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            cur.push(ch);
            continue;
        }
        if ch == '{' {
            brace_depth = 1;
            cur.push(ch);
            continue;
        }
        if ch.is_ascii_whitespace() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            continue;
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

/// Joins `W = 2` and `W= 2` to `W=2`.
pub(super) fn join_assignments(tokens: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(tokens.len());
    for token in tokens {
        match out.last_mut() {
            Some(last) if last.ends_with('=') || token.starts_with('=') => last.push_str(&token),
            _ => out.push(token),
        }
    }
    out
}

/// A number as SPICE writes it, with letters for the scale and the unit after it: `2`, `1.5e-6`, `10uF`.
fn is_number(word: &str) -> bool {
    let digits = word.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let exponent = digits.strip_prefix(['e', 'E']).map(|rest| {
        let rest = rest.strip_prefix(['+', '-']).unwrap_or(rest);
        rest.trim_start_matches(|c: char| c.is_ascii_digit())
    });
    let unit = |rest: &str| rest.chars().all(|c| c.is_ascii_alphabetic());
    digits.len() < word.len() && (unit(digits) || exponent.is_some_and(unit))
}

/// What a word at the start of an element line stands for, after the name of the element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Word {
    Node,
    /// A node of a code model, which may be in a list or have a type: `[a`, `~b]`, `%vd(c`.
    Port,
    /// Another element of the same sheet.
    Part,
    Keep,
}

/// The words of an element line up to its model or value; `None` when the element is not known.
pub(super) fn leading_words(
    letter: char,
    tokens: &[String],
    params_ci: &BTreeMap<String, String>,
) -> Option<Vec<Word>> {
    use Word::{Keep, Node, Part, Port};
    let word = |index: usize| tokens.get(index).map_or("", String::as_str);
    // Everything before the model, which is the last word that sets no parameter.
    let before_model = |kind: Word| {
        let words = tokens.iter().skip(1).take_while(|tok| !tok.contains('='));
        vec![kind; words.count().saturating_sub(1)]
    };
    let words = match letter {
        'R' | 'D' | 'V' | 'I' | 'C' | 'L' | 'B' => vec![Node; 2],
        'J' | 'Z' | 'U' => vec![Node; 3],
        'M' | 'S' | 'T' | 'O' | 'Y' => vec![Node; 4],
        'Q' => {
            // `Q1 c b e substrate model`, but not `Q1 c b e model area`. A model may be called `2N2222`.
            let after = word(5).to_ascii_lowercase();
            let is_model = after.starts_with(|c: char| c.is_ascii_alphanumeric())
                && !is_number(&after)
                && !after.contains('=')
                && after != "off"
                && !params_ci.contains_key(&after);
            vec![Node; if is_model { 4 } else { 3 }]
        }
        'W' => vec![Node, Node, Part],
        'K' => vec![Part; 2],
        'N' | 'P' => before_model(Node),
        'A' => before_model(Port),
        'E' | 'G' => match input_count(word(3)) {
            Some(count) => [vec![Node, Node, Keep], vec![Node; 2 * count]].concat(),
            None if is_expression(word(3)) => vec![Node; 2],
            None => vec![Node; 4],
        },
        'F' | 'H' => match input_count(word(3)) {
            Some(count) => [vec![Node, Node, Keep], vec![Part; count]].concat(),
            None => vec![Node, Node, Part],
        },
        _ => return None,
    };
    Some(words)
}

/// How many inputs a controlled source has whose kind says it: `poly(2)`, `and(3)`, `pwl(1)`.
fn input_count(word: &str) -> Option<usize> {
    let (kind, count) = word.strip_suffix(')')?.split_once('(')?;
    let kind = kind.to_ascii_lowercase();
    let known = matches!(
        kind.as_str(),
        "poly" | "pwl" | "and" | "nand" | "or" | "nor"
    );
    // A bound that no line reaches keeps a wrong count from asking for memory.
    count.trim().parse().ok().filter(|n| known && *n <= 1024)
}

/// Whether a controlled source goes on with an expression instead of the nodes that control it.
fn is_expression(word: &str) -> bool {
    let key = word.split(['=', '{']).next().unwrap_or(word);
    let key = key.to_ascii_lowercase();
    matches!(
        key.as_str(),
        "value" | "vol" | "cur" | "table" | "laplace" | "freq"
    )
}

/// Map the node inside a word such as `[a`, `~b]` or `%vd(c`.
pub(super) fn map_code_model_port(word: &str, node: &mut dyn FnMut(&str) -> String) -> String {
    let mut core = word;
    loop {
        let typed = core.strip_prefix('%').map(|t| t.split_once('('));
        core = match typed {
            // `%vd` alone, or `[%vd`: the nodes are in the next words.
            Some(None) => return word.to_owned(),
            Some(Some((_, inner))) => inner,
            None => match core.strip_prefix(['[', '~', '(']) {
                Some(inner) => inner,
                None => break,
            },
        };
    }
    let head = word.strip_suffix(core).unwrap_or_default();
    // A `]` with its own `[` belongs to the name, as in `D[3]`.
    while let Some(inner) = core.strip_suffix([']', ')'])
        && core.matches([']', ')']).count() > core.matches(['[', '(']).count()
    {
        core = inner;
    }
    let tail = word
        .strip_prefix(head)
        .and_then(|rest| rest.strip_prefix(core))
        .unwrap_or_default();
    if core.is_empty() || core.eq_ignore_ascii_case("null") {
        return word.to_owned();
    }
    format!("{head}{}{tail}", node(core))
}

pub(super) fn split_x_call(
    tokens: &[String],
    value: &dyn Fn(&str) -> String,
) -> (Vec<String>, Option<String>, Vec<(String, String)>) {
    let mut rev_params: Vec<(String, String)> = Vec::new();
    let mut callee_idx: Option<usize> = None;

    let mut idx = tokens.len();
    while idx > 1 {
        idx -= 1;
        let Some(tok) = tokens.get(idx) else {
            continue;
        };
        if let Some((k, v)) = tok.split_once('=') {
            rev_params.push((k.to_owned(), value(v)));
        } else if !tok.eq_ignore_ascii_case("params:") {
            callee_idx = Some(idx);
            break;
        }
    }

    rev_params.reverse();
    let Some(cidx) = callee_idx else {
        return (Vec::new(), None, rev_params);
    };
    let ports = tokens.get(1..cidx).unwrap_or(&[]).to_vec();
    let callee = tokens.get(cidx).cloned();
    (ports, callee, rev_params)
}
