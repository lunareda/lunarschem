// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::style::theme::UiThemeId;

#[test]
fn highlighter_preserves_exact_source_text_and_wrapped_line_numbers() {
    let theme = UiTheme::from_id(UiThemeId::LunarBlue);
    let font = FontId::monospace(13.0);

    let lua_src =
        "-- comment\nlocal r = 10\nlunarschem.place(\"devices/res.sym\", {0, 0}) -- μΩ\nreturn r";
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
        let job =
            highlight_script_layout_job(ScriptLang::Lua, wrapped_src, 140.0, font.clone(), &theme);
        let galley = ctx.fonts(|f| f.layout_job(job));
        assert!(
            galley.rows.len() > 3,
            "expected soft wrap, got {} rows",
            galley.rows.len()
        );
        let offsets = crate::components::code_view::line_starts(&galley);
        let nums: Vec<usize> = offsets.iter().map(|(n, _)| *n).collect();
        assert_eq!(nums, vec![1, 2, 3]);
        assert!(offsets[2].1 > offsets[1].1);
    });

    let huge = "x".repeat(MAX_HIGHLIGHT_BYTES + 32);
    let huge_job = highlight_script_layout_job(ScriptLang::Lua, &huge, 500.0, font, &theme);
    assert_eq!(huge_job.text.len(), huge.len());
    assert_eq!(huge_job.sections.len(), 1);
}
