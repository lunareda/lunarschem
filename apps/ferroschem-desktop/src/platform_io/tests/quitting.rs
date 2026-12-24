// SPDX-License-Identifier: GPL-3.0-or-later
//! Quitting with unsaved work (ADR 0040), with the files and dialogs of the desktop app.

use ferroschem_ui_egui::app::quitting::{QuitAnswer, QuitReason};

use super::super::recovery::RecoveryJournal;
use super::layouts::{draw, pump_until};
use super::*;

pub(super) fn frame(ui: &mut FerroSchemUi, key: Option<egui::Key>) {
    let events = key.map(|key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let input = egui::RawInput {
        events: events.into_iter().collect(),
        ..Default::default()
    };
    let _ = egui::Context::default().run(input, |ctx| ui.ui(ctx));
}

fn asked(ui: &FerroSchemUi) -> bool {
    let controls = &ui.last_layout.registered_controls;
    controls.contains("modal.quit.save")
}

fn wire(ui: &mut FerroSchemUi) -> Result<(), String> {
    ui.session
        .execute("sch.wire.add", &json!({ "a": [0, 0], "b": [40, 0] }))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// A saved schematic with a change, a new symbol and a new layout.
fn three_unsaved(dir: &Path) -> Result<(FerroSchemUi, PathBuf), String> {
    let mut ui = FerroSchemUi::new();
    ui.open_new_tab();
    wire(&mut ui)?;
    ui.request_save();
    let sheet = dir.join("inv.fsch");
    pump_until(&mut ui, Some(sheet.clone()), |ui| !ui.is_active_dirty())?;
    ui.session
        .execute("sch.wire.add", &json!({ "a": [0, 80], "b": [40, 80] }))
        .map_err(|e| e.to_string())?;
    ui.new_layout();
    draw(&mut ui)?;
    ui.open_new_symbol_tab();
    ui.session
        .execute(
            "sym.pin.add",
            &json!({ "name": "A", "dir": "in", "pos": [0, 0] }),
        )
        .map_err(|e| e.to_string())?;
    Ok((ui, sheet))
}

fn unsaved(ui: &FerroSchemUi) -> usize {
    ui.tab_summaries().iter().filter(|t| t.dirty).count() + ui.unsaved_layouts().len()
}

/// Handle requests as the app does until the quit is settled one way or the other.
fn settle(ui: &mut FerroSchemUi, pick: &dyn Fn(usize) -> Option<PathBuf>) -> Option<QuitAnswer> {
    for n in 0..8 {
        if let Some(answer) = ui.settle_quit(false) {
            return Some(answer);
        }
        if ui.pending_platform_requests().is_empty() {
            return None;
        }
        // A failed save is reported by the app; here only the quit matters.
        let _ = pump_until(ui, pick(n), |ui| {
            ui.pending_platform_requests().is_empty() && !ui.is_saving_any()
        });
        frame(ui, None);
    }
    None
}

#[test]
fn quitting_saves_every_unsaved_document_first() -> Result<(), String> {
    let dir = scratch_dir("quit_save")?;
    let (mut ui, sheet) = three_unsaved(&dir)?;
    let before = fs::read_to_string(&sheet).map_err(|e| e.to_string())?;
    assert_eq!(unsaved(&ui), 3);
    ui.request_quit(QuitReason::User);
    assert_eq!(ui.settle_quit(false), None);
    frame(&mut ui, None);
    assert!(asked(&ui));
    // Enter saves all; the two new ones ask for a file name.
    frame(&mut ui, Some(egui::Key::Enter));
    let answer = settle(&mut ui, &|n| {
        Some(dir.join(["x", "new.fsym", "new.gds"][n.min(2)]))
    });
    let quit = |discard| {
        Some(QuitAnswer {
            reason: QuitReason::User,
            discard,
        })
    };
    assert_eq!(answer, quit(false));
    assert_eq!(unsaved(&ui), 0);
    assert_ne!(
        fs::read_to_string(&sheet).map_err(|e| e.to_string())?,
        before
    );
    assert!(dir.join("new.fsym").is_file() && dir.join("new.gds").is_file());

    // With nothing unsaved there is no question.
    ui.request_quit(QuitReason::User);
    assert_eq!(ui.settle_quit(false), quit(false));
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_cancelled_or_failed_save_keeps_the_app_open_and_the_work_recoverable() -> Result<(), String> {
    let dir = scratch_dir("quit_cancel")?;
    let (mut ui, _) = three_unsaved(&dir)?;
    // Esc on the question, a cancelled file dialog, and a folder that does not exist.
    for (key, pick) in [
        (egui::Key::Escape, None),
        (egui::Key::Enter, None),
        (egui::Key::Enter, Some(dir.join("missing/new.fsym"))),
    ] {
        ui.request_quit(QuitReason::User);
        frame(&mut ui, None);
        assert!(asked(&ui));
        frame(&mut ui, Some(key));
        assert_eq!(settle(&mut ui, &|_| pick.clone()), None);
        assert!(unsaved(&ui) >= 2);
        frame(&mut ui, None);
        assert!(!asked(&ui), "the quit was given up");
        assert_eq!(ui.settle_quit(false), None);
    }

    // Quitting some other way keeps the work; giving it up in the question does not.
    let kept = dir.join("kept");
    let start = || RecoveryJournal::start(&kept).ok_or("no journal");
    start()?.finish(&mut ui);
    let next = start()?;
    assert_eq!(next.orphan_names().len(), unsaved(&ui));
    drop(next);
    let _ = fs::remove_dir_all(&kept);
    let mut journal = start()?;
    let _ = journal.tick(&mut ui, 0.0);
    let _ = journal.tick(&mut ui, 5.0);
    journal.give_up();
    assert_eq!(fs::read_dir(&kept).map_err(|e| e.to_string())?.count(), 0);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
