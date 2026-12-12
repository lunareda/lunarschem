// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust theme-aware syntax highlighting and line-number formatting for the
//! floating Netlist Preview (`SPICE`, `Verilog`, and `VHDL`).

use std::fmt::Write as _;

use egui::text::LayoutJob;
use egui::{Color32, FontId, TextFormat};

use crate::app::types::NetlistExportFormat;
use crate::style::theme::UiTheme;

/// Maximum netlist buffer size syntax-highlighted per frame (512 KiB).
pub const MAX_NETLIST_HIGHLIGHT_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Copy)]
struct HighlightPalette {
    plain: Color32,
    keyword: Color32,
    directive: Color32,
    type_name: Color32,
    string: Color32,
    comment: Color32,
    number: Color32,
    is_dark: bool,
}

impl HighlightPalette {
    fn from_theme(theme: &UiTheme) -> Self {
        let is_dark = theme.is_dark;
        if is_dark {
            Self {
                plain: theme.text_primary,
                keyword: Color32::from_rgb(0x93, 0xc5, 0xfd),
                directive: theme.accent,
                type_name: Color32::from_rgb(0x67, 0xe8, 0xf9),
                string: Color32::from_rgb(0x86, 0xef, 0xac),
                comment: theme.text_muted,
                number: Color32::from_rgb(0xfd, 0xba, 0x74),
                is_dark,
            }
        } else {
            Self {
                plain: theme.text_primary,
                keyword: Color32::from_rgb(0x1d, 0x4e, 0xd8),
                directive: theme.accent,
                type_name: Color32::from_rgb(0x0f, 0x76, 0x6e),
                string: Color32::from_rgb(0x15, 0x80, 0x3d),
                comment: theme.text_muted,
                number: Color32::from_rgb(0xc2, 0x41, 0x0c),
                is_dark,
            }
        }
    }
}

/// Build right-aligned monospace line numbers (`1..=line_count`) for the netlist gutter.
#[must_use]
pub fn format_line_numbers(line_count: usize) -> String {
    let total = line_count.max(1);
    let width = total.to_string().len();
    let mut out = String::with_capacity(total.saturating_mul(width + 1));
    for idx in 1..=total {
        if idx > 1 {
            out.push('\n');
        }
        let _ = write!(out, "{idx:>width$}");
    }
    out
}

/// Build a syntax-highlighted [`LayoutJob`] for `text` using the active [`UiTheme`].
///
/// Exact text identity (`job.text == text`) is always preserved. Files larger than
/// [`MAX_NETLIST_HIGHLIGHT_BYTES`] fall back cleanly to a single plain span so
/// large netlists stay responsive.
#[must_use]
pub fn highlight_netlist_layout_job(
    text: &str,
    format: NetlistExportFormat,
    theme: &UiTheme,
    font_size: f32,
) -> LayoutJob {
    let palette = HighlightPalette::from_theme(theme);
    let font_id = FontId::monospace(font_size);
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;

    if text.len() > MAX_NETLIST_HIGHLIGHT_BYTES {
        append_span(&mut job, text, &font_id, palette.plain, false);
        return job;
    }

    match format {
        NetlistExportFormat::Spice => highlight_spice(&mut job, text, &font_id, palette),
        NetlistExportFormat::Verilog => highlight_verilog(&mut job, text, &font_id, palette),
        NetlistExportFormat::Vhdl => highlight_vhdl(&mut job, text, &font_id, palette),
    }
    let _ = palette.is_dark;
    job
}

fn append_span(job: &mut LayoutJob, slice: &str, font_id: &FontId, color: Color32, italics: bool) {
    if slice.is_empty() {
        return;
    }
    job.append(
        slice,
        0.0,
        TextFormat {
            font_id: font_id.clone(),
            color,
            italics,
            ..Default::default()
        },
    );
}

fn scan_quoted(text: &str, start: usize, quote: u8) -> usize {
    let bytes = text.as_bytes();
    let mut i = start.saturating_add(1);
    while i < bytes.len() {
        let ch = bytes.get(i).copied().unwrap_or(0);
        if ch == b'\\' {
            i = i.saturating_add(2);
            continue;
        }
        if ch == quote {
            return i.saturating_add(1);
        }
        if ch == b'\n' {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

fn scan_ident(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start;
    while let Some(&b) = bytes.get(i) {
        if b.is_ascii_alphanumeric() || b == b'_' {
            i += 1;
        } else {
            break;
        }
    }
    i
}

fn scan_line_end(text: &str, start: usize) -> usize {
    text[start..]
        .find('\n')
        .map_or(text.len(), |rel| start + rel)
}

fn highlight_spice(job: &mut LayoutJob, text: &str, font_id: &FontId, pal: HighlightPalette) {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut line_start = true;
    let mut expecting_first_token = true;

    while i < bytes.len() {
        let b = bytes.get(i).copied().unwrap_or(0);
        if b == b'\n' {
            append_span(job, "\n", font_id, pal.plain, false);
            i += 1;
            line_start = true;
            expecting_first_token = true;
            continue;
        }
        if b.is_ascii_whitespace() {
            let start = i;
            while matches!(bytes.get(i), Some(c) if *c != b'\n' && c.is_ascii_whitespace()) {
                i += 1;
            }
            if let Some(ws) = text.get(start..i) {
                append_span(job, ws, font_id, pal.plain, false);
            }
            continue;
        }

        if (line_start && b == b'*') || b == b';' {
            let end = scan_line_end(text, i);
            if let Some(comment) = text.get(i..end) {
                append_span(job, comment, font_id, pal.comment, true);
            }
            i = end;
            line_start = false;
            expecting_first_token = false;
            continue;
        }

        if line_start && b == b'.' {
            let mut end = i + 1;
            while matches!(bytes.get(end), Some(c) if c.is_ascii_alphanumeric() || *c == b'_') {
                end += 1;
            }
            if let Some(dir) = text.get(i..end) {
                append_span(job, dir, font_id, pal.keyword, false);
            }
            i = end;
            line_start = false;
            expecting_first_token = false;
            continue;
        }

        line_start = false;

        if b == b'"' || b == b'\'' {
            let end = scan_quoted(text, i, b);
            if let Some(s) = text.get(i..end) {
                append_span(job, s, font_id, pal.string, false);
            }
            i = end;
            expecting_first_token = false;
            continue;
        }

        if expecting_first_token && b.is_ascii_alphabetic() {
            let mut end = i + 1;
            while matches!(bytes.get(end), Some(c) if c.is_ascii_alphanumeric() || *c == b'_' || *c == b'.')
            {
                end += 1;
            }
            let color = if is_spice_device_prefix(b) {
                pal.type_name
            } else {
                pal.plain
            };
            if let Some(tok) = text.get(i..end) {
                append_span(job, tok, font_id, color, false);
            }
            i = end;
            expecting_first_token = false;
            continue;
        }
        expecting_first_token = false;

        if b.is_ascii_digit() {
            let start = i;
            while matches!(
                bytes.get(i),
                Some(c) if c.is_ascii_alphanumeric() || matches!(*c, b'.' | b'+' | b'-')
            ) {
                i += 1;
            }
            if let Some(num) = text.get(start..i) {
                append_span(job, num, font_id, pal.number, false);
            }
            continue;
        }

        if b.is_ascii_alphabetic() || b == b'_' {
            let end = scan_ident(text, i);
            if let Some(ident) = text.get(i..end) {
                let color = if ident.eq_ignore_ascii_case("v") || ident.eq_ignore_ascii_case("i") {
                    pal.directive
                } else {
                    pal.plain
                };
                append_span(job, ident, font_id, color, false);
            }
            i = end;
            continue;
        }

        let next = next_char_boundary(text, i);
        if let Some(ch) = text.get(i..next) {
            append_span(job, ch, font_id, pal.plain, false);
        }
        i = next;
    }
}

fn is_spice_device_prefix(b: u8) -> bool {
    matches!(
        b.to_ascii_uppercase(),
        b'R' | b'C'
            | b'L'
            | b'M'
            | b'Q'
            | b'D'
            | b'V'
            | b'I'
            | b'X'
            | b'B'
            | b'E'
            | b'G'
            | b'F'
            | b'H'
            | b'K'
            | b'J'
            | b'S'
            | b'W'
            | b'T'
            | b'N'
    )
}

fn highlight_verilog(job: &mut LayoutJob, text: &str, font_id: &FontId, pal: HighlightPalette) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes.get(i).copied().unwrap_or(0);
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let end = scan_line_end(text, i);
            if let Some(c) = text.get(i..end) {
                append_span(job, c, font_id, pal.comment, true);
            }
            i = end;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = text[i + 2..]
                .find("*/")
                .map_or(text.len(), |rel| i + 2 + rel + 2);
            if let Some(c) = text.get(i..end) {
                append_span(job, c, font_id, pal.comment, true);
            }
            i = end;
            continue;
        }
        if b == b'`' {
            let mut end = i + 1;
            while matches!(bytes.get(end), Some(c) if c.is_ascii_alphanumeric() || *c == b'_') {
                end += 1;
            }
            if let Some(dir) = text.get(i..end) {
                append_span(job, dir, font_id, pal.directive, false);
            }
            i = end;
            continue;
        }
        if b == b'"' {
            let end = scan_quoted(text, i, b'"');
            if let Some(s) = text.get(i..end) {
                append_span(job, s, font_id, pal.string, false);
            }
            i = end;
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            while matches!(
                bytes.get(i),
                Some(c) if c.is_ascii_alphanumeric() || matches!(*c, b'_' | b'\'' | b'.')
            ) {
                i += 1;
            }
            if let Some(num) = text.get(start..i) {
                append_span(job, num, font_id, pal.number, false);
            }
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let end = scan_ident(text, i);
            if let Some(word) = text.get(i..end) {
                let color = if is_verilog_keyword(word) {
                    pal.keyword
                } else if is_verilog_type(word) {
                    pal.type_name
                } else {
                    pal.plain
                };
                append_span(job, word, font_id, color, false);
            }
            i = end;
            continue;
        }
        let next = next_char_boundary(text, i);
        if let Some(ch) = text.get(i..next) {
            append_span(job, ch, font_id, pal.plain, false);
        }
        i = next;
    }
}

fn highlight_vhdl(job: &mut LayoutJob, text: &str, font_id: &FontId, pal: HighlightPalette) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes.get(i).copied().unwrap_or(0);
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            let end = scan_line_end(text, i);
            if let Some(c) = text.get(i..end) {
                append_span(job, c, font_id, pal.comment, true);
            }
            i = end;
            continue;
        }
        if b == b'"' {
            let end = scan_quoted(text, i, b'"');
            if let Some(s) = text.get(i..end) {
                append_span(job, s, font_id, pal.string, false);
            }
            i = end;
            continue;
        }
        if b == b'\'' {
            // VHDL single-character literal ('0', '1', 'Z') vs attribute tick ('event)
            if bytes.get(i + 2) == Some(&b'\'') {
                if let Some(lit) = text.get(i..i + 3) {
                    append_span(job, lit, font_id, pal.string, false);
                }
                i += 3;
                continue;
            }
        }
        if b.is_ascii_digit() {
            let start = i;
            while matches!(bytes.get(i), Some(c) if c.is_ascii_alphanumeric() || matches!(*c, b'_' | b'.'))
            {
                i += 1;
            }
            if let Some(num) = text.get(start..i) {
                append_span(job, num, font_id, pal.number, false);
            }
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let end = scan_ident(text, i);
            if let Some(word) = text.get(i..end) {
                let lower = word.to_ascii_lowercase();
                let color = if is_vhdl_keyword(&lower) {
                    pal.keyword
                } else if is_vhdl_type(&lower) {
                    pal.type_name
                } else {
                    pal.plain
                };
                append_span(job, word, font_id, color, false);
            }
            i = end;
            continue;
        }
        let next = next_char_boundary(text, i);
        if let Some(ch) = text.get(i..next) {
            append_span(job, ch, font_id, pal.plain, false);
        }
        i = next;
    }
}

fn next_char_boundary(text: &str, byte_idx: usize) -> usize {
    text.get(byte_idx..)
        .and_then(|s| s.chars().next())
        .map_or(text.len(), |c| byte_idx + c.len_utf8())
}

fn is_verilog_keyword(word: &str) -> bool {
    matches!(
        word,
        "module"
            | "endmodule"
            | "parameter"
            | "localparam"
            | "assign"
            | "begin"
            | "end"
            | "always"
            | "initial"
            | "if"
            | "else"
            | "for"
            | "case"
            | "endcase"
            | "generate"
            | "endgenerate"
            | "defparam"
    )
}

fn is_verilog_type(word: &str) -> bool {
    matches!(
        word,
        "input" | "output" | "inout" | "wire" | "reg" | "logic" | "integer" | "real" | "genvar"
    )
}

fn is_vhdl_keyword(word: &str) -> bool {
    matches!(
        word,
        "library"
            | "use"
            | "entity"
            | "is"
            | "generic"
            | "port"
            | "map"
            | "end"
            | "architecture"
            | "of"
            | "component"
            | "signal"
            | "constant"
            | "type"
            | "array"
            | "range"
            | "begin"
            | "process"
            | "if"
            | "then"
            | "elsif"
            | "else"
            | "wait"
            | "for"
            | "after"
            | "downto"
            | "to"
            | "and"
            | "or"
            | "nand"
            | "nor"
            | "xor"
            | "not"
            | "all"
            | "in"
            | "out"
            | "inout"
            | "buffer"
    )
}

fn is_vhdl_type(word: &str) -> bool {
    matches!(
        word,
        "std_logic"
            | "std_logic_vector"
            | "unsigned"
            | "signed"
            | "integer"
            | "natural"
            | "positive"
            | "string"
            | "time"
            | "boolean"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::theme::UiThemeId;

    #[test]
    fn highlight_preserves_exact_text_across_formats_and_themes() {
        let spice = "* rc filter\nR1 in out 1k m=1\n.subckt inv A Y\n.ends\n";
        let verilog = "`timescale 1ns / 1ps\nmodule top(\n  input wire A,\n  output wire Y\n);\n  assign Y = A;\nendmodule\n";
        let vhdl = "library ieee;\nuse ieee.std_logic_1164.all;\nentity top is\nport ( A : in std_logic );\nend top ;\n";

        for theme_id in [UiThemeId::FerroDark, UiThemeId::FerroLight] {
            let theme = UiTheme::from_id(theme_id);
            for (fmt, text) in [
                (NetlistExportFormat::Spice, spice),
                (NetlistExportFormat::Verilog, verilog),
                (NetlistExportFormat::Vhdl, vhdl),
            ] {
                let job = highlight_netlist_layout_job(text, fmt, &theme, 12.5);
                assert_eq!(job.text, text);
                assert!(
                    job.sections.len() > 3,
                    "expected multiple highlight spans for {fmt:?}"
                );
            }
        }
    }

    #[test]
    fn dark_and_light_palettes_pick_distinct_keyword_colors() {
        let dark = HighlightPalette::from_theme(&UiTheme::from_id(UiThemeId::FerroDark));
        let light = HighlightPalette::from_theme(&UiTheme::from_id(UiThemeId::FerroLight));
        assert_ne!(dark.keyword, light.keyword);
        assert_ne!(dark.number, light.number);
    }

    #[test]
    fn formats_right_aligned_line_numbers() {
        assert_eq!(format_line_numbers(0), "1");
        assert_eq!(format_line_numbers(3), "1\n2\n3");
        assert_eq!(format_line_numbers(10).lines().next(), Some(" 1"));
    }
}
