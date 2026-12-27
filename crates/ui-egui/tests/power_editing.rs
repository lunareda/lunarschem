// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for M10A Phase 4 power-user editing:
//! clipboard Copy/Paste across tabs, modal Move (`M`) + `R` rotate + orthogonal
//! rubberband, cross-sheet net highlighting (`K` / `hier.descend`), Find & Replace
//! auto-descend, and ERC Diagnostics panel jump-to-issue.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_core::{Point, Rotation};
use lunarschem_ui_egui::{ActiveTool, LunarSchemUi, PanelId};
use serde_json::{Value, json};

fn default_input(width: f32, height: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height))),
        ..RawInput::default()
    }
}

fn run_frame(ui_state: &mut LunarSchemUi, ctx: &egui::Context, input: RawInput) {
    let _ = ctx.run(input, |ctx| {
        ui_state.ui(ctx);
    });
}

fn press_key(ui_state: &mut LunarSchemUi, ctx: &egui::Context, key: Key, mods: Modifiers) {
    let mut input = default_input(1280.0, 800.0);
    input.modifiers = mods;
    input.events.push(Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: mods,
    });
    run_frame(ui_state, ctx, input);
}

fn click_world_with_mods(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    world: Point,
    mods: Modifiers,
) {
    let sp = ui_state.camera.world_to_screen(world);
    let pos = Pos2::new(sp.x as f32, sp.y as f32);
    let mut press = default_input(1280.0, 800.0);
    press.modifiers = mods;
    press.events.push(Event::PointerMoved(pos));
    press.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: mods,
    });
    run_frame(ui_state, ctx, press);

    let mut release = default_input(1280.0, 800.0);
    release.modifiers = mods;
    release.events.push(Event::PointerMoved(pos));
    release.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: mods,
    });
    run_frame(ui_state, ctx, release);
}

fn click_world(ui_state: &mut LunarSchemUi, ctx: &egui::Context, world: Point) {
    click_world_with_mods(ui_state, ctx, world, Modifiers::NONE);
}

fn double_click_world(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    world: Point,
    mods: Modifiers,
) {
    click_world_with_mods(ui_state, ctx, world, mods);
    click_world_with_mods(ui_state, ctx, world, mods);
}

fn advance_time(ui_state: &mut LunarSchemUi, ctx: &egui::Context, seconds: f64) {
    let next = ctx.input(|i| i.time) + seconds;
    let mut input = default_input(1280.0, 800.0);
    input.time = Some(next);
    run_frame(ui_state, ctx, input);
}

#[test]
fn copy_paste_across_tabs_and_modal_move_with_rotate_and_rubberband() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let ctx = egui::Context::default();
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    // Switch to Edit ribbon and verify Phase 4 buttons register.
    ui.toolbar_menu.open = Some(lunarschem_ui_egui::ToolMenu::Edit);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(
        ui.last_layout
            .registered_controls
            .contains("ribbon.edit.copy")
    );
    assert!(
        ui.last_layout
            .registered_controls
            .contains("ribbon.edit.rubberband")
    );

    // Select all in Tab 0, copy, open Tab 1, begin Paste ghost, rotate R, click to paste.
    ui.select_all();
    ui.copy_selection(Some(&ctx))?;
    assert!(ui.clipboard_snippet.is_some());

    ui.open_new_tab();
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    ui.begin_paste(None)?;
    assert_eq!(ui.active_tool, ActiveTool::Paste);

    press_key(&mut ui, &ctx, Key::R, Modifiers::COMMAND);
    assert_eq!(ui.paste_tool.as_ref().map(|p| p.rot), Some(Rotation::Deg90));

    click_world(&mut ui, &ctx, Point::new(100.0, 100.0));
    assert_eq!(ui.active_tool, ActiveTool::Select);
    assert!(
        ui.session
            .document
            .as_schematic()
            .is_some_and(|s| !s.instances.is_empty())
    );

    // Build a clean resistor + attached horizontal wire on a fresh schematic for modal Move `M`.
    ui.new_schematic();
    ui.register_symbol_text(
        "res.sym",
        "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n",
    )?;
    ui.session
        .execute(
            "sch.instance.place",
            &json!({ "symbol": "res.sym", "pos": [100.0, 100.0], "snap": false }),
        )
        .map_err(|e| e.to_string())?;
    ui.session
        .execute(
            "sch.wire.add",
            &json!({ "a": [20.0, 70.0], "b": [100.0, 70.0], "snap": false }),
        )
        .map_err(|e| e.to_string())?;
    ui.session
        .execute("sel.set", &json!({ "instances": [0] }))
        .map_err(|e| e.to_string())?;
    ui.sync_from_revision();
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    press_key(&mut ui, &ctx, Key::M, Modifiers::NONE);
    assert_eq!(ui.active_tool, ActiveTool::Move);
    assert!(ui.drag_move.as_ref().is_some_and(|dm| dm.modal));
    press_key(&mut ui, &ctx, Key::Tab, Modifiers::NONE);
    assert_eq!(
        ui.active_move_rubberband(),
        lunarschem_ui_egui::UiRubberbandMode::Orthogonal
    );
    press_key(&mut ui, &ctx, Key::R, Modifiers::COMMAND);
    assert_eq!(ui.drag_move.as_ref().map(|d| d.rot), Some(Rotation::Deg90));
    click_world(&mut ui, &ctx, Point::new(140.0, 120.0));
    assert_eq!(ui.active_tool, ActiveTool::Select);

    let sch = ui
        .session
        .document
        .as_schematic()
        .ok_or("missing schematic")?;
    assert_eq!(sch.instances[0].rot, Rotation::Deg90);
    assert!(sch.wires.len() >= 2);
    Ok(())
}

#[test]
fn inspect_ribbon_cross_sheet_highlight_find_replace_and_erc_jump() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let ctx = egui::Context::default();

    ui.register_symbol_text(
        "ipin.sym",
        "v {xschem version=3.4.8}\nK {type=ipin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n",
    )?;
    ui.register_symbol_text(
        "res.sym",
        "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n",
    )?;
    ui.register_symbol_text(
        "sub.sym",
        "v {xschem version=3.4.8}\nK {type=subcircuit schematic=sub.sch template=\"name=X1\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=IN dir=in}\n",
    )?;
    ui.register_schematic_text(
        "sub.sch",
        "v {xschem version=3.4.8}\nC {ipin.sym} 0 0 0 0 {name=p1 lab=IN}\nC {res.sym} 40 30 0 0 {name=Rsub value=47k}\nN 0 0 40 0 {}\n",
    )?;
    ui.load_document_text(
        "top.sch",
        "v {xschem version=3.4.8}\nC {ipin.sym} 0 0 0 0 {name=p0 lab=VIN}\nC {sub.sym} 40 0 0 0 {name=Xsub}\nN 0 0 40 0 {lab=VIN}\n",
    )?;

    ui.toolbar_menu.open = Some(lunarschem_ui_egui::ToolMenu::Inspect);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(
        ui.last_layout
            .registered_controls
            .contains("ribbon.inspect.find")
    );
    assert!(
        ui.last_layout
            .registered_controls
            .contains("ribbon.inspect.erc")
    );

    // Highlight VIN -> descend into Xsub -> IN highlighted in child!
    ui.toggle_highlight_net("VIN");
    assert!(ui.session.highlighted_nets().contains_key("VIN"));
    ui.descend_hierarchy("Xsub")?;
    assert!(ui.session.highlighted_nets().contains_key("IN"));
    ui.ascend_hierarchy()?;

    // Open Find & Replace, search across hierarchy, and verify jump descends into sub.sch.
    press_key(&mut ui, &ctx, Key::F, Modifiers::COMMAND);
    assert!(ui.panels.find.open);
    ui.find_replace.query = "47k".to_owned();
    ui.find_replace.scope_hierarchy = true;
    ui.run_find_query();
    assert_eq!(ui.find_replace.results.len(), 1);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(ui.last_layout.registered_controls.contains("find.window"));

    let m = ui.find_replace.results[0].clone();
    ui.navigate_to_sheet_and_target(
        &m.hier_path,
        Some(&m.target_kind),
        Some(m.index),
        Some(Point::new(m.pos[0], m.pos[1])),
    );
    assert_eq!(ui.session.hier_path(), "Xsub.");
    assert_eq!(ui.session.selection.instances, [1].into_iter().collect());

    // Ascend back to root and run hierarchical ERC.
    ui.ascend_hierarchy()?;
    ui.erc_panel.hierarchy = true;
    ui.run_erc();
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(ui.last_layout.registered_controls.contains("erc.window"));
    assert!(
        ui.erc_panel
            .report
            .as_ref()
            .is_some_and(|r| r.sheets_checked == 2)
    );
    let _ = Value::Null;
    Ok(())
}

#[test]
fn double_click_element_expands_collapsed_inspector() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let ctx = egui::Context::default();
    ui.new_schematic();
    ui.register_symbol_text(
        "res.sym",
        "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\nL 4 0 -27.5 0 27.5 {}\n",
    )?;
    ui.session
        .execute(
            "sch.instance.place",
            &json!({ "symbol": "res.sym", "pos": [100.0, 100.0], "snap": false }),
        )
        .map_err(|e| e.to_string())?;
    ui.sync_from_revision();
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    ui.set_panel_collapsed(PanelId::Inspector, true);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    assert!(ui.panels.inspector.collapsed);

    double_click_world(&mut ui, &ctx, Point::new(100.0, 100.0), Modifiers::NONE);
    assert_eq!(ui.session.selection.instances, [0].into_iter().collect());
    // Default setting opens the dedicated Edit Component popup instead of auto-expanding Inspector.
    assert!(ui.component_dialog.is_some());
    assert!(ui.panels.inspector.collapsed);

    // Close popup and verify turning off popup-editor falls back to expanding Inspector.
    ui.component_dialog = None;
    ui.double_click_popup_editor = false;
    advance_time(&mut ui, &ctx, 1.0);
    double_click_world(&mut ui, &ctx, Point::new(100.0, 100.0), Modifiers::NONE);
    assert!(ui.component_dialog.is_none());
    assert!(!ui.panels.inspector.collapsed);
    assert!(ui.panels.is_expanded(PanelId::Inspector, true));
    Ok(())
}

#[test]
fn double_click_empty_canvas_keeps_inspector_collapsed() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let ctx = egui::Context::default();
    ui.new_schematic();
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    ui.set_panel_collapsed(PanelId::Inspector, true);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    let zoom_before = ui.camera.zoom;

    double_click_world(&mut ui, &ctx, Point::new(200.0, 200.0), Modifiers::NONE);
    assert!(ui.panels.inspector.collapsed);
    assert!((ui.camera.zoom - zoom_before).abs() < 1e-9);
    Ok(())
}

#[test]
fn command_double_click_subcircuit_descends() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let ctx = egui::Context::default();
    ui.register_symbol_text(
        "sub.sym",
        "v {xschem version=3.4.8}\nK {type=subcircuit schematic=sub.sch template=\"name=X1\"}\nB 4 -20 -20 20 20 {}\nB 5 -2.5 -2.5 2.5 2.5 {name=IN dir=in}\n",
    )?;
    ui.register_schematic_text("sub.sch", "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=IN}\n")?;
    ui.load_document_text(
        "top.sch",
        "v {xschem version=3.4.8}\nC {sub.sym} 100 100 0 0 {name=Xsub}\n",
    )?;
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    ui.set_panel_collapsed(PanelId::Inspector, true);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    double_click_world(&mut ui, &ctx, Point::new(100.0, 100.0), Modifiers::COMMAND);
    assert_eq!(ui.session.hier_path(), "Xsub.");
    assert!(ui.panels.inspector.collapsed);
    Ok(())
}

#[test]
fn command_double_click_leaf_and_macro_model_opens_inspector_without_error() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let ctx = egui::Context::default();
    ui.new_schematic();
    ui.register_symbol_text(
        "res.sym",
        "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k\"}\nB 4 -20 -20 20 20 {}\n",
    )?;
    ui.register_symbol_text(
        "opamp.sym",
        "v {xschem version=3.4.8}\nK {type=subcircuit spice_sym_def=\".subckt opamp IN OUT\\n.ends\" template=\"name=X1 model=opamp\"}\nB 4 -20 -20 20 20 {}\n",
    )?;
    ui.session
        .execute(
            "sch.instance.place",
            &json!({ "symbol": "res.sym", "pos": [100.0, 100.0], "snap": false }),
        )
        .map_err(|e| e.to_string())?;
    ui.session
        .execute(
            "sch.instance.place",
            &json!({ "symbol": "opamp.sym", "pos": [220.0, 100.0], "snap": false }),
        )
        .map_err(|e| e.to_string())?;
    ui.sync_from_revision();
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    // Normal leaf primitive: Cmd/Ctrl + double-click opens Inspector with no error.
    ui.set_panel_collapsed(PanelId::Inspector, true);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    double_click_world(&mut ui, &ctx, Point::new(100.0, 100.0), Modifiers::COMMAND);
    assert_eq!(ui.session.hier_path(), "");
    assert!(ui.panels.is_expanded(PanelId::Inspector, true));
    assert_eq!(ui.last_error(), None);

    // SPICE macro-model (`type=subcircuit` + `spice_sym_def`, no `schematic=`): also opens Inspector.
    advance_time(&mut ui, &ctx, 2.0);
    ui.set_panel_collapsed(PanelId::Inspector, true);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    double_click_world(&mut ui, &ctx, Point::new(220.0, 100.0), Modifiers::COMMAND);
    assert_eq!(ui.session.selection.instances, [1].into_iter().collect());
    assert_eq!(ui.session.hier_path(), "");
    assert_eq!(ui.last_error(), None);
    assert!(ui.panels.is_expanded(PanelId::Inspector, true));
    Ok(())
}

#[test]
fn command_double_click_missing_explicit_subcircuit_reports_error() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let ctx = egui::Context::default();
    ui.register_symbol_text(
        "sub_missing.sym",
        "v {xschem version=3.4.8}\nK {type=subcircuit schematic=missing.sch template=\"name=X1\"}\nB 4 -20 -20 20 20 {}\n",
    )?;
    ui.load_document_text(
        "top.sch",
        "v {xschem version=3.4.8}\nC {sub_missing.sym} 100 100 0 0 {name=Xmiss}\n",
    )?;
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    ui.set_panel_collapsed(PanelId::Inspector, true);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    double_click_world(&mut ui, &ctx, Point::new(100.0, 100.0), Modifiers::COMMAND);
    assert_eq!(ui.session.hier_path(), "");
    assert!(ui.panels.inspector.collapsed);
    assert!(
        ui.last_error()
            .is_some_and(|e| e.contains("no registered subcircuit schematic found"))
    );
    Ok(())
}

#[test]
fn component_dialog_focuses_lab_and_refocuses_on_reopen() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let ctx = egui::Context::default();
    ui.register_symbol_text(
        "devices/ipin.sym",
        "v {xschem version=3.4.8}\nK {type=ipin format=\"*.ipin @lab\" template=\"name=p1 lab=xxx\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=out}\n",
    )?;
    ui.load_document_text(
        "top.sch",
        "v {xschem version=3.4.8}\nC {devices/ipin.sym} 0 0 0 0 {name=p1 lab=vin}\n",
    )?;
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));

    let type_text = |ui: &mut LunarSchemUi, ctx: &egui::Context, text: &str| {
        let mut input = default_input(1280.0, 800.0);
        input.events.push(egui::Event::Text(text.to_owned()));
        run_frame(ui, ctx, input);
    };
    let row_val = |ui: &LunarSchemUi, key: &str| -> Option<String> {
        ui.component_dialog.as_ref().and_then(|d| {
            d.rows
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        })
    };

    // First open: `lab` (not `name`) should receive focus without replacing existing text.
    ui.open_component_dialog(0);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    type_text(&mut ui, &ctx, "_in");
    assert_eq!(row_val(&ui, "name").as_deref(), Some("p1"));
    let first_lab = row_val(&ui, "lab").ok_or("missing lab row")?;
    assert!(
        first_lab.contains("vin") && first_lab.contains("_in"),
        "expected lab to keep existing text and receive typed input, got {first_lab:?}"
    );

    // Close and reopen the same instance: `lab` must autofocus again.
    ui.component_dialog = None;
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    // The double-click that opens it must not take the focus away again.
    double_click_world(&mut ui, &ctx, Point::new(0.0, 0.0), Modifiers::NONE);
    run_frame(&mut ui, &ctx, default_input(1280.0, 800.0));
    type_text(&mut ui, &ctx, "2");
    assert_eq!(row_val(&ui, "name").as_deref(), Some("p1"));
    let second_lab = row_val(&ui, "lab").ok_or("missing lab row on reopen")?;
    assert!(
        second_lab.contains("vin") && second_lab.contains('2'),
        "expected lab to autofocus on reopen, got {second_lab:?}"
    );
    Ok(())
}
