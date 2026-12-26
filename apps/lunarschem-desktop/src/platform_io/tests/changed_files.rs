// SPDX-License-Identifier: GPL-3.0-or-later
//! Another program changes the file of an open schematic, or of one of its subcircuit sheets: no
//! save replaces that before the user says so.

use lunarschem_ui_egui::RecoveryAnswer;
use lunarschem_ui_egui::app::quitting::QuitReason;

use super::super::recovery::RecoveryJournal;
use super::layouts::pump_until;
use super::*;

const REPLACE: &str = "modal.replace_file.replace";
/// What the other program writes.
const OTHER: &str = "v {xschem version=3.4.8 file_version=1.2}\nN 0 0 90 0 {lab=OTHER}\n";

fn frame(ui: &mut LunarSchemUi, events: Vec<egui::Event>) {
    let input = egui::RawInput {
        events,
        ..Default::default()
    };
    let _ = egui::Context::default().run(input, |ctx| ui.ui(ctx));
}

fn press(ui: &mut LunarSchemUi, key: egui::Key) {
    let event = egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(ui, vec![event]);
}

/// Click the control `id` of the dialog on the screen.
fn click(ui: &mut LunarSchemUi, id: &str) -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut run = |events| {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| ui.ui(ctx));
        ui.last_layout.control_rects.get(id).copied()
    };
    run(Vec::new());
    let pos = run(Vec::new()).ok_or("the control is not shown")?.center();
    run(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        run(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    Ok(())
}

fn wire(ui: &mut LunarSchemUi, y: i32) -> Result<(), String> {
    ui.session
        .execute("sch.wire.add", &json!({ "a": [0, y], "b": [40, y] }))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Let the host act on what was asked of it, with `pick` as the answer of a file dialog, and say
/// whether the question about a changed file is on the screen then.
fn asks(ui: &mut LunarSchemUi, pick: Option<PathBuf>) -> Result<bool, String> {
    pump_until(ui, pick, |ui| {
        ui.pending_platform_requests().is_empty() && !ui.is_saving_any()
    })?;
    frame(ui, Vec::new());
    Ok(ui.last_layout.registered_controls.contains(REPLACE))
}

fn save(ui: &mut LunarSchemUi) -> Result<bool, String> {
    ui.request_save();
    asks(ui, None)
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| e.to_string())
}

/// `top.sch` with the subcircuit sheet `subcell.sch`, opened from `dir`.
fn open_design(dir: &Path) -> Result<(LunarSchemUi, PathBuf, PathBuf), String> {
    let (top, child) = (dir.join("top.sch"), dir.join("subcell.sch"));
    let head = "v {xschem version=3.4.8 file_version=1.2}\n";
    fs::write(
        &top,
        format!("{head}C {{subcell.sym}} 100 100 0 0 {{name=x1}}\n"),
    )
    .and_then(|()| fs::write(&child, format!("{head}N 0 0 40 0 {{lab=SUB}}\n")))
    .map_err(|e| e.to_string())?;
    let mut ui = LunarSchemUi::new();
    load_file_into_ui(&mut ui, &top, &[], true)?;
    Ok((ui, top, child))
}

#[test]
fn a_changed_schematic_or_sheet_is_not_replaced_unasked() -> Result<(), String> {
    let dir = scratch_dir("changed_design")?;
    let (mut ui, top, child) = open_design(&dir)?;
    // What the app wrote itself is no change, in either file.
    for y in [60, 80] {
        wire(&mut ui, y)?;
        ui.descend_hierarchy("x1")?;
        wire(&mut ui, y)?;
        assert!(!save(&mut ui)?);
        ui.ascend_hierarchy()?;
        assert!(!ui.is_active_dirty());
    }

    // The sheet changed: neither file is written until the answer.
    ui.descend_hierarchy("x1")?;
    wire(&mut ui, 100)?;
    fs::write(&child, OTHER).map_err(|e| e.to_string())?;
    let top_before = read(&top)?;
    assert!(save(&mut ui)?);
    press(&mut ui, egui::Key::Escape);
    assert!(!asks(&mut ui, None)?);
    assert_eq!((read(&child)?.as_str(), read(&top)?), (OTHER, top_before));
    assert!(ui.is_active_dirty());

    // The app stops, and the design file changes as well before the work is recovered.
    let start = || RecoveryJournal::start(&dir.join("kept")).ok_or("no journal");
    start()?.finish(&mut ui);
    fs::write(&top, OTHER).map_err(|e| e.to_string())?;
    let mut again = LunarSchemUi::new();
    let errors = start()?.settle_orphans(RecoveryAnswer::Recover, &mut again, &[]);
    assert_eq!(errors, Vec::<String>::new());
    // Enter saves the design elsewhere, but its sheet still has only the one file.
    assert!(save(&mut again)?);
    press(&mut again, egui::Key::Enter);
    let elsewhere = dir.join("mine.sch");
    assert!(asks(&mut again, Some(elsewhere.clone()))?);
    assert!(!elsewhere.exists());
    assert_eq!(
        (read(&child)?.as_str(), read(&top)?.as_str()),
        (OTHER, OTHER)
    );
    click(&mut again, REPLACE)?;
    assert!(!asks(&mut again, None)?);
    assert!(read(&elsewhere)?.contains("subcell.sym"));
    assert!(read(&child)?.contains("N 0 100 40 100"));
    assert_eq!(read(&top)?, OTHER);
    assert_eq!(again.source_path.as_deref(), elsewhere.to_str());
    assert!(!again.is_active_dirty());

    // Save As to the changed file itself: the file dialog asked, so nothing asks again.
    ui.ascend_hierarchy()?;
    fs::write(&child, read(&child)? + "\n").map_err(|e| e.to_string())?;
    ui.request_save_as();
    assert!(
        asks(&mut ui, Some(top.clone()))?,
        "the sheet is still asked about"
    );
    click(&mut ui, REPLACE)?;
    assert!(!asks(&mut ui, None)?);
    assert!(read(&top)?.contains("subcell.sym"));
    wire(&mut ui, 120)?;
    assert!(!save(&mut ui)?);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn closing_and_quitting_wait_for_the_answer_about_a_changed_file() -> Result<(), String> {
    let dir = scratch_dir("changed_close")?;
    let (mut ui, top, child) = open_design(&dir)?;
    wire(&mut ui, 60)?;
    fs::write(&top, OTHER).map_err(|e| e.to_string())?;

    let tabs = ui.tab_count();
    assert!(!ui.request_close_tab(ui.active_tab_index()));
    press(&mut ui, egui::Key::Enter);
    assert!(asks(&mut ui, None)?);
    press(&mut ui, egui::Key::Escape);
    assert!(!asks(&mut ui, None)?);
    assert_eq!((ui.tab_count(), read(&top)?.as_str()), (tabs, OTHER));

    // An edited sheet goes to the file of its own design, not to that of the one in front.
    ui.descend_hierarchy("x1")?;
    wire(&mut ui, 60)?;
    ui.ascend_hierarchy()?;
    let front = dir.join("front");
    fs::create_dir(&front).map_err(|e| e.to_string())?;
    let (_, front_top, front_child) = open_design(&front)?;
    load_file_into_ui(&mut ui, &front_top, &[], true)?;
    let front_text = read(&front_child)?;

    // Cancel withdraws a quit; Replace carries it on.
    for replace in [false, true] {
        ui.request_quit(QuitReason::User);
        frame(&mut ui, Vec::new());
        press(&mut ui, egui::Key::Enter);
        assert_eq!(ui.settle_quit(false), None);
        assert!(asks(&mut ui, None)?);
        assert_eq!(ui.settle_quit(false), None, "waits for the answer");
        assert_eq!(read(&top)?, OTHER);
        if replace {
            click(&mut ui, REPLACE)?;
        } else {
            press(&mut ui, egui::Key::Escape);
        }
        assert!(!asks(&mut ui, None)?);
        assert_eq!(ui.settle_quit(false).is_some(), replace);
    }
    assert!(read(&top)?.contains("subcell.sym"));
    assert!(read(&child)?.contains("N 0 60 40 60"));
    assert_eq!(read(&front_child)?, front_text);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
