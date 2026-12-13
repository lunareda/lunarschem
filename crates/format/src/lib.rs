// SPDX-License-Identifier: GPL-3.0-or-later
//! Pluggable schematic and symbol format codecs (`L1 format`).
//!
//! Operates on `&str`, never the filesystem, so it compiles cleanly to
//! `wasm32-unknown-unknown`. Input is treated as hostile: every failure is a
//! typed [`FormatError`], never a panic.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod native;
pub mod xschem;

use ferroschem_core::{Document, Schematic, Symbol};

/// Safety limits for format parsers, configurable by user settings or `Session`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseLimits {
    /// Maximum size in bytes for a single string or property block (default: 16 MiB).
    pub max_string_bytes: usize,
    /// Maximum number of records allowed in a single document (default: 1,000,000).
    pub max_records: usize,
    /// Maximum number of vertices allowed in a single polygon (default: 65,536).
    pub max_polygon_points: usize,
    /// Maximum nesting depth for inline `[...]` embedded symbol blocks (default: 32).
    pub max_nesting_depth: usize,
}

impl ParseLimits {
    pub const DEFAULT: Self = Self {
        max_string_bytes: 16 * 1024 * 1024,
        max_records: 1_000_000,
        max_polygon_points: 65_536,
        max_nesting_depth: 32,
    };
}

impl Default for ParseLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Errors returned when parsing or serializing schematic/symbol formats.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    #[error("syntax error: {0}")]
    Syntax(String),
    #[error("input size ({size} bytes) exceeds maximum allowed ({max} bytes)")]
    InputTooLarge { size: usize, max: usize },
    #[error("not supported yet: {0}")]
    Unsupported(String),
}

fn is_native_s_exp(text: &str) -> bool {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(char::is_whitespace);
        if rest.starts_with(';') {
            if let Some(newline_pos) = rest.find('\n') {
                rest = &rest[newline_pos + 1..];
            } else {
                return false;
            }
        } else {
            return rest.starts_with('(');
        }
    }
}

/// Auto-detect and parse schematic text (`.fsch` S-expression or xschem `.sch`)
/// into a canonical [`Schematic`].
pub fn parse_schematic(text: &str) -> Result<Schematic, FormatError> {
    if is_native_s_exp(text) {
        native::parse_schematic(text)
    } else {
        xschem::parse_schematic(text)
    }
}

/// Auto-detect and parse symbol text (`.fsym` S-expression or xschem `.sym`)
/// into a canonical [`Symbol`].
pub fn parse_symbol(text: &str) -> Result<Symbol, FormatError> {
    if is_native_s_exp(text) {
        native::parse_symbol(text)
    } else {
        xschem::parse_symbol(text)
    }
}

/// Parse the file behind the symbol reference `name`. A sheet placed as a symbol gets its pins
/// from its ports and its wires as drawing.
pub fn parse_symbol_file(name: &str, text: &str) -> Result<Symbol, FormatError> {
    if !ferroschem_core::is_sheet_ref(name) {
        return parse_symbol(text);
    }
    let sheet = parse_schematic(text)?;
    let mut symbol = if is_native_s_exp(text) {
        Symbol::default()
    } else {
        parse_symbol(text)?
    };
    if symbol.props.get("type").is_none() {
        symbol.props.set("type", "subcircuit");
    }
    if symbol.props.get("format").is_none() {
        symbol.props.set("format", "@name @pinlist @symname");
    }
    symbol.pins = ferroschem_core::sheet_pins(&sheet);
    symbol
        .graphics
        .lines
        .extend(sheet.wires.iter().map(|wire| ferroschem_core::Line {
            layer: ferroschem_core::LayerRole::Wire,
            a: wire.a,
            b: wire.b,
            props: ferroschem_core::Properties::new(),
        }));
    Ok(symbol)
}

/// Auto-detect and parse a schematic or symbol document (native S-expression
/// or xschem ASCII) into a canonical [`Document`].
pub fn parse_document(text: &str) -> Result<Document, FormatError> {
    if is_native_s_exp(text) {
        native::parse_document(text)
    } else {
        xschem::parse_document(text)
    }
}

/// Serialize a [`Schematic`] into xschem `.sch` text.
#[must_use]
pub fn write_schematic(sch: &Schematic) -> String {
    xschem::write_schematic(sch)
}

/// Serialize a [`Symbol`] into xschem `.sym` text.
#[must_use]
pub fn write_symbol(sym: &Symbol) -> String {
    xschem::write_symbol(sym)
}

/// Serialize a [`Document`] into xschem `.sch` or `.sym` text.
#[must_use]
pub fn write_document(doc: &Document) -> String {
    xschem::write_document(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_schematic_and_symbol_headers() -> Result<(), FormatError> {
        let sch = parse_schematic("v {xschem version=3.4.0}\nN 0 0 100 0 {lab=GND}\n")?;
        assert_eq!(sch.wires.len(), 1);

        let sym = parse_symbol(
            "v {xschem version=3.4.0}\nK {type=resistor}\nB 5 -2.5 -2.5 2.5 2.5 {name=P dir=inout}\n",
        )?;
        assert_eq!(sym.pins.len(), 1);
        Ok(())
    }

    #[test]
    fn auto_detects_xschem_and_native_formats() -> Result<(), FormatError> {
        let native_sch = "; leading comment\n(ferroschem_sch (version 1) (wire (from 0 0) (to 50 0) (prop \"lab\" \"IN\")))\n";
        let doc_native = parse_document(native_sch)?;
        assert_eq!(doc_native.as_schematic().map(|s| s.wires.len()), Some(1));

        let xschem_sym = "v {xschem version=3.4.0}\nK {type=resistor}\nB 5 -2.5 -2.5 2.5 2.5 {name=P dir=inout}\n";
        let doc_xschem = parse_document(xschem_sym)?;
        assert_eq!(doc_xschem.as_symbol().map(|s| s.pins.len()), Some(1));
        Ok(())
    }
}
