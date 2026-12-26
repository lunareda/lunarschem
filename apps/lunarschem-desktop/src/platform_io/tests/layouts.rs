// SPDX-License-Identifier: GPL-3.0-or-later
//! Layouts in the desktop app: Save As through a dialog that answers later, and unsaved ones after
//! the app stopped.

use lunarschem_ui_egui::RecoveryAnswer;

use super::super::recovery::RecoveryJournal;
use super::*;

/// Handle requests as the app does, frame by frame, until `done`.
pub(super) fn pump_until(
    ui: &mut LunarSchemUi,
    save_as: Option<PathBuf>,
    done: impl Fn(&LunarSchemUi) -> bool,
) -> Result<(), String> {
    let dialogs = deferred_dialogs::DeferredDialogs::new(
        MockDialogs {
            open: None,
            folder: None,
            save_as,
            export_spice: None,
            script: None,
        },
        None,
    );
    let mut assistant_host = DesktopAssistantHost::with_secret_store(
        Box::new(lunarschem_assistant::MemorySecretStore::new()),
        || {},
    );
    let (sim_host, python_host) = (DesktopSimHost::new(|| {}), DesktopPythonHost::new(|| {}));
    for _ in 0..200 {
        let failed = process_platform_requests(
            ui,
            &mut Vec::new(),
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        );
        if let Some(e) = failed {
            return Err(e);
        }
        if done(ui) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Err("nothing happened".to_owned())
}

/// Draw a box in the layout in front and let its tab take it.
pub(super) fn draw(ui: &mut LunarSchemUi) -> Result<(), String> {
    ui.session
        .execute(
            "layout.shape.add",
            &json!({ "layer": "68/20", "rect": [0, 0, 1, 2] }),
        )
        .map_err(|e| e.to_string())?;
    let _ = egui::Context::default().run(egui::RawInput::default(), |ctx| ui.ui(ctx));
    Ok(())
}

fn shapes(ui: &LunarSchemUi) -> Option<usize> {
    let editor = &ui.session.loaded_layout()?.editor;
    Some(editor.open_cell()?.shapes.len())
}

/// The first answer of a dialog is "not yet", which used to count as Cancel: the file was written,
/// but its tab stayed unsaved and without a name.
#[test]
fn save_as_marks_a_schematic_and_a_layout_as_saved() -> Result<(), String> {
    let dir = scratch_dir("save_as")?;
    let mut ui = LunarSchemUi::new();
    ui.open_new_tab();
    ui.session
        .execute("sch.wire.add", &json!({ "a": [0, 0], "b": [40, 0] }))
        .map_err(|e| e.to_string())?;
    assert!(ui.is_active_dirty());
    ui.request_save();
    let sheet = dir.join("inv.lsch");
    pump_until(&mut ui, Some(sheet.clone()), |ui| !ui.is_active_dirty())?;
    assert!(sheet.is_file());

    ui.new_layout();
    draw(&mut ui)?;
    assert_eq!(ui.unsaved_layouts().len(), 1);
    ui.request_save();
    let file = dir.join("inv.gds.gz");
    let saved = |ui: &LunarSchemUi| ui.unsaved_layouts().is_empty();
    pump_until(&mut ui, Some(file.clone()), saved)?;
    assert_eq!(ui.active_file_tab().map(|t| t.name()), Some("inv.gds.gz"));

    // The next save needs no dialog, and what is there opens as it was drawn.
    draw(&mut ui)?;
    ui.request_save();
    pump_until(&mut ui, None, saved)?;
    let mut fresh = LunarSchemUi::new();
    fresh.set_layout_tool_host(Some(Arc::new(lunarschem_engine::native_tool_host())));
    fresh.open_layout_path(&file.to_string_lossy());
    assert_eq!(shapes(&fresh), Some(2));
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn unsaved_layouts_of_an_app_that_stopped_come_back() -> Result<(), String> {
    let dir = scratch_dir("recover_layout")?;
    let start = || RecoveryJournal::start(&dir).ok_or("no journal");
    let copies = || -> usize {
        fs::read_dir(&dir).map_or(0, |files| {
            files
                .flatten()
                .filter(|f| f.path().extension().is_some_and(|ext| ext == "gds"))
                .count()
        })
    };
    let mut ui = LunarSchemUi::new();
    ui.new_layout();
    draw(&mut ui)?;
    let mut journal = start()?;
    assert!(journal.tick(&mut ui, 0.0).is_some(), "waits a little");
    // Something is in the way of the copy at first: it is tried again without another edit.
    let lock = fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten();
    let lock = lock.map(|f| f.path()).next().ok_or("no lock")?;
    let stem = lock.file_stem().unwrap_or_default().to_string_lossy();
    let tab = ui.unsaved_layouts().first().map_or(0, |l| l.tab_id);
    let blocked = dir.join(format!("{stem}-layout-{tab}.gds"));
    fs::create_dir(&blocked).map_err(|e| e.to_string())?;
    let wait = journal.tick(&mut ui, 5.0).ok_or("not tried again")?;
    assert!(journal.take_failure().is_some());
    fs::remove_dir(&blocked).map_err(|e| e.to_string())?;
    assert_eq!(journal.tick(&mut ui, 5.0 + wait), None);
    assert_eq!(copies(), 1);
    // A large chip is not written again for every change, but the last one is not forgotten.
    draw(&mut ui)?;
    assert!(journal.tick(&mut ui, 16.0).is_some());
    let wait = journal.tick(&mut ui, 19.0).ok_or("the change is due")?;
    assert_eq!(journal.tick(&mut ui, 19.0 + wait), None);
    drop(journal);

    let mut journal = start()?;
    assert_eq!(journal.orphan_names(), ["rc_lowpass"]);
    let mut fresh = LunarSchemUi::new();
    let errors = journal.settle_orphans(RecoveryAnswer::Recover, &mut fresh, &[]);
    assert_eq!(errors, Vec::<String>::new());
    assert_eq!(shapes(&fresh), Some(2));
    assert_eq!(fresh.unsaved_layouts().len(), 1, "it is still in no file");
    assert_eq!(copies(), 1, "the new app's copy replaces the old one");

    // Work on it is kept from here on, too.
    draw(&mut fresh)?;
    assert!(journal.tick(&mut fresh, 100.0).is_some());
    assert_eq!(journal.tick(&mut fresh, 105.0), None);
    drop(journal);
    let mut journal = start()?;
    let mut last = LunarSchemUi::new();
    journal.settle_orphans(RecoveryAnswer::Recover, &mut last, &[]);
    assert_eq!(shapes(&last), Some(3));

    // Discarded for good.
    drop(journal);
    let mut journal = start()?;
    journal.settle_orphans(RecoveryAnswer::Discard, &mut last, &[]);
    assert_eq!(copies(), 0);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// Another program writes the file while the layout is open, or while its unsaved work waits to be
/// recovered: Save asks before it replaces that.
#[test]
fn a_file_that_another_program_changed_is_not_replaced_unasked() -> Result<(), String> {
    let dir = scratch_dir("changed_layout")?;
    let host = || Some(Arc::new(lunarschem_engine::native_tool_host()) as Arc<_>);
    let file = dir.join("inv.gds");
    let mut ui = LunarSchemUi::new();
    ui.set_layout_tool_host(host());
    ui.new_layout();
    draw(&mut ui)?;
    ui.request_save();
    let saved = |ui: &LunarSchemUi| ui.unsaved_layouts().is_empty();
    pump_until(&mut ui, Some(file.clone()), saved)?;
    draw(&mut ui)?;
    let mut journal = RecoveryJournal::start(&dir.join("kept")).ok_or("no journal")?;
    journal.finish(&mut ui);

    let other = b"what the other program wrote";
    fs::write(&file, other).map_err(|e| e.to_string())?;
    let mut again = LunarSchemUi::new();
    again.set_layout_tool_host(host());
    let mut next = RecoveryJournal::start(&dir.join("kept")).ok_or("no journal")?;
    let errors = next.settle_orphans(RecoveryAnswer::Recover, &mut again, &[]);
    assert_eq!(errors, Vec::<String>::new());

    for (n, ui) in [&mut ui, &mut again].into_iter().enumerate() {
        let ctx = egui::Context::default();
        let frame = |ui: &mut LunarSchemUi, events| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| ui.ui(ctx));
        };
        ui.request_save();
        pump_until(ui, None, |_| true)?;
        frame(ui, Vec::new());
        let controls = &ui.last_layout.registered_controls;
        assert!(controls.contains("modal.replace_file.replace"), "{n}");
        // Enter picks another file.
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(ui, vec![enter]);
        let elsewhere = dir.join(format!("inv-{n}.gds"));
        pump_until(ui, Some(elsewhere.clone()), saved)?;
        assert!(elsewhere.is_file());
        assert_eq!(fs::read(&file).map_err(|e| e.to_string())?, other);
    }
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
