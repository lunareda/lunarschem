// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust Verilog-A (`.va`) module metadata parser, deterministic SHA-256
//! cache keying, and native `.fsym` OSDI symbol generator (`wasm32`-clean).
//!
//! Tier 2 custom models compile `.va` sources into `.osdi` shared objects via
//! OpenVAF on Desktop, CLI, or `sim-bridge`, and emit standard `ngspice`
//! `N<name> <pins> <model>` instances alongside `.model <model> <va_module>`
//! cards via `device_model` template expansion.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::SimError;

/// Maximum accepted Verilog-A source length (1 MiB).
pub const MAX_VERILOGA_BYTES: usize = 1024 * 1024;
/// Maximum accepted module port count.
pub const MAX_VERILOGA_PORTS: usize = 256;
/// Maximum accepted module parameter count.
pub const MAX_VERILOGA_PARAMS: usize = 256;

/// Direction of a Verilog-A module port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerilogAPortDir {
    In,
    Out,
    InOut,
}

impl VerilogAPortDir {
    #[must_use]
    pub const fn fsym_dir(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
            Self::InOut => "inout",
        }
    }
}

/// Extracted port declaration from a Verilog-A module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerilogAPort {
    pub name: String,
    pub dir: VerilogAPortDir,
    pub discipline: String,
}

/// Extracted parameter declaration from a Verilog-A module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerilogAParam {
    pub name: String,
    pub ty: String,
    pub default: String,
}

/// Parsed Verilog-A module interface (`module <name>(...); ... endmodule`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerilogAModule {
    pub name: String,
    pub ports: Vec<VerilogAPort>,
    pub params: Vec<VerilogAParam>,
}

/// Validate that `ident` is a safe ASCII Verilog-A identifier (`[A-Za-z_][A-Za-z0-9_]*`).
#[must_use]
pub fn is_safe_va_ident(ident: &str) -> bool {
    let mut chars = ident.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Strip `//` line comments and `/* ... */` block comments from Verilog-A source
/// while preserving string literals (`"..."`).
pub fn strip_veriloga_comments(source: &str) -> Result<String, SimError> {
    if source.len() > MAX_VERILOGA_BYTES {
        return Err(SimError::LimitExceeded(
            "Verilog-A source exceeds MAX_VERILOGA_BYTES",
        ));
    }
    if source.contains('\0') {
        return Err(SimError::UnsafeDeck(
            "Verilog-A source contains NUL byte".to_owned(),
        ));
    }

    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;
    let mut in_string = false;

    while let Some(&b) = bytes.get(i) {
        if in_string {
            if b == b'\\'
                && let Some(&next) = bytes.get(i + 1)
            {
                out.push('\\');
                out.push(char::from(next));
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
            let ch = source
                .get(i..)
                .and_then(|s| s.chars().next())
                .unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }

        if b == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
            continue;
        }

        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while let Some(&c) = bytes.get(i) {
                if c == b'\n' {
                    out.push('\n');
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }

        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut closed = false;
            while i < bytes.len() {
                if bytes.get(i) == Some(&b'*') && bytes.get(i + 1) == Some(&b'/') {
                    i += 2;
                    closed = true;
                    break;
                }
                if bytes.get(i) == Some(&b'\n') {
                    out.push('\n');
                }
                i += 1;
            }
            if !closed {
                return Err(SimError::InvalidConfig(
                    "unterminated `/* ... */` block comment in Verilog-A source".to_owned(),
                ));
            }
            out.push(' ');
            continue;
        }

        let ch = source
            .get(i..)
            .and_then(|s| s.chars().next())
            .unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    Ok(out)
}

/// Parse the first `module ... endmodule` declaration in a Verilog-A source file,
/// extracting module name, ordered ports with directions/disciplines, and parameters.
pub fn parse_veriloga_module(source: &str) -> Result<VerilogAModule, SimError> {
    let cleaned = strip_veriloga_comments(source)?;
    let (module_idx, _) = find_keyword(&cleaned, "module").ok_or_else(|| {
        SimError::InvalidConfig("missing `module` declaration in Verilog-A".to_owned())
    })?;
    let tail = cleaned
        .get(module_idx + "module".len()..)
        .ok_or_else(|| SimError::InvalidConfig("truncated `module` declaration".to_owned()))?;

    let (end_idx, _) = find_keyword(tail, "endmodule").ok_or_else(|| {
        SimError::InvalidConfig("missing `endmodule` keyword in Verilog-A".to_owned())
    })?;
    let module_slice = tail.get(..end_idx).unwrap_or(tail);

    let after_name = module_slice.trim_start();
    let name_len = after_name
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    let name = after_name.get(..name_len).unwrap_or("").trim();
    if !is_safe_va_ident(name) {
        return Err(SimError::InvalidConfig(format!(
            "invalid Verilog-A module identifier `{name}`"
        )));
    }

    let mut rest = after_name.get(name_len..).unwrap_or("").trim_start();
    // Skip optional ANSI `#(parameter ...)` header block before port list if present.
    let mut ansi_params = Vec::new();
    if let Some(after_hash) = rest.strip_prefix("#(") {
        let close = find_matching_paren(after_hash).ok_or_else(|| {
            SimError::InvalidConfig("unclosed `#(...)` module parameter list".to_owned())
        })?;
        let hash_inner = after_hash.get(..close).unwrap_or("");
        collect_param_decls(hash_inner, &mut ansi_params)?;
        rest = after_hash.get(close + 1..).unwrap_or("").trim_start();
    }

    let mut port_order: Vec<String> = Vec::new();
    let mut dir_map: BTreeMap<String, VerilogAPortDir> = BTreeMap::new();
    let mut disc_map: BTreeMap<String, String> = BTreeMap::new();

    if let Some(after_open) = rest.strip_prefix('(') {
        let close = find_matching_paren(after_open).ok_or_else(|| {
            SimError::InvalidConfig("unclosed `(...)` module port list".to_owned())
        })?;
        let header_ports = after_open.get(..close).unwrap_or("");
        parse_header_port_list(header_ports, &mut port_order, &mut dir_map, &mut disc_map)?;
        rest = after_open.get(close + 1..).unwrap_or("");
    }

    let semi_idx = rest.find(';').ok_or_else(|| {
        SimError::InvalidConfig("missing `;` after Verilog-A module header".to_owned())
    })?;
    let body = rest.get(semi_idx + 1..).unwrap_or("");
    let body_before_analog = find_keyword(body, "analog")
        .and_then(|(idx, _)| body.get(..idx))
        .unwrap_or(body);

    let mut body_params = Vec::new();
    for raw_stmt in split_statements_outside_quotes(body_before_analog) {
        let stmt = raw_stmt.trim();
        if stmt.is_empty() {
            continue;
        }
        parse_body_declaration(
            stmt,
            &mut port_order,
            &mut dir_map,
            &mut disc_map,
            &mut body_params,
        )?;
    }

    let mut params = ansi_params;
    for p in body_params {
        if !params.iter().any(|existing| existing.name == p.name) {
            if params.len() >= MAX_VERILOGA_PARAMS {
                return Err(SimError::LimitExceeded(
                    "Verilog-A module exceeds MAX_VERILOGA_PARAMS",
                ));
            }
            params.push(p);
        }
    }

    if port_order.is_empty() {
        return Err(SimError::InvalidConfig(format!(
            "Verilog-A module `{name}` declares no ports"
        )));
    }
    if port_order.len() > MAX_VERILOGA_PORTS {
        return Err(SimError::LimitExceeded(
            "Verilog-A module exceeds MAX_VERILOGA_PORTS",
        ));
    }

    let ports = port_order
        .into_iter()
        .map(|pname| {
            let dir = dir_map
                .get(&pname)
                .copied()
                .unwrap_or(VerilogAPortDir::InOut);
            let discipline = disc_map
                .get(&pname)
                .cloned()
                .unwrap_or_else(|| "electrical".to_owned());
            VerilogAPort {
                name: pname,
                dir,
                discipline,
            }
        })
        .collect();

    Ok(VerilogAModule {
        name: name.to_owned(),
        ports,
        params,
    })
}

fn find_matching_paren(s: &str) -> Option<usize> {
    let mut depth = 1usize;
    let mut in_string = false;
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while let Some(&b) = bytes.get(i) {
        if in_string {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn find_keyword(haystack: &str, keyword: &str) -> Option<(usize, usize)> {
    let mut pos = 0usize;
    while pos < haystack.len() {
        let slice = haystack.get(pos..)?;
        let rel = slice.find(keyword)?;
        let start = pos + rel;
        let end = start + keyword.len();
        let before_ok = start == 0
            || haystack
                .get(..start)
                .and_then(|s| s.chars().next_back())
                .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
        let after_ok = haystack
            .get(end..)
            .and_then(|s| s.chars().next())
            .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
        if before_ok && after_ok {
            return Some((start, end));
        }
        pos = start + 1;
    }
    None
}

fn split_statements_outside_quotes(input: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut in_string = false;
    let mut paren_depth = 0usize;
    let bytes = input.as_bytes();
    let mut i = 0usize;

    while let Some(&b) = bytes.get(i) {
        if in_string {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b';' if paren_depth == 0 => {
                if let Some(chunk) = input.get(start..i) {
                    out.push(chunk);
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(tail) = input.get(start..)
        && !tail.trim().is_empty()
    {
        out.push(tail);
    }
    out
}

fn parse_header_port_list(
    header: &str,
    port_order: &mut Vec<String>,
    dir_map: &mut BTreeMap<String, VerilogAPortDir>,
    disc_map: &mut BTreeMap<String, String>,
) -> Result<(), SimError> {
    let mut active_dir: Option<VerilogAPortDir> = None;
    let mut active_disc: Option<String> = None;

    for raw_item in header.split(',') {
        let tokens: Vec<&str> = raw_item
            .split_ascii_whitespace()
            .filter(|t| !t.is_empty())
            .collect();
        if tokens.is_empty() {
            continue;
        }
        let Some((last, prefix)) = tokens.split_last() else {
            continue;
        };
        if !prefix.is_empty() {
            active_dir = None;
            active_disc = None;
            for tok in prefix {
                match *tok {
                    "input" => active_dir = Some(VerilogAPortDir::In),
                    "output" => active_dir = Some(VerilogAPortDir::Out),
                    "inout" => active_dir = Some(VerilogAPortDir::InOut),
                    "electrical" | "voltage" | "current" | "magnetic" | "thermal" => {
                        active_disc = Some((*tok).to_owned());
                    }
                    _ => {}
                }
            }
        }
        let pname = (*last).trim();
        if !is_safe_va_ident(pname) {
            return Err(SimError::InvalidConfig(format!(
                "invalid Verilog-A port identifier `{pname}`"
            )));
        }
        push_unique_port(port_order, pname)?;
        if let Some(d) = active_dir {
            dir_map.insert(pname.to_owned(), d);
        }
        if let Some(disc) = &active_disc {
            disc_map.insert(pname.to_owned(), disc.clone());
        }
    }
    Ok(())
}

fn parse_body_declaration(
    stmt: &str,
    port_order: &mut Vec<String>,
    dir_map: &mut BTreeMap<String, VerilogAPortDir>,
    disc_map: &mut BTreeMap<String, String>,
    params: &mut Vec<VerilogAParam>,
) -> Result<(), SimError> {
    let trimmed = stmt.trim();
    if let Some(first_word) = trimmed.split_ascii_whitespace().next() {
        match first_word {
            "parameter" => {
                collect_param_decls(trimmed, params)?;
                return Ok(());
            }
            "input" | "output" | "inout" => {
                let dir = match first_word {
                    "input" => VerilogAPortDir::In,
                    "output" => VerilogAPortDir::Out,
                    _ => VerilogAPortDir::InOut,
                };
                let rest = trimmed.get(first_word.len()..).unwrap_or("").trim_start();
                let (disc, names_part) = split_optional_discipline(rest);
                for raw_name in names_part.split(',') {
                    let pname = raw_name.trim();
                    if pname.is_empty() {
                        continue;
                    }
                    if !is_safe_va_ident(pname) {
                        return Err(SimError::InvalidConfig(format!(
                            "invalid Verilog-A port identifier `{pname}`"
                        )));
                    }
                    push_unique_port(port_order, pname)?;
                    dir_map.insert(pname.to_owned(), dir);
                    if let Some(d) = &disc {
                        disc_map.insert(pname.to_owned(), d.clone());
                    }
                }
                return Ok(());
            }
            "electrical" | "voltage" | "current" | "magnetic" | "thermal" => {
                let rest = trimmed.get(first_word.len()..).unwrap_or("");
                for raw_name in rest.split(',') {
                    let ident = raw_name.trim();
                    if is_safe_va_ident(ident) {
                        disc_map.insert(ident.to_owned(), first_word.to_owned());
                    }
                }
                return Ok(());
            }
            _ => {}
        }
    }
    Ok(())
}

fn split_optional_discipline(rest: &str) -> (Option<String>, &str) {
    if let Some(first) = rest.split_ascii_whitespace().next()
        && matches!(
            first,
            "electrical" | "voltage" | "current" | "magnetic" | "thermal"
        )
    {
        let tail = rest.get(first.len()..).unwrap_or("").trim_start();
        return (Some(first.to_owned()), tail);
    }
    (None, rest)
}

fn push_unique_port(port_order: &mut Vec<String>, name: &str) -> Result<(), SimError> {
    if !port_order.iter().any(|existing| existing == name) {
        if port_order.len() >= MAX_VERILOGA_PORTS {
            return Err(SimError::LimitExceeded(
                "Verilog-A module exceeds MAX_VERILOGA_PORTS",
            ));
        }
        port_order.push(name.to_owned());
    }
    Ok(())
}

fn collect_param_decls(input: &str, out: &mut Vec<VerilogAParam>) -> Result<(), SimError> {
    let mut rest = input.trim();
    if let Some(stripped) = rest.strip_prefix("parameter") {
        rest = stripped.trim_start();
    }
    let mut ty = "real".to_owned();
    if let Some(first) = rest.split_ascii_whitespace().next()
        && matches!(first, "real" | "integer" | "string")
    {
        ty = first.to_owned();
        rest = rest.get(first.len()..).unwrap_or("").trim_start();
    }

    for part in rest.split(',') {
        let piece = part.trim();
        if piece.is_empty() {
            continue;
        }
        let piece = piece
            .strip_prefix("parameter")
            .map(str::trim_start)
            .unwrap_or(piece);
        let piece = if let Some(first) = piece.split_ascii_whitespace().next()
            && matches!(first, "real" | "integer" | "string")
        {
            ty = first.to_owned();
            piece.get(first.len()..).unwrap_or("").trim_start()
        } else {
            piece
        };

        let Some((raw_lhs, raw_rhs)) = piece.split_once('=') else {
            continue;
        };
        let name = raw_lhs.trim();
        if !is_safe_va_ident(name) {
            return Err(SimError::InvalidConfig(format!(
                "invalid Verilog-A parameter identifier `{name}`"
            )));
        }
        let default = trim_param_range_clauses(raw_rhs).trim();
        if default.is_empty() || default.contains(['\n', '\r', '"', '`']) {
            return Err(SimError::InvalidConfig(format!(
                "invalid default value for Verilog-A parameter `{name}`"
            )));
        }
        if out.len() >= MAX_VERILOGA_PARAMS {
            return Err(SimError::LimitExceeded(
                "Verilog-A module exceeds MAX_VERILOGA_PARAMS",
            ));
        }
        out.push(VerilogAParam {
            name: name.to_owned(),
            ty: ty.clone(),
            default: default.to_owned(),
        });
    }
    Ok(())
}

fn trim_param_range_clauses(rhs: &str) -> &str {
    let mut end = rhs.len();
    for kw in ["from", "exclude"] {
        if let Some((idx, _)) = find_keyword(rhs, kw)
            && idx < end
        {
            end = idx;
        }
    }
    rhs.get(..end).unwrap_or(rhs)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_VA: &str = r#"
// Ideal Verilog-A resistor with optional temperature coefficient
`include "disciplines.vams"

module va_res(p, m);
  inout p, m;
  electrical p, m;
  /* multi-line
     comment */
  parameter real r = 1k from (0:inf);
  parameter real tc1 = 0.0;
  analog begin
    I(p, m) <+ V(p, m) / (r * (1.0 + tc1 * ($temperature - 300.15)));
  end
endmodule
"#;

    #[test]
    fn parses_non_ansi_and_ansi_veriloga_modules() -> Result<(), SimError> {
        let m1 = parse_veriloga_module(SAMPLE_VA)?;
        assert_eq!(m1.name, "va_res");
        assert_eq!(m1.ports.len(), 2);
        assert_eq!(m1.ports[0].name, "p");
        assert_eq!(m1.ports[0].dir, VerilogAPortDir::InOut);
        assert_eq!(m1.ports[0].discipline, "electrical");
        assert_eq!(m1.params.len(), 2);
        assert_eq!(m1.params[0].name, "r");
        assert_eq!(m1.params[0].default, "1k");
        assert_eq!(m1.params[1].name, "tc1");
        assert_eq!(m1.params[1].default, "0.0");

        let ansi_va = r#"
module va_amp #(parameter real gain = 25.0) (input electrical inp, inm, output electrical outp);
  analog V(outp) <+ gain * V(inp, inm);
endmodule
"#;
        let m2 = parse_veriloga_module(ansi_va)?;
        assert_eq!(m2.name, "va_amp");
        assert_eq!(m2.ports.len(), 3);
        assert_eq!(m2.ports[0].dir, VerilogAPortDir::In);
        assert_eq!(m2.ports[1].dir, VerilogAPortDir::In);
        assert_eq!(m2.ports[2].dir, VerilogAPortDir::Out);
        assert_eq!(m2.params.len(), 1);
        assert_eq!(m2.params[0].name, "gain");
        assert_eq!(m2.params[0].default, "25.0");
        Ok(())
    }

    #[test]
    fn rejects_hostile_veriloga_inputs() {
        assert!(matches!(
            parse_veriloga_module("module bad(p); inout p; \0 endmodule"),
            Err(SimError::UnsafeDeck(_))
        ));
        let huge = format!(
            "module big(p); inout p; // {}\nendmodule",
            "a".repeat(MAX_VERILOGA_BYTES)
        );
        assert!(matches!(
            parse_veriloga_module(&huge),
            Err(SimError::LimitExceeded(_))
        ));
        assert!(matches!(
            parse_veriloga_module("module missing_end(p); inout p;"),
            Err(SimError::InvalidConfig(_))
        ));
    }
}
