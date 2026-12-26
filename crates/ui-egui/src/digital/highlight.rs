// SPDX-License-Identifier: GPL-3.0-or-later
//! Colouring of Verilog, SystemVerilog and VHDL in source tabs, from the stretches that
//! `lunarschem-hdl` finds. Text past a size limit is shown plain.

use egui::text::LayoutJob;
use egui::{Color32, FontId, Stroke, TextFormat};
use lunarschem_hdl::Severity;
pub use lunarschem_hdl::{HdlSyntax, Token, tokens};

use crate::style::theme::UiTheme;

/// Largest source coloured per frame; longer text is drawn plain.
pub const MAX_HDL_HIGHLIGHT_BYTES: usize = 512 * 1024;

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
