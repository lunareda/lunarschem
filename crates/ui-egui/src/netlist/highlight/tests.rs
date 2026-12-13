// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::style::theme::UiThemeId;

#[test]
fn highlight_preserves_exact_text_across_formats_and_themes() {
    let spice = "* rc filter\nR1 in out 1k m=1\n.subckt inv A Y\n.ends\n";
    let verilog = "`timescale 1ns / 1ps\nmodule top(\n  input wire A,\n  output wire Y\n);\n  assign Y = A;\nendmodule\n";
    let vhdl = "library ieee;\nuse ieee.std_logic_1164.all;\nentity top is\nport ( A : in std_logic );\nend top ;\n";

    for theme_id in [UiThemeId::FerroBlue, UiThemeId::FerroLight] {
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
    let dark = HighlightPalette::from_theme(&UiTheme::from_id(UiThemeId::FerroBlue));
    let light = HighlightPalette::from_theme(&UiTheme::from_id(UiThemeId::FerroLight));
    assert_ne!(dark.keyword, light.keyword);
    assert_ne!(dark.number, light.number);
}
