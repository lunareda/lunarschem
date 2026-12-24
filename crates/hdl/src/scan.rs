// SPDX-License-Identifier: GPL-3.0-or-later
//! A small scanner of Verilog, SystemVerilog, VHDL and Python text for the editor: comments, strings,
//! numbers, keywords, system tasks and compiler directives. Not a parser: it takes any text, also
//! one that is still being typed, and keeps every byte's place.

/// The language a file is scanned as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdlSyntax {
    Verilog,
    Vhdl,
    /// Tests for cocotb.
    Python,
    /// A SPICE netlist or model file.
    Spice,
    /// Any other text, which is not coloured.
    Text,
}

impl HdlSyntax {
    /// VHDL for `.vhd` and `.vhdl`, Python for `.py`, Verilog for everything else.
    #[must_use]
    pub fn for_path(path: &str) -> Self {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".vhd") || lower.ends_with(".vhdl") {
            Self::Vhdl
        } else if lower.ends_with(".py") {
            Self::Python
        } else {
            Self::Verilog
        }
    }
}

/// The class of a stretch of source.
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

/// Words of Verilog and SystemVerilog, sorted.
pub const VERILOG_KEYWORDS: &[&str] = &[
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

/// Words of VHDL, in lower case.
pub const VHDL_KEYWORDS: &[&str] = &[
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

/// Common VHDL types, packages and functions, in lower case.
pub const VHDL_TYPES: &[&str] = &[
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

/// Words of Python, sorted as the language lists them.
pub const PYTHON_KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

/// Where the Python string that starts at `i` ends: one in triple quotes can hold lines.
fn python_string_end(text: &str, i: usize) -> usize {
    let bytes = text.as_bytes();
    let quote = bytes.get(i).copied().unwrap_or(b'"');
    if bytes.get(i..i + 3) == Some(&[quote; 3]) {
        let close = if quote == b'"' { "\"\"\"" } else { "'''" };
        let rest = text.get(i + 3..).and_then(|rest| rest.find(close));
        return rest.map_or(text.len(), |n| i + 3 + n + 3);
    }
    let mut j = i + 1;
    while let Some(&b) = bytes.get(j) {
        match b {
            b'\\' => j += 1,
            b'\n' => return j,
            b if b == quote => return j + 1,
            _ => {}
        }
        j += 1;
    }
    bytes.len()
}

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

/// Split `text` into stretches of one class, as byte ranges that cover all of it.
#[must_use]
pub fn tokens(syntax: HdlSyntax, text: &str) -> Vec<(Token, usize, usize)> {
    if syntax == HdlSyntax::Text {
        return vec![(Token::Plain, 0, text.len())];
    }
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
            (HdlSyntax::Python, b'#', _) | (HdlSyntax::Spice, b';', _) => {
                (Token::Comment, line_end(bytes, i))
            }
            // `*` starts a comment and `.` a command only at the start of a line.
            (HdlSyntax::Spice, b'*' | b'.', _) if i == 0 || bytes.get(i - 1) == Some(&b'\n') => {
                if b == b'*' {
                    (Token::Comment, line_end(bytes, i))
                } else {
                    (Token::Keyword, word_end(bytes, i + 1))
                }
            }
            (HdlSyntax::Python, b'"' | b'\'', _) => (Token::String, python_string_end(text, i)),
            (HdlSyntax::Python, b'@', Some(n)) if n.is_ascii_alphabetic() => {
                (Token::Builtin, word_end(bytes, i + 1))
            }
            (HdlSyntax::Verilog | HdlSyntax::Vhdl, b'/', Some(b'*')) => {
                (Token::Comment, block_comment_end(text, i))
            }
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
            (HdlSyntax::Vhdl | HdlSyntax::Python | HdlSyntax::Spice, d, _)
                if d.is_ascii_digit() =>
            {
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
                    HdlSyntax::Python if PYTHON_KEYWORDS.contains(&word) => Token::Keyword,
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
                    _ => Token::Plain,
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
