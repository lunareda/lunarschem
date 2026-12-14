// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog module header reader.
//!
//! A module header comes in two styles, and both are common:
//!
//! ```verilog
//! module counter #(parameter WIDTH = 4) (input clk, output reg [WIDTH-1:0] q);  // ANSI
//!
//! module counter(clk, q);       // older style: names first,
//!   parameter WIDTH = 4;        // directions and widths in the body
//!   input clk;
//!   output [WIDTH-1:0] q;
//! ```
//!
//! The reader walks the tokens from [`crate::verilog_pre`], finds each `module`, and reads
//! its parameters and ports in either style. It skips `function` and `task` bodies, whose
//! `input` lines are not ports. It never judges the rest of the code.

use std::collections::HashMap;

use crate::expr::{MAX_LOOKUP_DEPTH, eval_int};
use crate::model::{BitRange, HdlLanguage, HdlModule, HdlParam, HdlPort, PortDir};
use crate::verilog_pre::{IncludeResolver, TokKind, Token, preprocess_and_lex};
use crate::{HdlError, MAX_MODULES, MAX_PARAMS, MAX_PORTS, MAX_SOURCE_BYTES};

/// Options for [`read_verilog_modules`].
#[derive(Default)]
pub struct VerilogReadOptions<'a> {
    /// Macros defined before the file is read (`+define+` on a simulator's command line).
    pub defines: HashMap<String, String>,
    /// Finds files named by `` `include ``; without one, an include is an error.
    pub include: Option<IncludeResolver<'a>>,
    /// Verilog or SystemVerilog, recorded on each module.
    pub language: Option<HdlLanguage>,
}

/// Read every module header in a Verilog file.
pub fn read_verilog_modules(
    text: &str,
    options: &VerilogReadOptions<'_>,
) -> Result<Vec<HdlModule>, HdlError> {
    if text.len() > MAX_SOURCE_BYTES {
        return Err(HdlError::TooLarge(format!(
            "the file is larger than {} MiB",
            MAX_SOURCE_BYTES / (1024 * 1024)
        )));
    }
    let tokens = preprocess_and_lex(text, &options.defines, options.include)?;
    let language = options.language.unwrap_or(HdlLanguage::Verilog);
    let mut reader = Reader {
        tokens: &tokens,
        pos: 0,
    };
    let mut modules = Vec::new();
    while let Some(token) = reader.next() {
        if token.kind == TokKind::Ident && matches!(token.text.as_str(), "module" | "macromodule") {
            if modules.len() >= MAX_MODULES {
                return Err(HdlError::TooLarge(format!(
                    "more than {MAX_MODULES} modules in one file"
                )));
            }
            let line = token.line;
            modules.push(reader.module(line, language)?);
        }
    }
    Ok(modules)
}

struct Reader<'a> {
    tokens: &'a [Token],
    pos: usize,
}

/// One port as found, before parameters are known.
struct RawPort {
    name: String,
    dir: Option<PortDir>,
    ty: String,
    range_text: Option<String>,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Option<&'a Token> {
        let token = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(token)
    }

    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn peek_is(&self, text: &str) -> bool {
        self.peek().is_some_and(|t| t.text == text)
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.peek_is(text) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn line(&self) -> u32 {
        self.peek()
            .or_else(|| self.tokens.last())
            .map_or(0, |t| t.line)
    }

    fn error(&self, message: impl Into<String>) -> HdlError {
        HdlError::Parse {
            line: self.line(),
            message: message.into(),
        }
    }

    fn module(&mut self, line: u32, language: HdlLanguage) -> Result<HdlModule, HdlError> {
        // Lifetime keywords such as `automatic` may sit between `module` and the name.
        self.eat("automatic");
        self.eat("static");
        let name = match self.next() {
            Some(t) if t.kind == TokKind::Ident => t.text.clone(),
            _ => return Err(self.error("expected a module name after `module`")),
        };
        // SystemVerilog package imports in the header.
        while self.peek_is("import") {
            self.skip_past(";")?;
        }
        let mut params = Vec::new();
        let header_params = self.eat("#");
        if header_params {
            let items = self.bracketed_items()?;
            for item in items {
                read_param_item(&item, &mut params);
            }
        }
        let mut ports = Vec::new();
        let mut ansi = false;
        if self.peek_is("(") {
            let items = self.bracketed_items()?;
            let mut last: Option<RawPort> = None;
            for item in items {
                let port = read_port_item(&item, last.as_ref())
                    .map_err(|message| self.error(format!("module {name}: {message}")))?;
                if let Some(port) = port {
                    ansi |= port.dir.is_some();
                    last = Some(RawPort {
                        name: String::new(),
                        dir: port.dir,
                        ty: port.ty.clone(),
                        range_text: port.range_text.clone(),
                    });
                    ports.push(port);
                }
                if ports.len() > MAX_PORTS {
                    return Err(HdlError::TooLarge(format!("more than {MAX_PORTS} ports")));
                }
            }
        }
        if !self.eat(";") {
            return Err(self.error(format!("module {name}: expected `;` after the header")));
        }
        self.body(&name, &mut ports, &mut params, header_params, ansi)?;
        if params.len() > MAX_PARAMS {
            return Err(HdlError::TooLarge(format!(
                "more than {MAX_PARAMS} parameters"
            )));
        }
        Ok(finish_module(name, language, line, ports, params))
    }

    /// Read the module body up to `endmodule`, filling in older-style port declarations
    /// and body parameters.
    fn body(
        &mut self,
        name: &str,
        ports: &mut [RawPort],
        params: &mut Vec<HdlParam>,
        header_params: bool,
        ansi: bool,
    ) -> Result<(), HdlError> {
        loop {
            let Some(token) = self.next() else {
                return Err(self.error(format!("module {name}: missing `endmodule`")));
            };
            match token.text.as_str() {
                "endmodule" => return Ok(()),
                "module" | "macromodule" => {
                    return Err(self.error(format!("module {name}: missing `endmodule`")));
                }
                "function" => self.skip_to_keyword("endfunction")?,
                "task" => self.skip_to_keyword("endtask")?,
                "parameter" if !header_params => {
                    let items = self.statement_items()?;
                    for (index, item) in items.iter().enumerate() {
                        let mut item = item.clone();
                        if index == 0 {
                            item.insert(0, "parameter".to_owned());
                        }
                        read_param_item(&item, params);
                    }
                }
                "input" | "output" | "inout" if !ansi => {
                    let dir = dir_of(&token.text);
                    let items = self.statement_items()?;
                    let mut first = items.first().cloned().unwrap_or_default();
                    first.insert(0, token.text.clone());
                    let mut last: Option<RawPort> = None;
                    for (index, item) in items.iter().enumerate() {
                        let item = if index == 0 { &first } else { item };
                        let Ok(Some(found)) = read_port_item(item, last.as_ref()) else {
                            continue;
                        };
                        if let Some(port) = ports.iter_mut().find(|p| p.name == found.name) {
                            port.dir = dir;
                            port.ty = found.ty.clone();
                            port.range_text = found.range_text.clone();
                        }
                        last = Some(found);
                    }
                }
                _ => {}
            }
        }
    }

    /// Items of a `( ... )` list split at top-level commas, each as its token texts.
    fn bracketed_items(&mut self) -> Result<Vec<Vec<String>>, HdlError> {
        if !self.eat("(") {
            return Err(self.error("expected `(`"));
        }
        let mut items = Vec::new();
        let mut current = Vec::new();
        let mut depth = 0usize;
        loop {
            let Some(token) = self.next() else {
                return Err(self.error("unclosed `(` in the module header"));
            };
            match token.text.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" if depth == 0 => {
                    if !current.is_empty() {
                        items.push(current);
                    }
                    return Ok(items);
                }
                ")" | "]" | "}" => depth = depth.saturating_sub(1),
                "," if depth == 0 => {
                    items.push(std::mem::take(&mut current));
                    continue;
                }
                ";" => return Err(self.error("unexpected `;` inside the module header")),
                _ => {}
            }
            current.push(token.text.clone());
        }
    }

    /// Items of a statement up to `;`, split at top-level commas.
    fn statement_items(&mut self) -> Result<Vec<Vec<String>>, HdlError> {
        let mut items = Vec::new();
        let mut current = Vec::new();
        let mut depth = 0usize;
        loop {
            let Some(token) = self.next() else {
                return Err(self.error("missing `;`"));
            };
            match token.text.as_str() {
                ";" if depth == 0 => {
                    items.push(current);
                    return Ok(items);
                }
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth = depth.saturating_sub(1),
                "," if depth == 0 => {
                    items.push(std::mem::take(&mut current));
                    continue;
                }
                _ => {}
            }
            current.push(token.text.clone());
        }
    }

    fn skip_past(&mut self, text: &str) -> Result<(), HdlError> {
        while let Some(token) = self.next() {
            if token.text == text {
                return Ok(());
            }
        }
        Err(self.error(format!("missing `{text}`")))
    }

    fn skip_to_keyword(&mut self, keyword: &str) -> Result<(), HdlError> {
        while let Some(token) = self.next() {
            if token.text == keyword {
                return Ok(());
            }
            if token.text == "endmodule" {
                return Err(self.error(format!("missing `{keyword}`")));
            }
        }
        Err(self.error(format!("missing `{keyword}`")))
    }
}

fn dir_of(word: &str) -> Option<PortDir> {
    match word {
        "input" => Some(PortDir::In),
        "output" => Some(PortDir::Out),
        "inout" | "ref" => Some(PortDir::InOut),
        _ => None,
    }
}

/// Net and variable type words that may sit between a direction and a port name.
const TYPE_WORDS: [&str; 16] = [
    "wire", "reg", "logic", "bit", "tri", "wand", "wor", "triand", "trior", "tri0", "tri1",
    "uwire", "var", "integer", "signed", "unsigned",
];

/// Read one item of a port list: `input wire [7:0] d`, `q`, or `.a(b)`.
fn read_port_item(item: &[String], last: Option<&RawPort>) -> Result<Option<RawPort>, String> {
    let mut words = item.iter().map(String::as_str).peekable();
    let Some(&first) = words.peek() else {
        return Ok(None);
    };
    if first == "." {
        return Err("named port expressions (`.a(b)`) are not supported yet".to_owned());
    }
    let mut dir = dir_of(first);
    if dir.is_some() {
        words.next();
    }
    let mut ty = Vec::new();
    let mut range_text = None;
    let mut name = None;
    while let Some(word) = words.next() {
        if TYPE_WORDS.contains(&word) {
            ty.push(word.to_owned());
        } else if word == "[" {
            let mut depth = 1usize;
            let mut inside = Vec::new();
            for inner in words.by_ref() {
                match inner {
                    "[" => depth += 1,
                    "]" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                inside.push(inner);
            }
            if name.is_none() {
                // A packed range before the name; a second one (2-D packed) is kept as text.
                range_text = Some(match range_text {
                    None => inside.join(""),
                    Some(previous) => format!("{previous}][{}", inside.join("")),
                });
            } else {
                return Err(format!(
                    "port {} is an array; arrays of ports are not supported yet",
                    name.unwrap_or_default()
                ));
            }
        } else if word == "=" {
            break;
        } else if name.is_none() {
            if words
                .peek()
                .is_some_and(|next| *next == "." || is_identifier(next))
                && dir.is_none()
            {
                return Err(format!(
                    "port {word} uses an interface; interface ports are not supported yet"
                ));
            }
            if words.peek().is_some_and(|next| is_identifier(next)) {
                // A user-defined type before the name (`input my_t x`).
                ty.push(word.to_owned());
            } else {
                name = Some(word.to_owned());
            }
        }
    }
    let Some(name) = name else {
        return Ok(None);
    };
    // In an ANSI list, a port with no direction or type takes the previous port's.
    if dir.is_none()
        && ty.is_empty()
        && range_text.is_none()
        && let Some(previous) = last
    {
        dir = previous.dir;
        ty = vec![previous.ty.clone()]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect();
        range_text.clone_from(&previous.range_text);
    }
    Ok(Some(RawPort {
        name,
        dir,
        ty: ty.join(" "),
        range_text,
    }))
}

fn is_identifier(word: &str) -> bool {
    word.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && !TYPE_WORDS.contains(&word)
}

/// Read one parameter item: `parameter integer W = 8`, `W = 8` or `parameter type T = logic`.
fn read_param_item(item: &[String], params: &mut Vec<HdlParam>) {
    let Some(eq) = item.iter().position(|w| w == "=") else {
        return;
    };
    if item.first().is_some_and(|w| w == "localparam") {
        return;
    }
    let Some(name) = item.get(..eq).and_then(|head| head.last()) else {
        return;
    };
    if name == "]" || !is_identifier(name) && name != "type" {
        return;
    }
    let default = item.get(eq + 1..).unwrap_or_default().join(" ");
    params.push(HdlParam {
        name: name.clone(),
        default,
    });
}

fn finish_module(
    name: String,
    language: HdlLanguage,
    line: u32,
    raw_ports: Vec<RawPort>,
    params: Vec<HdlParam>,
) -> HdlModule {
    let defaults: HashMap<&str, &str> = params
        .iter()
        .map(|p| (p.name.as_str(), p.default.as_str()))
        .collect();
    let ports: Vec<HdlPort> = raw_ports
        .into_iter()
        .map(|raw| {
            let range = raw
                .range_text
                .as_deref()
                .and_then(|text| eval_range(text, &defaults));
            HdlPort {
                name: raw.name,
                dir: raw.dir.unwrap_or(PortDir::InOut),
                ty: raw.ty,
                range_text: raw.range_text,
                range,
                is_logic: true,
            }
        })
        .collect();
    let is_testbench_like = ports.is_empty();
    HdlModule {
        name,
        language,
        ports,
        params,
        line,
        is_testbench_like,
    }
}

/// Work out `msb:lsb` with the parameter defaults.
fn eval_range(text: &str, defaults: &HashMap<&str, &str>) -> Option<BitRange> {
    if text.contains("][") {
        return None;
    }
    let (left, right) = text.split_once(':')?;
    let lookup = make_lookup(defaults, 0);
    Some(BitRange {
        left: eval_int(left, &lookup)?,
        right: eval_int(right, &lookup)?,
    })
}

fn make_lookup<'a>(
    defaults: &'a HashMap<&'a str, &'a str>,
    depth: u32,
) -> impl Fn(&str) -> Option<i64> + 'a {
    move |name: &str| {
        if depth >= MAX_LOOKUP_DEPTH {
            return None;
        }
        let text = defaults.get(name)?;
        eval_int(text, &make_lookup_boxed(defaults, depth + 1))
    }
}

fn make_lookup_boxed<'a>(
    defaults: &'a HashMap<&'a str, &'a str>,
    depth: u32,
) -> crate::expr::BoxedLookup<'a> {
    Box::new(make_lookup(defaults, depth))
}
