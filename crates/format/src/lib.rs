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

use lunarschem_core::{Document, Schematic, Symbol};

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

/// Auto-detect and parse schematic text (`.lsch` S-expression or xschem `.sch`)
/// into a canonical [`Schematic`].
pub fn parse_schematic(text: &str) -> Result<Schematic, FormatError> {
    if is_native_s_exp(text) {
        native::parse_schematic(text)
    } else {
        xschem::parse_schematic(text)
    }
}

/// Auto-detect and parse symbol text (`.lsym` S-expression or xschem `.sym`)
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
    if !lunarschem_core::is_sheet_ref(name) {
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
    symbol.pins = lunarschem_core::sheet_pins(&sheet);
    symbol
        .graphics
        .lines
        .extend(sheet.wires.iter().map(|wire| lunarschem_core::Line {
            layer: lunarschem_core::LayerRole::Wire,
            a: wire.a,
            b: wire.b,
            props: lunarschem_core::Properties::new(),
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

/// [`parse_document`] of the file `name`, which says whether an xschem file is a sheet or a symbol.
pub fn parse_document_file(name: &str, text: &str) -> Result<Document, FormatError> {
    if is_native_s_exp(text) {
        native::parse_document(text)
    } else {
        xschem::parse_document_file(name, text)
    }
}

/// What to write into the design file `name`: the text it has now when `new` describes the same design in
/// the same format. A script or a person may have put its lines into another order, and saving a design
/// that nobody changed must not show up in version control. Of any other file, `new` is written.
#[must_use]
pub fn text_to_write<'a>(name: &str, now: Option<&'a str>, new: &'a str) -> &'a str {
    let ending = name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let same_format = |now: &&str| is_native_s_exp(now) == is_native_s_exp(new);
    let Some(now) = now
        .filter(|_| ["lsch", "lsym", "sch", "sym"].contains(&ending.as_str()))
        .filter(same_format)
    else {
        return new;
    };
    match (
        parse_document_file(name, now),
        parse_document_file(name, new),
    ) {
        (Ok(a), Ok(b)) if a == b => now,
        _ => new,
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
