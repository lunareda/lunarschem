// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust theme-aware syntax highlighting and line-number helpers for the
//! floating Script Console (`Lua` and `Tcl`).

use egui::text::LayoutJob;
use egui::{Color32, FontId, TextFormat};

use crate::script::console::ScriptLang;
use crate::style::theme::UiTheme;

#[derive(Debug, Clone, Copy)]
struct HighlightPalette {
    plain: Color32,
    keyword: Color32,
    builtin: Color32,
    string: Color32,
    comment: Color32,
    number: Color32,
    variable: Color32,
}

impl HighlightPalette {
    fn from_theme(theme: &UiTheme) -> Self {
        let is_dark = theme.surface_base.r() < 128;
        if is_dark {
            Self {
                plain: theme.text_primary,
                keyword: Color32::from_rgb(0x93, 0xc5, 0xfd),
                builtin: theme.accent,
                string: Color32::from_rgb(0x86, 0xef, 0xac),
                comment: theme.text_muted,
                number: Color32::from_rgb(0xfd, 0xba, 0x74),
                variable: Color32::from_rgb(0x67, 0xe8, 0xf9),
            }
        } else {
            Self {
                plain: theme.text_primary,
                keyword: Color32::from_rgb(0x1d, 0x4e, 0xd8),
                builtin: theme.accent,
                string: Color32::from_rgb(0x15, 0x80, 0x3d),
                comment: theme.text_muted,
                number: Color32::from_rgb(0xc2, 0x41, 0x0c),
                variable: Color32::from_rgb(0x0f, 0x76, 0x6e),
            }
        }
    }
}

fn is_lua_keyword(word: &str) -> bool {
    matches!(
        word,
        "and"
            | "break"
            | "do"
            | "else"
            | "elseif"
            | "end"
            | "false"
            | "for"
            | "function"
            | "goto"
            | "if"
            | "in"
            | "local"
            | "nil"
            | "not"
            | "or"
            | "repeat"
            | "return"
            | "then"
            | "true"
            | "until"
            | "while"
    )
}

fn is_lua_builtin(word: &str) -> bool {
    matches!(
        word,
        "ferroschem"
            | "print"
            | "pcall"
            | "xpcall"
            | "error"
            | "ipairs"
            | "pairs"
            | "tonumber"
            | "tostring"
            | "type"
            | "to_eng"
            | "from_eng"
            | "math"
            | "string"
            | "table"
    )
}

fn is_tcl_keyword(word: &str) -> bool {
    matches!(
        word,
        "proc"
            | "set"
            | "unset"
            | "if"
            | "elseif"
            | "else"
            | "foreach"
            | "for"
            | "while"
            | "switch"
            | "return"
            | "break"
            | "continue"
            | "catch"
            | "expr"
            | "global"
            | "upvar"
            | "uplevel"
            | "source"
            | "puts"
            | "info"
            | "list"
            | "lindex"
            | "llength"
            | "lappend"
            | "lsearch"
            | "split"
            | "join"
            | "string"
            | "format"
            | "regexp"
            | "regsub"
            | "subst"
            | "append"
            | "incr"
    )
}

fn is_tcl_builtin(word: &str) -> bool {
    matches!(
        word,
        "xschem" | "ev" | "ev7" | "ev0" | "to_eng" | "from_eng"
    )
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

/// Maximum script buffer size syntax-highlighted per frame (256 KiB).
pub const MAX_HIGHLIGHT_BYTES: usize = 256 * 1024;

fn scan_quoted(text: &str, start: usize, quote: u8) -> usize {
    let bytes = text.as_bytes();
    let mut i = start + 1;
    while let Some(&b) = bytes.get(i) {
        if b == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if b == quote {
            return i + 1;
        }
        if b == b'\n' {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

fn scan_ident(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start;
    while bytes
        .get(i)
        .is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'_')
    {
        i += 1;
    }
    i
}

fn scan_tcl_var(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start + 1;
    if bytes.get(i) == Some(&b'{') {
        i += 1;
        while bytes.get(i).is_some_and(|&b| b != b'}' && b != b'\n') {
            i += 1;
        }
        if bytes.get(i) == Some(&b'}') {
            i += 1;
        }
        return i;
    }
    while bytes
        .get(i)
        .is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
    {
        i += 1;
    }
    i
}

fn scan_number(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start;
    while bytes
        .get(i)
        .is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'.')
    {
        i += 1;
    }
    i
}

/// Build an `egui::text::LayoutJob` with syntax colors for `Lua` or `Tcl` code.
///
/// Guarantees `job.text == text` so `egui::TextEdit` cursor and selection indices
/// remain exact across arbitrary ASCII and UTF-8 text.
#[must_use]
pub fn highlight_script_layout_job(
    lang: ScriptLang,
    text: &str,
    wrap_width: f32,
    font_id: FontId,
    theme: &UiTheme,
) -> LayoutJob {
    let pal = HighlightPalette::from_theme(theme);
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;

    if text.len() > MAX_HIGHLIGHT_BYTES {
        append_span(&mut job, text, &font_id, pal.plain, false);
        return job;
    }

    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut plain_start = 0usize;
    let mut at_tcl_line_start = true;

    while let Some(&b) = bytes.get(i) {
        let is_lua_comment =
            lang == ScriptLang::Lua && b == b'-' && bytes.get(i + 1) == Some(&b'-');
        let is_tcl_comment = lang == ScriptLang::Tcl && b == b'#' && at_tcl_line_start;

        if is_lua_comment || is_tcl_comment {
            append_span(
                &mut job,
                text.get(plain_start..i).unwrap_or(""),
                &font_id,
                pal.plain,
                false,
            );
            let end = bytes
                .get(i..)
                .and_then(|s| s.iter().position(|&c| c == b'\n'))
                .map_or(bytes.len(), |rel| i + rel);
            append_span(
                &mut job,
                text.get(i..end).unwrap_or(""),
                &font_id,
                pal.comment,
                true,
            );
            i = end;
            plain_start = i;
            continue;
        }

        if b == b'"' || (lang == ScriptLang::Lua && b == b'\'') {
            append_span(
                &mut job,
                text.get(plain_start..i).unwrap_or(""),
                &font_id,
                pal.plain,
                false,
            );
            let end = scan_quoted(text, i, b);
            append_span(
                &mut job,
                text.get(i..end).unwrap_or(""),
                &font_id,
                pal.string,
                false,
            );
            i = end;
            plain_start = i;
            at_tcl_line_start = false;
            continue;
        }

        if lang == ScriptLang::Tcl && b == b'$' {
            append_span(
                &mut job,
                text.get(plain_start..i).unwrap_or(""),
                &font_id,
                pal.plain,
                false,
            );
            let end = scan_tcl_var(text, i);
            append_span(
                &mut job,
                text.get(i..end).unwrap_or(""),
                &font_id,
                pal.variable,
                false,
            );
            i = end;
            plain_start = i;
            at_tcl_line_start = false;
            continue;
        }

        if b.is_ascii_digit() {
            let prev_is_ident = i > 0
                && bytes
                    .get(i - 1)
                    .is_some_and(|&prev| prev.is_ascii_alphanumeric() || prev == b'_');
            if !prev_is_ident {
                append_span(
                    &mut job,
                    text.get(plain_start..i).unwrap_or(""),
                    &font_id,
                    pal.plain,
                    false,
                );
                let end = scan_number(text, i);
                append_span(
                    &mut job,
                    text.get(i..end).unwrap_or(""),
                    &font_id,
                    pal.number,
                    false,
                );
                i = end;
                plain_start = i;
                at_tcl_line_start = false;
                continue;
            }
        }

        if b.is_ascii_alphabetic() || b == b'_' {
            append_span(
                &mut job,
                text.get(plain_start..i).unwrap_or(""),
                &font_id,
                pal.plain,
                false,
            );
            let end = scan_ident(text, i);
            let word = text.get(i..end).unwrap_or("");
            let color = match lang {
                ScriptLang::Lua => {
                    if is_lua_keyword(word) {
                        pal.keyword
                    } else if is_lua_builtin(word) {
                        pal.builtin
                    } else {
                        pal.plain
                    }
                }
                ScriptLang::Tcl => {
                    if is_tcl_keyword(word) {
                        pal.keyword
                    } else if is_tcl_builtin(word) {
                        pal.builtin
                    } else {
                        pal.plain
                    }
                }
            };
            append_span(&mut job, word, &font_id, color, false);
            i = end;
            plain_start = i;
            at_tcl_line_start = false;
            continue;
        }

        if b == b'\n' || b == b';' {
            at_tcl_line_start = true;
        } else if !b.is_ascii_whitespace() {
            at_tcl_line_start = false;
        }

        // Advance by one valid UTF-8 codepoint so multi-byte characters never split mid-char.
        let ch_len = text
            .get(i..)
            .and_then(|s| s.chars().next())
            .map_or(1, char::len_utf8);
        i += ch_len;
    }

    append_span(
        &mut job,
        text.get(plain_start..).unwrap_or(""),
        &font_id,
        pal.plain,
        false,
    );
    job
}

/// Compute `(1-based logical line number, local galley Y offset)` pairs for every
/// logical line start in `galley`, skipping soft-wrapped continuation rows.
#[must_use]
pub fn wrapped_line_number_offsets(galley: &egui::Galley) -> Vec<(usize, f32)> {
    let mut out = Vec::new();
    let mut line_no = 1usize;
    for (idx, row) in galley.rows.iter().enumerate() {
        let is_new_logical_line = idx == 0
            || galley
                .rows
                .get(idx - 1)
                .is_some_and(|prev| prev.ends_with_newline);
        if is_new_logical_line {
            out.push((line_no, row.rect.min.y));
            line_no += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::theme::UiThemeId;

    #[test]
    fn highlighter_preserves_exact_source_text_and_wrapped_line_numbers() {
        let theme = UiTheme::from_id(UiThemeId::FerroDark);
        let font = FontId::monospace(13.0);

        let lua_src = "-- comment\nlocal r = 10\nferroschem.place(\"devices/res.sym\", {0, 0}) -- μΩ\nreturn r";
        let lua_job =
            highlight_script_layout_job(ScriptLang::Lua, lua_src, 500.0, font.clone(), &theme);
        assert_eq!(lua_job.text, lua_src);
        assert!(lua_job.sections.len() >= 6);

        let tcl_src = "# tcl comment\nset r [expr {[from_eng 10k] * 2}]\nputs \"r = $::r\"\n";
        let tcl_job =
            highlight_script_layout_job(ScriptLang::Tcl, tcl_src, 500.0, font.clone(), &theme);
        assert_eq!(tcl_job.text, tcl_src);
        assert!(tcl_job.sections.len() >= 6);

        let ctx = egui::Context::default();
        let wrapped_src =
            "line1_short\nline2_very_long_line_that_must_soft_wrap_across_multiple_rows\nline3_end";
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let job = highlight_script_layout_job(
                ScriptLang::Lua,
                wrapped_src,
                140.0,
                font.clone(),
                &theme,
            );
            let galley = ctx.fonts(|f| f.layout_job(job));
            assert!(
                galley.rows.len() > 3,
                "expected soft wrap, got {} rows",
                galley.rows.len()
            );
            let offsets = wrapped_line_number_offsets(&galley);
            let nums: Vec<usize> = offsets.iter().map(|(n, _)| *n).collect();
            assert_eq!(nums, vec![1, 2, 3]);
            assert!(offsets[2].1 > offsets[1].1);
        });

        let huge = "x".repeat(MAX_HIGHLIGHT_BYTES + 32);
        let huge_job = highlight_script_layout_job(ScriptLang::Lua, &huge, 500.0, font, &theme);
        assert_eq!(huge_job.text.len(), huge.len());
        assert_eq!(huge_job.sections.len(), 1);
    }
}
