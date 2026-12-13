// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of the Verilog preprocessor a header reader needs, and the tokenizer.
//!
//! Verilog files are run through a preprocessor before they are parsed, much like C:
//! `` `define WIDTH 8 `` makes `` `WIDTH `` stand for `8`, `` `ifdef `` keeps or drops lines,
//! and `` `include "file.vh" `` pastes another file in. A header such as
//! ``input [`WIDTH-1:0] d`` cannot be read without that, so this module does it, but only
//! for object-like macros (no arguments), and within caps on include depth and total size.
//! Everything else the preprocessor does is left to the simulator.
//!
//! Comments are blanked first, keeping every newline, so line numbers stay true.

use std::collections::HashMap;

use crate::HdlError;

/// Deepest chain of `` `include `` files.
pub(crate) const MAX_INCLUDE_DEPTH: u32 = 8;
/// Largest total of source text, included files counted, read for one file.
pub(crate) const MAX_TOTAL_BYTES: usize = 32 * 1024 * 1024;
/// Most macro expansions on one line, so a macro that names itself cannot loop.
const MAX_EXPANSIONS_PER_LINE: u32 = 256;

/// Finds the text of an included file by the name written in the `` `include `` line.
pub type IncludeResolver<'a> = &'a dyn Fn(&str) -> Option<String>;

/// A token with the 1-based line it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) kind: TokKind,
    pub(crate) text: String,
    pub(crate) line: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokKind {
    Ident,
    Number,
    Str,
    Sym,
}

/// Blank `//` and `/* */` comments, keeping newlines and string literals.
pub(crate) fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == '"' || c == '\n' {
                in_string = false;
            }
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                in_string = true;
                out.push(c);
            }
            ('/', Some('/')) => {
                for skipped in chars.by_ref() {
                    if skipped == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut prev = ' ';
                for skipped in chars.by_ref() {
                    if skipped == '\n' {
                        out.push('\n');
                    }
                    if prev == '*' && skipped == '/' {
                        break;
                    }
                    prev = skipped;
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out
}

/// Preprocess and tokenize one file.
pub(crate) fn preprocess_and_lex(
    text: &str,
    defines: &HashMap<String, String>,
    include: Option<IncludeResolver<'_>>,
) -> Result<Vec<Token>, HdlError> {
    let mut state = State {
        defines: defines.clone(),
        include,
        tokens: Vec::new(),
        total_bytes: 0,
    };
    state.file(text, 0, true)?;
    Ok(state.tokens)
}

struct State<'a> {
    defines: HashMap<String, String>,
    include: Option<IncludeResolver<'a>>,
    tokens: Vec<Token>,
    total_bytes: usize,
}

/// One level of `` `ifdef `` nesting: is this branch kept, and has any branch been kept.
#[derive(Clone, Copy)]
struct Cond {
    active: bool,
    taken: bool,
    parent_active: bool,
}

impl State<'_> {
    /// `keep_lines` is false for included files: their tokens are kept, but they carry the
    /// line of the `` `include `` so messages point into the file the user opened.
    fn file(&mut self, text: &str, depth: u32, top: bool) -> Result<(), HdlError> {
        self.total_bytes = self.total_bytes.saturating_add(text.len());
        if self.total_bytes > MAX_TOTAL_BYTES {
            return Err(HdlError::TooLarge(format!(
                "sources with their included files exceed {} MiB",
                MAX_TOTAL_BYTES / (1024 * 1024)
            )));
        }
        let clean = strip_comments(text);
        let mut conds: Vec<Cond> = Vec::new();
        let mut pending = String::new();
        let mut pending_line = 0u32;
        for (index, raw_line) in clean.lines().enumerate() {
            let line_no = u32::try_from(index).unwrap_or(u32::MAX).saturating_add(1);
            let line_no = if top { line_no } else { 0 };
            // A `define` may continue over several lines with a trailing backslash.
            if !pending.is_empty() {
                pending.push(' ');
                pending.push_str(raw_line.trim_end_matches('\\'));
                if !raw_line.trim_end().ends_with('\\') {
                    let full = std::mem::take(&mut pending);
                    self.directive(&full, pending_line, &mut conds, depth)?;
                }
                continue;
            }
            let trimmed = raw_line.trim_start();
            if trimmed.starts_with('`') && is_directive(trimmed) {
                if trimmed.starts_with("`define") && trimmed.trim_end().ends_with('\\') {
                    pending = trimmed.trim_end().trim_end_matches('\\').to_owned();
                    pending_line = line_no;
                    continue;
                }
                self.directive(trimmed, line_no, &mut conds, depth)?;
                continue;
            }
            if conds.last().is_some_and(|c| !c.active) {
                continue;
            }
            let expanded = self.expand(raw_line);
            lex_line(&expanded, line_no, &mut self.tokens);
        }
        Ok(())
    }

    fn directive(
        &mut self,
        line: &str,
        line_no: u32,
        conds: &mut Vec<Cond>,
        depth: u32,
    ) -> Result<(), HdlError> {
        let mut words = line.split_whitespace();
        let keyword = words.next().unwrap_or_default();
        let active = conds.last().is_none_or(|c| c.active);
        match keyword {
            "`ifdef" | "`ifndef" => {
                let name = words.next().unwrap_or_default();
                let defined = self.defines.contains_key(name);
                let take = if keyword == "`ifdef" {
                    defined
                } else {
                    !defined
                };
                conds.push(Cond {
                    active: active && take,
                    taken: take,
                    parent_active: active,
                });
            }
            "`elsif" => {
                let name = words.next().unwrap_or_default();
                if let Some(cond) = conds.last_mut() {
                    let take = !cond.taken && self.defines.contains_key(name);
                    cond.active = cond.parent_active && take;
                    cond.taken |= take;
                }
            }
            "`else" => {
                if let Some(cond) = conds.last_mut() {
                    cond.active = cond.parent_active && !cond.taken;
                    cond.taken = true;
                }
            }
            "`endif" => {
                conds.pop();
            }
            _ if !active => {}
            "`define" => {
                let rest = line.trim_start().trim_start_matches("`define").trim_start();
                let (name, body) = split_define(rest);
                if !name.is_empty() && !name.contains('(') {
                    self.defines.insert(name.to_owned(), body.trim().to_owned());
                }
            }
            "`undef" => {
                if let Some(name) = words.next() {
                    self.defines.remove(name);
                }
            }
            "`include" => {
                let target = line
                    .trim_start()
                    .trim_start_matches("`include")
                    .trim()
                    .trim_matches(['"', '<', '>']);
                if depth >= MAX_INCLUDE_DEPTH {
                    return Err(HdlError::Parse {
                        line: line_no,
                        message: format!("includes nested deeper than {MAX_INCLUDE_DEPTH} levels"),
                    });
                }
                let resolved = self.include.and_then(|resolve| resolve(target));
                let Some(text) = resolved else {
                    return Err(HdlError::Parse {
                        line: line_no,
                        message: format!("included file not found: {target}"),
                    });
                };
                let start = self.tokens.len();
                self.file(&text, depth + 1, false)?;
                for token in self.tokens.get_mut(start..).unwrap_or_default() {
                    token.line = line_no;
                }
            }
            // `timescale, `default_nettype, `celldefine and the rest do not change headers.
            _ => {}
        }
        Ok(())
    }

    /// Replace each object-like macro use with its text, a bounded number of times.
    fn expand(&self, line: &str) -> String {
        if !line.contains('`') {
            return line.to_owned();
        }
        let mut current = line.to_owned();
        let mut expansions = 0;
        while let Some(start) = current.find('`') {
            let name_end = current
                .get(start + 1..)
                .and_then(|rest| rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')))
                .map_or(current.len(), |offset| start + 1 + offset);
            let name = current.get(start + 1..name_end).unwrap_or_default();
            let body = self.defines.get(name).cloned().unwrap_or_default();
            current.replace_range(start..name_end, &body);
            expansions += 1;
            if expansions >= MAX_EXPANSIONS_PER_LINE {
                break;
            }
        }
        current
    }
}

fn is_directive(line: &str) -> bool {
    const DIRECTIVES: [&str; 17] = [
        "`define",
        "`undef",
        "`ifdef",
        "`ifndef",
        "`elsif",
        "`else",
        "`endif",
        "`include",
        "`timescale",
        "`default_nettype",
        "`resetall",
        "`celldefine",
        "`endcelldefine",
        "`unconnected_drive",
        "`nounconnected_drive",
        "`pragma",
        "`line",
    ];
    let word = line.split_whitespace().next().unwrap_or_default();
    DIRECTIVES.contains(&word)
}

/// Split `NAME body` (or `NAME(args) body`) after `` `define ``.
fn split_define(rest: &str) -> (&str, &str) {
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let (name, body) = rest.split_at(end);
    if body.starts_with('(') {
        // A macro with arguments: keep its name with the bracket so it is skipped.
        return (rest.get(..end + 1).unwrap_or(name), body);
    }
    (name, body)
}

/// Turn one preprocessed line into tokens.
fn lex_line(line: &str, line_no: u32, out: &mut Vec<Token>) {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let push = |out: &mut Vec<Token>, kind, text: String| {
        out.push(Token {
            kind,
            text,
            line: line_no,
        });
    };
    while let Some(&c) = chars.get(i) {
        if c.is_whitespace() {
            i += 1;
        } else if c == '"' {
            let start = i;
            i += 1;
            while let Some(&d) = chars.get(i) {
                i += 1;
                if d == '\\' {
                    i += 1;
                } else if d == '"' {
                    break;
                }
            }
            push(out, TokKind::Str, collect(&chars, start, i));
        } else if c == '\\' {
            // An escaped identifier runs to the next white space.
            let start = i + 1;
            i += 1;
            while chars.get(i).is_some_and(|d| !d.is_whitespace()) {
                i += 1;
            }
            push(out, TokKind::Ident, collect(&chars, start, i));
        } else if c.is_ascii_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while chars
                .get(i)
                .is_some_and(|d| d.is_ascii_alphanumeric() || *d == '_' || *d == '$')
            {
                i += 1;
            }
            push(out, TokKind::Ident, collect(&chars, start, i));
        } else if c.is_ascii_digit()
            || c == '\'' && chars.get(i + 1).is_some_and(|d| d.is_ascii_alphanumeric())
        {
            let start = i;
            while chars
                .get(i)
                .is_some_and(|d| d.is_ascii_alphanumeric() || *d == '_' || *d == '\'' || *d == '.')
            {
                i += 1;
            }
            push(out, TokKind::Number, collect(&chars, start, i));
        } else {
            let pair: String = chars
                .get(i..i + 2)
                .map(|s| s.iter().collect())
                .unwrap_or_default();
            if matches!(
                pair.as_str(),
                "**" | "::" | "<<" | ">>" | "==" | "!=" | "<=" | ">="
            ) {
                push(out, TokKind::Sym, pair);
                i += 2;
            } else {
                push(out, TokKind::Sym, c.to_string());
                i += 1;
            }
        }
    }
}

fn collect(chars: &[char], start: usize, end: usize) -> String {
    chars
        .get(start..end.min(chars.len()))
        .unwrap_or_default()
        .iter()
        .collect()
}
