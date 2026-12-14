// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for the Verilog and VHDL colouring.

use super::*;

fn kinds(syntax: HdlSyntax, text: &str) -> Vec<(Token, &str)> {
    tokens(syntax, text)
        .into_iter()
        .filter(|(t, _, _)| *t != Token::Plain)
        .map(|(t, s, e)| (t, text.get(s..e).unwrap_or("?")))
        .collect()
}

#[test]
fn verilog_parts_get_their_colours() {
    let text = "`timescale 1ns/1ps\nmodule tb; // test\n  initial $display(\"hi\", 8'hFF); /* done */\nendmodule";
    let got = kinds(HdlSyntax::Verilog, text);
    let want = [
        (Token::Builtin, "`timescale"),
        (Token::Number, "1"),
        (Token::Number, "1"),
        (Token::Keyword, "module"),
        (Token::Comment, "// test"),
        (Token::Keyword, "initial"),
        (Token::Builtin, "$display"),
        (Token::String, "\"hi\""),
        (Token::Number, "8'hFF"),
        (Token::Comment, "/* done */"),
        (Token::Keyword, "endmodule"),
    ];
    assert_eq!(got, want);
}

#[test]
fn vhdl_keywords_ignore_case() {
    let text =
        "ENTITY e IS -- note\n  signal s : std_logic := '0';\n  x <= X\"FF\";\nend Architecture;";
    let got = kinds(HdlSyntax::Vhdl, text);
    assert!(got.contains(&(Token::Keyword, "ENTITY")));
    assert!(got.contains(&(Token::Keyword, "IS")));
    assert!(got.contains(&(Token::Keyword, "Architecture")));
    assert!(got.contains(&(Token::Comment, "-- note")));
    assert!(got.contains(&(Token::Builtin, "std_logic")));
    assert!(got.contains(&(Token::String, "'0'")));
    assert!(got.contains(&(Token::String, "X\"FF\"")));
    assert_eq!(HdlSyntax::for_path("rtl/Top.VHD"), HdlSyntax::Vhdl);
    assert_eq!(HdlSyntax::for_path("tb.sv"), HdlSyntax::Verilog);
}

#[test]
fn stretches_cover_the_text_on_char_boundaries() {
    for (syntax, text) in [
        (
            HdlSyntax::Verilog,
            "// µ comment\nwire β = 1'b0; \"open string µ",
        ),
        (HdlSyntax::Vhdl, "-- ü\nx <= \"1é\"; /* unclosed ß"),
        (HdlSyntax::Verilog, "$"),
        (HdlSyntax::Verilog, "'"),
    ] {
        let spans = tokens(syntax, text);
        let mut at = 0;
        for (_, start, end) in &spans {
            assert_eq!(*start, at, "gap in {text:?}");
            assert!(text.is_char_boundary(*start) && text.is_char_boundary(*end));
            at = *end;
        }
        assert_eq!(at, text.len(), "{text:?} not covered");
    }
}

#[test]
fn message_lines_are_underlined_in_their_colour() {
    let theme = UiTheme::default();
    let text = "module tb;\n  wire a /* two\nlines */;\nendmodule\n";
    let marks = [
        (2, Severity::Warning),
        (3, Severity::Error),
        (3, Severity::Warning),
    ];
    let job = highlight_hdl(
        HdlSyntax::Verilog,
        text,
        &marks,
        f32::INFINITY,
        FontId::monospace(12.0),
        &theme,
    );
    let line_of = |byte: usize| text.get(..byte).map_or(0, |t| t.matches('\n').count() + 1);
    for section in &job.sections {
        let underline = section.format.underline.color;
        let want = match line_of(section.byte_range.start) {
            2 => theme.warning,
            3 => theme.danger,
            _ => Color32::TRANSPARENT,
        };
        if want == Color32::TRANSPARENT {
            assert_eq!(section.format.underline.width, 0.0);
        } else {
            assert_eq!(underline, want, "section at {:?}", section.byte_range);
        }
    }
    // The block comment over lines 2 and 3 was split so each part takes its line's mark.
    let comment_parts = job.sections.iter().filter(|s| s.format.italics).count();
    assert_eq!(comment_parts, 2);
}
