// SPDX-License-Identifier: GPL-3.0-or-later
//! Colouring of Verilog, SystemVerilog and VHDL in the Digital panel.
//!
//! A small scanner, not a parser: comments, strings, numbers, keywords,
//! system tasks and compiler directives. Text past a size limit is shown plain.

use egui::text::LayoutJob;
use egui::{Color32, FontId, Stroke, TextFormat};
use ferroschem_hdl::Severity;

use crate::style::theme::UiTheme;

/// Largest source coloured per frame; longer text is drawn plain.
pub const MAX_HDL_HIGHLIGHT_BYTES: usize = 512 * 1024;

/// The language a file is coloured as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdlSyntax {
    Verilog,
    Vhdl,
}

impl HdlSyntax {
    /// VHDL for `.vhd` and `.vhdl`, Verilog for everything else.
    #[must_use]
    pub fn for_path(path: &str) -> Self {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".vhd") || lower.ends_with(".vhdl") {
            Self::Vhdl
        } else {
            Self::Verilog
        }
    }
}

/// The colour class of a stretch of source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Plain,
    Keyword,
    /// A system task (`$display`), a directive (`` `timescale ``) or a VHDL type.
    Builtin,
    String,
    Comment,
    Number,
}

const VERILOG_KEYWORDS: &[&str] = &[
    "always",
    "always_comb",
    "always_ff",
    "always_latch",
    "and",
    "assign",
    "automatic",
    "begin",
    "bit",
    "buf",
    "case",
    "casex",
    "casez",
    "default",
    "defparam",
    "disable",
    "do",
    "else",
    "end",
    "endcase",
    "endfunction",
    "endgenerate",
    "endinterface",
    "endmodule",
    "endpackage",
    "endtask",
    "enum",
    "for",
    "force",
    "forever",
    "fork",
    "function",
    "generate",
    "genvar",
    "if",
    "import",
    "initial",
    "inout",
    "input",
    "int",
    "integer",
    "interface",
    "join",
    "localparam",
    "logic",
    "module",
    "nand",
    "negedge",
    "nor",
    "not",
    "or",
    "output",
    "package",
    "parameter",
    "posedge",
    "real",
    "realtime",
    "reg",
    "release",
    "repeat",
    "return",
    "signed",
    "struct",
    "supply0",
    "supply1",
    "task",
    "time",
    "tri",
    "typedef",
    "unsigned",
    "while",
    "wire",
    "xnor",
    "xor",
];

const VHDL_KEYWORDS: &[&str] = &[
    "abs",
    "after",
    "all",
    "and",
    "architecture",
    "array",
    "assert",
    "attribute",
    "begin",
    "block",
    "body",
    "case",
    "component",
    "configuration",
    "constant",
    "downto",
    "else",
    "elsif",
    "end",
    "entity",
    "exit",
    "file",
    "for",
    "function",
    "generate",
    "generic",
    "if",
    "in",
    "inout",
    "is",
    "library",
    "loop",
    "map",
    "mod",
    "nand",
    "next",
    "nor",
    "not",
    "null",
    "of",
    "on",
    "or",
    "others",
    "out",
    "package",
    "port",
    "procedure",
    "process",
    "range",
    "record",
    "report",
    "return",
    "rem",
    "select",
    "severity",
    "signal",
    "subtype",
    "then",
    "to",
    "type",
    "until",
    "use",
    "variable",
    "wait",
    "when",
    "while",
    "with",
    "xnor",
    "xor",
];

const VHDL_TYPES: &[&str] = &[
    "bit",
    "bit_vector",
    "boolean",
    "character",
    "ieee",
    "integer",
    "natural",
    "numeric_std",
    "positive",
    "real",
    "rising_edge",
    "falling_edge",
    "signed",
    "std",
    "std_logic",
    "std_logic_1164",
    "std_logic_vector",
    "std_ulogic",
    "std_ulogic_vector",
    "string",
    "time",
    "unsigned",
    "work",
];

fn word_end(bytes: &[u8], mut i: usize) -> usize {
    while bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$')
    {
        i += 1;
    }
    i
}

fn line_end(bytes: &[u8], i: usize) -> usize {
    bytes
        .get(i..)
        .and_then(|rest| rest.iter().position(|b| *b == b'\n'))
        .map_or(bytes.len(), |n| i + n)
}

fn block_comment_end(text: &str, i: usize) -> usize {
    text.get(i + 2..)
        .and_then(|rest| rest.find("*/"))
        .map_or(text.len(), |n| i + 2 + n + 2)
}

fn string_end(bytes: &[u8], i: usize, doubled_quote: bool) -> usize {
    let mut j = i + 1;
    while let Some(&b) = bytes.get(j) {
        if b == b'\n' {
            return j;
        }
        if !doubled_quote && b == b'\\' {
            j += 2;
            continue;
        }
        if b == b'"' {
            if doubled_quote && bytes.get(j + 1) == Some(&b'"') {
                j += 2;
                continue;
            }
            return j + 1;
        }
        j += 1;
    }
    bytes.len()
}

/// A Verilog number: digits, then perhaps `'` with a base and its digits.
fn verilog_number_end(bytes: &[u8], mut i: usize) -> usize {
    while bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_digit() || *b == b'_' || *b == b'.')
    {
        i += 1;
    }
    if bytes.get(i) == Some(&b'\'') {
        i += 1;
        if bytes.get(i).is_some_and(|b| matches!(b, b's' | b'S')) {
            i += 1;
        }
        if bytes
            .get(i)
            .is_some_and(|b| matches!(b.to_ascii_lowercase(), b'b' | b'o' | b'd' | b'h'))
        {
            i += 1;
        }
        while bytes.get(i).is_some_and(|b| {
            b.is_ascii_hexdigit() || matches!(b, b'_' | b'x' | b'X' | b'z' | b'Z' | b'?')
        }) {
            i += 1;
        }
    }
    i
}

/// Split `text` into coloured stretches, as byte ranges.
#[must_use]
pub fn tokens(syntax: HdlSyntax, text: &str) -> Vec<(Token, usize, usize)> {
    let bytes = text.as_bytes();
    let mut out: Vec<(Token, usize, usize)> = Vec::new();
    let mut push = |token: Token, start: usize, end: usize| {
        if end <= start {
            return;
        }
        match out.last_mut() {
            Some(last) if last.0 == token && last.2 == start => last.2 = end,
            _ => out.push((token, start, end)),
        }
    };
    let mut i = 0usize;
    while let Some(&b) = bytes.get(i) {
        let next = bytes.get(i + 1).copied();
        let (token, end) = match (syntax, b, next) {
            (HdlSyntax::Verilog, b'/', Some(b'/')) | (HdlSyntax::Vhdl, b'-', Some(b'-')) => {
                (Token::Comment, line_end(bytes, i))
            }
            (_, b'/', Some(b'*')) => (Token::Comment, block_comment_end(text, i)),
            (_, b'"', _) => (
                Token::String,
                string_end(bytes, i, syntax == HdlSyntax::Vhdl),
            ),
            (HdlSyntax::Vhdl, b'\'', _) if bytes.get(i + 2) == Some(&b'\'') => {
                (Token::String, i + 3)
            }
            (HdlSyntax::Verilog, b'`' | b'$', _) => (Token::Builtin, word_end(bytes, i + 1)),
            (HdlSyntax::Verilog, b'\'', Some(n)) if n.is_ascii_alphanumeric() => {
                (Token::Number, verilog_number_end(bytes, i))
            }
            (HdlSyntax::Verilog, d, _) if d.is_ascii_digit() => {
                (Token::Number, verilog_number_end(bytes, i))
            }
            (HdlSyntax::Vhdl, d, _) if d.is_ascii_digit() => {
                let mut j = i;
                while bytes
                    .get(j)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'#'))
                {
                    j += 1;
                }
                (Token::Number, j)
            }
            (_, c, _) if c.is_ascii_alphabetic() || c == b'_' => {
                let end = word_end(bytes, i);
                let word = text.get(i..end).unwrap_or("");
                let token = match syntax {
                    HdlSyntax::Verilog if VERILOG_KEYWORDS.contains(&word) => Token::Keyword,
                    HdlSyntax::Vhdl => {
                        let lower = word.to_ascii_lowercase();
                        if bytes.get(end) == Some(&b'"') && lower.len() == 1 {
                            // A bit string such as x"FF".
                            Token::String
                        } else if VHDL_KEYWORDS.contains(&lower.as_str()) {
                            Token::Keyword
                        } else if VHDL_TYPES.contains(&lower.as_str()) {
                            Token::Builtin
                        } else {
                            Token::Plain
                        }
                    }
                    HdlSyntax::Verilog => Token::Plain,
                };
                let end = if token == Token::String {
                    string_end(bytes, end, true)
                } else {
                    end
                };
                (token, end)
            }
            _ => {
                // One character, kept whole.
                let len = text
                    .get(i..)
                    .and_then(|rest| rest.chars().next())
                    .map_or(1, char::len_utf8);
                (Token::Plain, i + len)
            }
        };
        let mut end = end.max(i + 1).min(bytes.len());
        while !text.is_char_boundary(end) {
            end += 1;
        }
        push(token, i, end);
        i = end;
    }
    out
}

/// A layout job colouring `text` as `syntax`. Lines in `marks` (from 1) are
/// underlined and tinted in their message's colour, errors over warnings.
#[must_use]
pub fn highlight_hdl(
    syntax: HdlSyntax,
    text: &str,
    marks: &[(u32, Severity)],
    wrap_width: f32,
    font_id: FontId,
    theme: &UiTheme,
) -> LayoutJob {
    let syntax_colors = theme.syntax();
    let color = |token: Token| -> Color32 {
        match token {
            Token::Plain => theme.text_primary,
            Token::Keyword => syntax_colors.keyword,
            Token::Builtin => theme.accent,
            Token::String => syntax_colors.string,
            Token::Comment => theme.text_muted,
            Token::Number => syntax_colors.number,
        }
    };
    let mark_color = |line: u32| -> Option<Color32> {
        let mut found = None;
        for (_, severity) in marks.iter().filter(|(l, _)| *l == line) {
            match severity {
                Severity::Error => return Some(theme.danger),
                Severity::Warning => found = Some(theme.warning),
                Severity::Note => {}
            }
        }
        found
    };
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let format = |token: Token, line: u32| {
        let mut format = TextFormat {
            font_id: font_id.clone(),
            color: color(token),
            italics: token == Token::Comment,
            ..Default::default()
        };
        if let Some(mark) = mark_color(line) {
            format.underline = Stroke::new(1.5_f32, mark);
            format.background = mark.gamma_multiply(0.15);
        }
        format
    };
    if text.len() > MAX_HDL_HIGHLIGHT_BYTES {
        job.append(text, 0.0, format(Token::Plain, 0));
        return job;
    }
    let mut line = 1u32;
    for (token, start, end) in tokens(syntax, text) {
        let Some(slice) = text.get(start..end) else {
            continue;
        };
        if marks.is_empty() {
            job.append(slice, 0.0, format(token, 0));
            continue;
        }
        // Split at line ends so a mark covers only its own line.
        for piece in slice.split_inclusive('\n') {
            job.append(piece, 0.0, format(token, line));
            if piece.ends_with('\n') {
                line = line.saturating_add(1);
            }
        }
    }
    job
}

#[cfg(test)]
mod tests;
