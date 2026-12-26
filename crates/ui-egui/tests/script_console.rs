// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for the floating Script Console UI.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_ui_egui::{
    LunarSchemUi, PlatformRequest, PythonScriptDelivery, ScriptLang, starter_snippets,
};
use serde_json::json;

fn default_input(width: f32, height: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height))),
        ..RawInput::default()
    }
}

fn run_frame(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    input: RawInput,
) -> egui::FullOutput {
    ctx.run(input, |ctx| {
        ui_state.ui(ctx);
    })
}

fn click_control(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    control_id: &str,
) -> Result<(), String> {
    let rect = ui_state
        .last_layout
        .control_rects
        .get(control_id)
        .copied()
        .ok_or_else(|| format!("missing control `{control_id}`"))?;
    let pos = rect.center();

    let mut hover = default_input(1280.0, 800.0);
    hover.events.push(Event::PointerMoved(pos));
    run_frame(ui_state, ctx, hover);

    let mut press = default_input(1280.0, 800.0);
    press.events.push(Event::PointerMoved(pos));
    press.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, press);

    let mut release = default_input(1280.0, 800.0);
    release.events.push(Event::PointerMoved(pos));
    release.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, release);
    Ok(())
}

fn press_key(ui_state: &mut LunarSchemUi, ctx: &egui::Context, key: Key, modifiers: Modifiers) {
    let mut input = default_input(1280.0, 800.0);
    input.modifiers = modifiers;
    input.events.push(Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    run_frame(ui_state, ctx, input);
}

#[test]
fn script_console_toggles_via_top_bar_ctrl_backtick_palette_and_esc() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!app.panels.script_console.open);

    // 1. Top App Bar button opens console and places it inside canvas above nav pill.
    click_control(&mut app, &ctx, "top.script_console")?;
    assert!(app.panels.script_console.open);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let console_rect = app
        .last_layout
        .script_console_rect
        .ok_or("missing script_console_rect")?;
    let canvas_rect = app.last_layout.canvas_rect.ok_or("missing canvas_rect")?;
    let nav_rect = app
        .last_layout
        .nav_pill_rect
        .ok_or("missing nav_pill_rect")?;
    assert!(canvas_rect.contains_rect(console_rect.shrink(1.0)));
    assert!(console_rect.bottom() <= nav_rect.top() + 2.0);

    // 2. Esc closes console even when its editor is focused.
    press_key(&mut app, &ctx, Key::Escape, Modifiers::NONE);
    assert!(!app.panels.script_console.open);

    // 3. Ctrl+` toggles console open and closed again.
    press_key(&mut app, &ctx, Key::Backtick, Modifiers::CTRL);
    assert!(app.panels.script_console.open);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    press_key(&mut app, &ctx, Key::Backtick, Modifiers::CTRL);
    assert!(!app.panels.script_console.open);

    // 4. Choosing `script.eval` from Search commands [S] opens the console.
    app.execute_palette_command("script.eval");
    assert!(app.panels.script_console.open);
    Ok(())
}

#[test]
fn lua_snippet_runs_mutates_netlists_and_undoes_in_one_step() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.new_schematic();
    assert!(app.script_console.lua_draft.is_empty());
    assert!(app.script_console.tcl_draft.is_empty());
    let snippet = lunarschem_ui_egui::starter_snippets()
        .iter()
        .find(|s| s.id == "lua_rc_lowpass")
        .ok_or("missing lua_rc_lowpass starter snippet")?;
    app.script_console.load_code(snippet.lang, snippet.code);
    app.open_script_console();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Loaded RC Low-Pass snippet builds the circuit.
    click_control(&mut app, &ctx, "script_console.run")?;
    let sch = app
        .session
        .document
        .as_schematic()
        .ok_or("expected schematic")?;
    // Six parts plus the net label parts for VIN and VOUT.
    assert_eq!(sch.instances.len(), 8);
    assert_eq!(sch.wires.len(), 6);
    assert_eq!(app.script_console.log.len(), 1);
    assert!(!app.script_console.log[0].is_error);

    let spice = app
        .session
        .execute("netlist.spice", &json!({}))
        .map_err(|e| e.to_string())?;
    let spice_text = spice["spice"].as_str().unwrap_or("");
    assert!(
        spice_text.contains("R1 VIN VOUT 10k"),
        "spice:\n{spice_text}"
    );
    assert!(
        spice_text.contains("C1 VOUT 0 100p"),
        "spice:\n{spice_text}"
    );

    // Single undo reverts all generated instances and wires.
    app.undo()?;
    let sch_after = app
        .session
        .document
        .as_schematic()
        .ok_or("expected schematic")?;
    assert!(sch_after.instances.is_empty());
    assert!(sch_after.wires.is_empty());
    Ok(())
}

#[test]
fn language_switch_preserves_drafts_ctrl_enter_runs_without_newline_and_clear_works()
-> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.open_script_console();
    app.script_console.lua_draft = "return 1 + 2".to_owned();
    app.script_console.tcl_draft = "puts {tcl hello}; expr {6 * 7}".to_owned();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Ctrl+Enter runs Lua while focused without adding a newline.
    press_key(&mut app, &ctx, Key::Enter, Modifiers::CTRL);
    assert_eq!(app.script_console.lua_draft, "return 1 + 2");
    assert_eq!(app.script_console.log.len(), 1);
    assert!(
        app.script_console.log[0]
            .lines
            .iter()
            .any(|l| l.contains("=> 3"))
    );

    // Switch to Tcl, verify Lua draft preserved, run Tcl, and clear log.
    click_control(&mut app, &ctx, "script_console.lang.tcl")?;
    assert_eq!(app.script_console.lang, ScriptLang::Tcl);
    assert_eq!(app.script_console.lua_draft, "return 1 + 2");

    click_control(&mut app, &ctx, "script_console.run")?;
    assert_eq!(app.script_console.log.len(), 2);
    assert!(
        app.script_console.log[1]
            .lines
            .iter()
            .any(|l| l == "tcl hello")
    );
    assert!(app.script_console.log[1].lines.iter().any(|l| l == "=> 42"));

    click_control(&mut app, &ctx, "script_console.clear")?;
    assert!(app.script_console.log.is_empty());
    Ok(())
}

#[test]
fn desktop_python_runner_controls_are_hidden_on_web_and_log_output_on_desktop() -> Result<(), String>
{
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.open_script_console();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    assert!(
        app.last_layout
            .control_rects
            .contains_key("script_console.run_python")
    );

    // Click Run .py... -> emits PlatformRequest::RunPythonScript and switches to Cancel .py.
    click_control(&mut app, &ctx, "script_console.run_python")?;
    let reqs = app.drain_platform_requests();
    assert_eq!(
        reqs,
        vec![PlatformRequest::RunPythonScript {
            run_id: 1,
            path: None,
            timeout_ms: 30_000,
        }]
    );
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .control_rects
            .contains_key("script_console.cancel_python")
    );

    // Deliver result -> appends stdout/stderr into the console log.
    app.deliver_python_script_result(
        1,
        Ok(PythonScriptDelivery {
            exit_code: Some(0),
            stdout: "generated 4 cells\n".to_owned(),
            stderr: String::new(),
            duration_ms: 42,
            cancelled: false,
        }),
    );
    assert_eq!(app.script_console.log.len(), 1);
    assert!(app.script_console.log[0].header.contains("exit=0"));
    assert_eq!(app.script_console.log[0].lines, vec!["generated 4 cells"]);

    // On Web (`enable_web_sim`), Desktop-only Python button must be completely hidden.
    app.enable_web_sim();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        !app.last_layout
            .control_rects
            .contains_key("script_console.run_python")
    );
    assert!(
        !app.last_layout
            .control_rects
            .contains_key("script_console.cancel_python")
    );
    Ok(())
}

#[test]
fn collapse_title_card_splitter_drag_tab_indent_and_tcl_snippet_work() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.open_script_console();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    let expanded_h = app
        .last_layout
        .script_console_rect
        .ok_or("missing expanded rect")?
        .height();
    assert!(expanded_h >= 200.0);

    // 1. Collapse to single-line title card.
    click_control(&mut app, &ctx, "script_console.collapse")?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.panels.script_console.collapsed);
    assert!(
        !app.last_layout
            .control_rects
            .contains_key("script_console.editor")
    );
    let collapsed_rect = app
        .last_layout
        .script_console_rect
        .ok_or("missing collapsed rect")?;
    assert!(
        collapsed_rect.height() <= 48.0,
        "collapsed height was {}",
        collapsed_rect.height()
    );

    // 2. Ctrl+` expands from collapsed state rather than closing.
    press_key(&mut app, &ctx, Key::Backtick, Modifiers::CTRL);
    assert!(app.panels.script_console.open);
    assert!(!app.panels.script_console.collapsed);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // 3. Dragging the horizontal splitter adjusts editor_fraction.
    let splitter_rect = app
        .last_layout
        .control_rects
        .get("script_console.splitter")
        .copied()
        .ok_or("missing script_console.splitter")?;
    let initial_fraction = app.script_console.editor_fraction;
    let start = splitter_rect.center();
    let end = Pos2::new(start.x, start.y + 40.0);

    let mut press = default_input(1280.0, 800.0);
    press.events.push(Event::PointerMoved(start));
    press.events.push(Event::PointerButton {
        pos: start,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, press);

    let mut drag = default_input(1280.0, 800.0);
    drag.events.push(Event::PointerMoved(end));
    run_frame(&mut app, &ctx, drag);

    let mut release = default_input(1280.0, 800.0);
    release.events.push(Event::PointerMoved(end));
    release.events.push(Event::PointerButton {
        pos: end,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(&mut app, &ctx, release);
    assert!(app.script_console.editor_fraction > initial_fraction);

    // 4. Tab inserts 4 spaces when editor has focus.
    app.script_console.load_code(ScriptLang::Lua, "return 1");
    app.script_console.focus_editor_pending = true;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    press_key(&mut app, &ctx, Key::Tab, Modifiers::NONE);
    assert!(
        app.script_console.lua_draft.contains("    "),
        "draft: {:?}",
        app.script_console.lua_draft
    );

    // 5. Built-in Tcl engineering math snippet executes cleanly without errors.
    let tcl_snippet = starter_snippets()
        .iter()
        .find(|s| s.id == "tcl_eng_math")
        .ok_or("missing tcl_eng_math snippet")?;
    app.script_console
        .load_code(tcl_snippet.lang, tcl_snippet.code);
    app.run_script_console();
    let last_entry = app.script_console.log.back().ok_or("missing log entry")?;
    assert!(
        !last_entry.is_error,
        "unexpected error: {:?}",
        last_entry.lines
    );
    assert!(
        last_entry.lines.iter().any(|l| l.contains("R = 20k ohm")),
        "lines: {:?}",
        last_entry.lines
    );

    // 6. Clicking Run .lua... emits OpenScriptFileDialog and deliver_script_file_and_run executes it.
    click_control(&mut app, &ctx, "script_console.run_lua")?;
    assert_eq!(
        app.drain_platform_requests(),
        vec![PlatformRequest::OpenScriptFileDialog]
    );
    app.deliver_script_file_and_run("demo.lua", "print('from file')\nreturn 123");
    assert_eq!(app.script_console.lang, ScriptLang::Lua);
    let file_entry = app.script_console.log.back().ok_or("missing file log")?;
    assert!(!file_entry.is_error);
    assert!(file_entry.lines.iter().any(|l| l == "from file"));
    assert!(file_entry.lines.iter().any(|l| l == "=> 123"));
    Ok(())
}

fn drag_between(ui_state: &mut LunarSchemUi, ctx: &egui::Context, from: Pos2, to: Pos2) {
    let mut hover = default_input(1280.0, 800.0);
    hover.events.push(Event::PointerMoved(from));
    run_frame(ui_state, ctx, hover);

    let mut press = default_input(1280.0, 800.0);
    press.events.push(Event::PointerMoved(from));
    press.events.push(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, press);

    let mut drag = default_input(1280.0, 800.0);
    drag.events.push(Event::PointerMoved(to));
    run_frame(ui_state, ctx, drag);

    let mut release = default_input(1280.0, 800.0);
    release.events.push(Event::PointerMoved(to));
    release.events.push(Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, release);
}

#[test]
fn title_drag_moves_window_and_collapsed_bar_remembers_its_own_location() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.open_script_console();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // 1. Clicking & dragging directly on "Script Console" title moves the expanded window.
    let before_exp = app
        .last_layout
        .script_console_rect
        .ok_or("missing expanded rect")?;
    let exp_title = app
        .last_layout
        .control_rects
        .get("script_console.title")
        .copied()
        .ok_or("missing expanded title rect")?;
    drag_between(
        &mut app,
        &ctx,
        exp_title.center(),
        Pos2::new(exp_title.center().x - 80.0, exp_title.center().y - 50.0),
    );
    let after_exp = app
        .last_layout
        .script_console_rect
        .ok_or("missing expanded rect after drag")?;
    assert!(
        (after_exp.min.x - before_exp.min.x).abs() > 40.0
            && (after_exp.min.y - before_exp.min.y).abs() > 25.0,
        "expanded window did not move when dragging title: before={before_exp:?} after={after_exp:?}"
    );

    // 2. Collapse -> drag collapsed card down toward bottom -> expand -> move expanded window ->
    //    collapse again: the collapsed card must remain parked at the bottom location.
    click_control(&mut app, &ctx, "script_console.collapse")?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let before_collapsed = app
        .last_layout
        .script_console_rect
        .ok_or("missing initial collapsed rect")?;
    let collapsed_title = app
        .last_layout
        .control_rects
        .get("script_console.title")
        .copied()
        .ok_or("missing collapsed title rect")?;
    let target_y = collapsed_title.center().y + 180.0;
    drag_between(
        &mut app,
        &ctx,
        collapsed_title.center(),
        Pos2::new(collapsed_title.center().x + 60.0, target_y),
    );
    let parked_collapsed = app
        .last_layout
        .script_console_rect
        .ok_or("missing parked collapsed rect")?;
    assert!(
        parked_collapsed.min.y > before_collapsed.min.y + 100.0,
        "collapsed bar did not move when dragging title: before={before_collapsed:?} after={parked_collapsed:?}"
    );

    // Maximize, move the expanded window elsewhere, then minimize again.
    click_control(&mut app, &ctx, "script_console.collapse")?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!app.panels.script_console.collapsed);
    let exp_title_after = app
        .last_layout
        .control_rects
        .get("script_console.title")
        .copied()
        .ok_or("missing re-expanded title rect")?;
    drag_between(
        &mut app,
        &ctx,
        exp_title_after.center(),
        Pos2::new(
            exp_title_after.center().x + 90.0,
            exp_title_after.center().y - 40.0,
        ),
    );

    click_control(&mut app, &ctx, "script_console.collapse")?;
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.panels.script_console.collapsed);
    let restored_collapsed = app
        .last_layout
        .script_console_rect
        .ok_or("missing restored collapsed rect")?;
    assert!(
        (restored_collapsed.min - parked_collapsed.min).length() < 2.0,
        "collapsed bar lost its position: parked={:?} restored={:?}",
        parked_collapsed.min,
        restored_collapsed.min
    );
    Ok(())
}

#[test]
fn live_canvas_evaluates_lua_and_tcleval_text_expressions() -> Result<(), String> {
    let mut app = LunarSchemUi::new();
    app.new_schematic();
    app.session
        .execute(
            "project.config.load_toml",
            &json!({ "text": "[pdk.vars]\nCORNER = \"ff\"\n" }),
        )
        .map_err(|e| e.to_string())?;
    app.session
        .execute(
            "lib.register_symbol",
            &json!({
                "name": "eval_res.sym",
                "text": "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 val=2000\"}\nT {lua(name .. '=' .. to_eng(val)) / tcleval($::CORNER)} 0 0 0 0 0.2 0.2 {}\n"
            }),
        )
        .map_err(|e| e.to_string())?;
    app.session
        .execute(
            "sch.instance.place",
            &json!({ "symbol": "eval_res.sym", "pos": [0, 0], "props": { "name": "R9", "val": "4000" } }),
        )
        .map_err(|e| e.to_string())?;

    let scene = app.current_scene();
    let has_evaluated_label = scene.items.iter().any(|item| match item {
        lunarschem_render::DrawItem::Text { content, .. } => content == "R9=4k / ff",
        _ => false,
    });
    assert!(
        has_evaluated_label,
        "expected evaluated `R9=4k / ff` label in live canvas scene: {:?}",
        scene.items
    );
    Ok(())
}
