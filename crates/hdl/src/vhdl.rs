// SPDX-License-Identifier: GPL-3.0-or-later
//! VHDL entity header reader.
//!
//! In VHDL a block's outside is its `entity`, and its inside is a separate `architecture`:
//!
//! ```vhdl
//! entity counter is
//!   generic (WIDTH : natural := 4);
//!   port (clk : in std_logic;
//!         q   : out std_logic_vector(WIDTH - 1 downto 0));
//! end entity counter;
//! ```
//!
//! The reader finds each entity and reads its generics and ports. VHDL ignores case, so
//! keywords are compared in lower case, while names keep the case they were written in.
//! `std_logic` and `std_ulogic` become single pins and the vector types become buses;
//! other types (an integer, a record) are kept, but marked as not a logic pin.

use std::collections::HashMap;

use crate::expr::{MAX_LOOKUP_DEPTH, eval_int};
use crate::model::{BitRange, HdlLanguage, HdlModule, HdlParam, HdlPort, PortDir};
use crate::{HdlError, MAX_MODULES, MAX_PARAMS, MAX_PORTS, MAX_SOURCE_BYTES};

/// Read every entity header in a VHDL file.
pub fn read_vhdl_entities(text: &str) -> Result<Vec<HdlModule>, HdlError> {
    if text.len() > MAX_SOURCE_BYTES {
        return Err(HdlError::TooLarge(format!(
            "the file is larger than {} MiB",
            MAX_SOURCE_BYTES / (1024 * 1024)
        )));
    }
    let tokens = lex(text);
    let mut entities = Vec::new();
    let mut pos = 0;
    while let Some(token) = tokens.get(pos) {
        pos += 1;
        let is_entity = token.lower == "entity"
            && tokens.get(pos + 1).is_some_and(|t| t.lower == "is")
            && tokens.get(pos).is_some_and(|t| t.is_ident);
        if !is_entity {
            continue;
        }
        if entities.len() >= MAX_MODULES {
            return Err(HdlError::TooLarge(format!(
                "more than {MAX_MODULES} entities in one file"
            )));
        }
        let line = token.line;
        let name = tokens.get(pos).map(|t| t.text.clone()).unwrap_or_default();
        pos += 2;
        let mut reader = Reader {
            tokens: &tokens,
            pos,
        };
        entities.push(reader.entity(name, line)?);
        pos = reader.pos;
    }
    Ok(entities)
}

#[derive(Debug, Clone)]
struct Tok {
    text: String,
    lower: String,
    line: u32,
    is_ident: bool,
}

fn lex(text: &str) -> Vec<Tok> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = 1u32;
    let mut push = |text: String, line: u32, is_ident: bool| {
        out.push(Tok {
            lower: text.to_ascii_lowercase(),
            text,
            line,
            is_ident,
        });
    };
    while let Some(&c) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        if c == '\n' {
            line = line.saturating_add(1);
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '-' && next == Some('-') {
            while chars.get(i).is_some_and(|d| *d != '\n') {
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            i += 2;
            while let Some(&d) = chars.get(i) {
                if d == '\n' {
                    line = line.saturating_add(1);
                }
                if d == '*' && chars.get(i + 1) == Some(&'/') {
                    i += 2;
                    break;
                }
                i += 1;
            }
        } else if c == '"' {
            let start = i;
            i += 1;
            while chars.get(i).is_some_and(|d| *d != '"' && *d != '\n') {
                i += 1;
            }
            i += 1;
            push(collect(&chars, start, i), line, false);
        } else if c == '\'' && chars.get(i + 2) == Some(&'\'') {
            // A character literal such as '0'.
            push(collect(&chars, i, i + 3), line, false);
            i += 3;
        } else if c.is_ascii_alphabetic() || c == '\\' {
            let start = i;
            if c == '\\' {
                i += 1;
                while chars.get(i).is_some_and(|d| *d != '\\' && *d != '\n') {
                    i += 1;
                }
                i += 1;
            } else {
                while chars
                    .get(i)
                    .is_some_and(|d| d.is_ascii_alphanumeric() || *d == '_')
                {
                    i += 1;
                }
            }
            push(collect(&chars, start, i), line, true);
        } else if c.is_ascii_digit() {
            let start = i;
            while chars
                .get(i)
                .is_some_and(|d| d.is_ascii_alphanumeric() || *d == '_' || *d == '.' || *d == '#')
            {
                i += 1;
            }
            push(collect(&chars, start, i), line, false);
        } else {
            let pair: String = [Some(c), next].iter().flatten().collect();
            if matches!(pair.as_str(), ":=" | "<=" | "=>" | "**" | "/=" | ">=") {
                push(pair, line, false);
                i += 2;
            } else {
                push(c.to_string(), line, false);
                i += 1;
            }
        }
    }
    out
}

fn collect(chars: &[char], start: usize, end: usize) -> String {
    chars
        .get(start..end.min(chars.len()))
        .unwrap_or_default()
        .iter()
        .collect()
}

struct Reader<'a> {
    tokens: &'a [Tok],
    pos: usize,
}

impl Reader<'_> {
    fn peek_lower(&self) -> &str {
        self.tokens.get(self.pos).map_or("", |t| t.lower.as_str())
    }

    fn error(&self, message: impl Into<String>) -> HdlError {
        let line = self
            .tokens
            .get(self.pos)
            .or_else(|| self.tokens.last())
            .map_or(0, |t| t.line);
        HdlError::Parse {
            line,
            message: message.into(),
        }
    }

    fn entity(&mut self, name: String, line: u32) -> Result<HdlModule, HdlError> {
        let mut generics = Vec::new();
        let mut ports = Vec::new();
        loop {
            match self.peek_lower() {
                "generic" => {
                    self.pos += 1;
                    for item in self.clause_items()? {
                        read_generic(&item, &mut generics);
                    }
                }
                "port" => {
                    self.pos += 1;
                    for item in self.clause_items()? {
                        read_ports(&item, &mut ports)
                            .map_err(|message| self.error(format!("entity {name}: {message}")))?;
                        if ports.len() > MAX_PORTS {
                            return Err(HdlError::TooLarge(format!("more than {MAX_PORTS} ports")));
                        }
                    }
                }
                "end" | "begin" => break,
                "" => return Err(self.error(format!("entity {name}: missing `end`"))),
                _ => self.pos += 1,
            }
        }
        if generics.len() > MAX_PARAMS {
            return Err(HdlError::TooLarge(format!(
                "more than {MAX_PARAMS} generics"
            )));
        }
        // Skip to the `;` that ends the entity.
        while let Some(token) = self.tokens.get(self.pos) {
            self.pos += 1;
            if token.text == ";" {
                break;
            }
        }
        let defaults: HashMap<String, String> = generics
            .iter()
            .map(|g: &HdlParam| (g.name.to_ascii_lowercase(), g.default.clone()))
            .collect();
        for port in &mut ports {
            if let Some(text) = &port.range_text {
                port.range = eval_range(text, &defaults);
            }
        }
        let is_testbench_like = ports.is_empty();
        Ok(HdlModule {
            name,
            language: HdlLanguage::Vhdl,
            ports,
            params: generics,
            line,
            is_testbench_like,
        })
    }

    /// The items of `( a ; b ; c ) ;`, each as its tokens.
    fn clause_items(&mut self) -> Result<Vec<Vec<Tok>>, HdlError> {
        if self.tokens.get(self.pos).is_none_or(|t| t.text != "(") {
            return Err(self.error("expected `(`"));
        }
        self.pos += 1;
        let mut items = Vec::new();
        let mut current = Vec::new();
        let mut depth = 0usize;
        loop {
            let Some(token) = self.tokens.get(self.pos) else {
                return Err(self.error("unclosed `(` in the entity header"));
            };
            self.pos += 1;
            match token.text.as_str() {
                "(" => depth += 1,
                ")" if depth == 0 => {
                    if !current.is_empty() {
                        items.push(current);
                    }
                    if self.tokens.get(self.pos).is_some_and(|t| t.text == ";") {
                        self.pos += 1;
                    }
                    return Ok(items);
                }
                ")" => depth -= 1,
                ";" if depth == 0 => {
                    items.push(std::mem::take(&mut current));
                    continue;
                }
                _ => {}
            }
            current.push(token.clone());
        }
    }
}

/// Split `a, b : rest` into the names and the rest.
fn split_names(item: &[Tok]) -> Option<(Vec<String>, &[Tok])> {
    let colon = item.iter().position(|t| t.text == ":")?;
    let names = item
        .get(..colon)?
        .iter()
        .filter(|t| t.is_ident && t.lower != "signal" && t.lower != "constant")
        .map(|t| t.text.clone())
        .collect();
    Some((names, item.get(colon + 1..)?))
}

fn read_generic(item: &[Tok], generics: &mut Vec<HdlParam>) {
    let Some((names, rest)) = split_names(item) else {
        return;
    };
    let default = rest
        .iter()
        .position(|t| t.text == ":=")
        .and_then(|eq| rest.get(eq + 1..))
        .map(join)
        .unwrap_or_default();
    for name in names {
        generics.push(HdlParam {
            name,
            default: default.clone(),
        });
    }
}

const SCALAR_LOGIC: [&str; 3] = ["std_logic", "std_ulogic", "bit"];
const VECTOR_LOGIC: [&str; 5] = [
    "std_logic_vector",
    "std_ulogic_vector",
    "bit_vector",
    "signed",
    "unsigned",
];

fn read_ports(item: &[Tok], ports: &mut Vec<HdlPort>) -> Result<(), String> {
    let Some((names, rest)) = split_names(item) else {
        return Ok(());
    };
    let mut rest = rest.iter().peekable();
    let dir = match rest.peek().map(|t| t.lower.as_str()) {
        Some("in") => PortDir::In,
        Some("out" | "buffer") => PortDir::Out,
        Some("inout") => PortDir::InOut,
        Some("linkage") => return Err("linkage ports are not supported".to_owned()),
        _ => PortDir::In,
    };
    if rest
        .peek()
        .is_some_and(|t| matches!(t.lower.as_str(), "in" | "out" | "buffer" | "inout"))
    {
        rest.next();
    }
    let rest: Vec<&Tok> = rest.collect();
    // The type name may be qualified (`ieee.numeric_std.unsigned`); take its last part.
    let ty_end = rest
        .iter()
        .position(|t| t.text == "(" || t.text == ":=" || t.lower == "range")
        .unwrap_or(rest.len());
    let ty = rest
        .get(..ty_end)
        .and_then(|head| head.iter().rev().find(|t| t.is_ident))
        .map(|t| t.lower.clone())
        .unwrap_or_default();
    let is_vector = VECTOR_LOGIC.contains(&ty.as_str());
    let is_logic = is_vector || SCALAR_LOGIC.contains(&ty.as_str());
    let range_text = if is_vector {
        let inner = rest
            .get(ty_end..)
            .filter(|tail| tail.first().is_some_and(|t| t.text == "("))
            .map(|tail| {
                let mut depth = 0usize;
                let mut inside = Vec::new();
                for t in tail.iter().skip(1) {
                    match t.text.as_str() {
                        "(" => depth += 1,
                        ")" if depth == 0 => break,
                        ")" => depth -= 1,
                        _ => {}
                    }
                    inside.push((*t).clone());
                }
                join(&inside)
            });
        // An unconstrained vector keeps an empty range, so its width reads as unknown.
        Some(inner.unwrap_or_default())
    } else {
        None
    };
    for name in names {
        ports.push(HdlPort {
            name,
            dir,
            ty: ty.clone(),
            range_text: range_text.clone(),
            range: None,
            is_logic,
        });
    }
    Ok(())
}

fn join(tokens: &[Tok]) -> String {
    let words: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
    words.join(" ")
}

/// Work out `hi downto lo` or `lo to hi` with the generic defaults.
fn eval_range(text: &str, defaults: &HashMap<String, String>) -> Option<BitRange> {
    let lower = text.to_ascii_lowercase();
    let (left, right) = lower
        .split_once(" downto ")
        .or_else(|| lower.split_once(" to "))?;
    let lookup = lookup(defaults, 0);
    Some(BitRange {
        left: eval_int(left, &*lookup)?,
        right: eval_int(right, &*lookup)?,
    })
}

fn lookup<'a>(defaults: &'a HashMap<String, String>, depth: u32) -> crate::expr::BoxedLookup<'a> {
    Box::new(move |name: &str| {
        if depth >= MAX_LOOKUP_DEPTH {
            return None;
        }
        let text = defaults.get(&name.to_ascii_lowercase())?;
        eval_int(&text.to_ascii_lowercase(), &*lookup(defaults, depth + 1))
    })
}
