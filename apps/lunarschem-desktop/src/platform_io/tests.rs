// SPDX-License-Identifier: GPL-3.0-or-later
use std::env;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use super::*;

mod changed_files;
mod layouts;
mod quitting;
mod sources;

struct MockDialogs {
    open: Option<PathBuf>,
    folder: Option<PathBuf>,
    save_as: Option<PathBuf>,
    export_spice: Option<PathBuf>,
    script: Option<PathBuf>,
}

impl FileDialogProvider for MockDialogs {
    fn pick_open_file(&self) -> Option<PathBuf> {
        self.open.clone()
    }

    fn pick_library_folder(&self) -> Option<PathBuf> {
        self.folder.clone()
    }

    fn pick_export_folder(&self, _default_dir: Option<&Path>) -> Option<PathBuf> {
        self.folder.clone()
    }

    fn pick_save_file(&self, _suggested_name: &str, _is_symbol: bool) -> Option<PathBuf> {
        self.save_as.clone()
    }

    fn pick_export_netlist(
        &self,
        _format: NetlistExportFormat,
        _suggested_name: &str,
    ) -> Option<PathBuf> {
        self.export_spice.clone()
    }

    fn pick_save_layout_in(&self, _name: &str, _dir: Option<&Path>) -> Option<PathBuf> {
        self.save_as.clone()
    }

    fn pick_save_hdl(&self, _suggested_name: &str) -> Option<PathBuf> {
        self.save_as.clone()
    }

    fn pick_open_raw(&self) -> Option<PathBuf> {
        None
    }

    fn pick_save_raw(&self, _suggested_name: &str) -> Option<PathBuf> {
        None
    }

    fn pick_save_plot(&self, _suggested_name: &str, _mime: &str) -> Option<PathBuf> {
        None
    }

    fn pick_open_script_file(&self) -> Option<PathBuf> {
        self.script.clone()
    }

    fn pick_open_python_script(&self) -> Option<PathBuf> {
        None
    }
}

#[test]
fn fulfills_open_save_as_direct_save_and_export_spice_without_os_dialogs() -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("lunarschem_platform_io_{nanos}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let sym_path = dir.join("res.sym");
    fs::write(
            &sym_path,
            "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=resistor\nformat=\"@name @pinlist @value\"\ntemplate=\"name=R1 value=1k\"}\nV {}\nS {}\nE {}\nL 4 0 -10 0 10 {}\nB 5 -2.5 -12.5 2.5 -7.5 {name=P dir=inout}\nB 5 -2.5 7.5 2.5 12.5 {name=M dir=inout}\n",
        )
        .map_err(|e| e.to_string())?;

    let open_path = dir.join("input.sch");
    fs::write(
            &open_path,
            "v {xschem version=3.4.8 file_version=1.2}\nG {}\nV {}\nS {}\nE {}\nN 0 -10 40 -10 {lab=VIN}\nN 0 10 40 10 {lab=GND}\nC {res.sym} 0 0 0 0 {name=R1 value=2k}\n",
        )
        .map_err(|e| e.to_string())?;

    let lib_folder = dir.join("extra_pdk");
    fs::create_dir_all(&lib_folder).map_err(|e| e.to_string())?;
    fs::write(
            lib_folder.join("custom_ind.lsym"),
            "(lunarschem_sym (version 1) (prop \"type\" \"inductor\") (prop \"description\" \"Imported folder inductor\") (pin \"P\" (dir inout) (at 0 -10)))\n",
        )
        .map_err(|e| e.to_string())?;

    let save_as_path = dir.join("saved_copy.lsch");
    let spice_path = dir.join("saved_copy.cir");
    let script_path = dir.join("gen_wire.lua");
    fs::write(
        &script_path,
        "lunarschem.add_wire({0, 0}, {40, 0}, { lab = \"LUA_NET\" })\nreturn \"ok\"\n",
    )
    .map_err(|e| e.to_string())?;
    let dialogs = MockDialogs {
        open: Some(open_path.clone()),
        folder: Some(lib_folder.clone()),
        save_as: Some(save_as_path.clone()),
        export_spice: Some(spice_path.clone()),
        script: Some(script_path),
    };

    let mut lib_dirs: Vec<PathBuf> = Vec::new();
    let mut ui = LunarSchemUi::new();
    let mut assistant_host = DesktopAssistantHost::with_secret_store(
        Box::new(lunarschem_assistant::MemorySecretStore::new()),
        || {},
    );
    let sim_host = DesktopSimHost::new(|| {});
    let python_host = DesktopPythonHost::new(|| {});
    assert_eq!(ui.tab_count(), 1);

    // 1. Open via PlatformRequest -> opens in a new tab & autoloads sibling `res.sym`.
    ui.request_open_file();
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );
    assert_eq!(ui.tab_count(), 2);
    assert_eq!(ui.session.document_name.as_deref(), Some("input.sch"));

    // An xschem export goes to a folder of its own and never over an earlier one.
    fs::create_dir(lib_folder.join("input_xschem")).map_err(|e| e.to_string())?;
    ui.request_export_xschem();
    let failed = process_platform_requests(
        &mut ui,
        &mut lib_dirs,
        &dialogs,
        &mut assistant_host,
        &sim_host,
        &python_host,
        None,
    );
    assert_eq!(failed, None);
    assert!(lib_folder.join("input_xschem_2/input.sch").is_file());
    assert_eq!(
        ui.source_path.as_deref(),
        Some(open_path.to_string_lossy().as_ref())
    );
    assert!(!ui.is_active_dirty());

    // 2. Edit -> dirty becomes true; Save As `.lsch` writes native S-expression & clears dirty.
    ui.session
        .execute(
            "sch.wire.add",
            &json!({ "a": [40, -10], "b": [80, -10], "route": "direct" }),
        )
        .map_err(|e| e.to_string())?;
    assert!(ui.is_active_dirty());

    ui.request_save_as();
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );
    assert!(!ui.is_active_dirty());
    assert_eq!(ui.session.document_name.as_deref(), Some("saved_copy.lsch"));
    let saved_native = fs::read_to_string(&save_as_path).map_err(|e| e.to_string())?;
    assert!(saved_native.contains("lunarschem_sch"));

    // 3. Another edit + direct Save -> updates `saved_copy.lsch` directly.
    ui.session
        .execute(
            "sch.wire.add",
            &json!({ "a": [80, -10], "b": [100, -10], "route": "direct" }),
        )
        .map_err(|e| e.to_string())?;
    assert!(ui.is_active_dirty());
    ui.request_save();
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );
    assert!(!ui.is_active_dirty());

    // 4. Export SPICE -> writes netlist containing R1.
    ui.request_export_netlist(NetlistExportFormat::Spice);
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );
    let spice_text = fs::read_to_string(&spice_path).map_err(|e| e.to_string())?;
    assert!(spice_text.contains("R1"), "unexpected SPICE:\n{spice_text}");

    // 5. OpenRecent of an open file switches to it: no second tab, and unsaved
    // edits are kept however the path is spelled. A closed file is read again.
    ui.session
        .execute(
            "sch.wire.add",
            &json!({ "a": [100, -10], "b": [120, -10], "route": "direct" }),
        )
        .map_err(|e| e.to_string())?;
    let edited_tab = ui.active_tab_id();
    let tabs_before_recent = ui.tab_count();
    let other_spelling = dir.join(".").join("saved_copy.lsch");
    for spelling in [&save_as_path, &other_spelling] {
        assert!(ui.switch_tab(0));
        ui.request_open_recent(spelling.to_string_lossy().into_owned());
        assert_eq!(
            process_platform_requests(
                &mut ui,
                &mut lib_dirs,
                &dialogs,
                &mut assistant_host,
                &sim_host,
                &python_host,
                None,
            ),
            None
        );
        assert_eq!(ui.tab_count(), tabs_before_recent);
        assert_eq!(ui.active_tab_id(), edited_tab);
        assert!(ui.is_active_dirty());
    }

    assert!(ui.close_tab(ui.active_tab_index()));
    ui.request_open_recent(save_as_path.to_string_lossy().into_owned());
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );
    assert_eq!(ui.tab_count(), tabs_before_recent);
    assert_eq!(ui.session.document_name.as_deref(), Some("saved_copy.lsch"));
    assert!(!ui.is_active_dirty());

    ui.request_open_recent("/nonexistent/missing_recent.lsch");
    assert!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        )
        .is_some_and(|err| err.contains("missing_recent.lsch"))
    );

    // 6. ImportLibraryFolder discovers new symbol folder into NativeLibraryProvider.
    ui.request_import_library_folder();
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );
    assert_eq!(lib_dirs, vec![lib_folder]);
    let found = ui
        .session
        .execute("lib.search", &json!({ "query": "custom_ind" }))
        .map_err(|e| e.to_string())?;
    assert_eq!(found["items"][0]["id"].as_str(), Some("custom_ind.lsym"));

    // 7. OpenScriptFileDialog loads a `.lua` file into the console and executes it.
    let wires_before = ui
        .session
        .document
        .as_schematic()
        .map_or(0, |s| s.wires.len());
    ui.request_open_script_file();
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );
    assert!(ui.panels.script_console.open);
    assert_eq!(
        ui.session
            .document
            .as_schematic()
            .map_or(0, |s| s.wires.len()),
        wires_before + 1
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// Issue #22: on macOS a file panel opened inside the event handler aborted the app. The
/// deferred provider answers "not yet", parks the request and handles it again once the dialog
/// (run on another thread) has answered.
#[test]
fn a_deferred_dialog_parks_the_request_and_finishes_it_on_a_later_frame() -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("lunarschem_deferred_{nanos}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let open_path = dir.join("later.sch");
    fs::write(
        &open_path,
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nV {}\nS {}\nE {}\nN 0 0 40 0 {lab=A}\n",
    )
    .map_err(|e| e.to_string())?;
    let dialogs = deferred_dialogs::DeferredDialogs::new(
        MockDialogs {
            open: Some(open_path),
            folder: None,
            save_as: None,
            export_spice: None,
            script: None,
        },
        None,
    );
    let mut lib_dirs: Vec<PathBuf> = Vec::new();
    let mut ui = LunarSchemUi::new();
    let mut assistant_host = DesktopAssistantHost::with_secret_store(
        Box::new(lunarschem_assistant::MemorySecretStore::new()),
        || {},
    );
    let sim_host = DesktopSimHost::new(|| {});
    let python_host = DesktopPythonHost::new(|| {});

    ui.request_open_file();
    let mut process = |ui: &mut LunarSchemUi| {
        process_platform_requests(
            ui,
            &mut lib_dirs,
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        )
    };
    assert_eq!(process(&mut ui), None);
    assert_eq!(ui.tab_count(), 1, "nothing opens before the dialog answers");
    for _ in 0..200 {
        if ui.tab_count() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        assert_eq!(process(&mut ui), None);
    }
    assert_eq!(ui.tab_count(), 2);
    assert_eq!(ui.session.document_name.as_deref(), Some("later.sch"));
    // The answer is used once: later frames open nothing more.
    assert_eq!(process(&mut ui), None);
    assert_eq!(ui.tab_count(), 2);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn save_then_close_closes_only_after_the_file_is_written() -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("lunarschem_save_close_{nanos}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let saved = dir.join("kept.lsch");

    let mut ui = LunarSchemUi::new();
    let mut assistant_host = DesktopAssistantHost::with_secret_store(
        Box::new(lunarschem_assistant::MemorySecretStore::new()),
        || {},
    );
    let sim_host = DesktopSimHost::new(|| {});
    let python_host = DesktopPythonHost::new(|| {});
    // Cancelled dialog, then a write into a missing folder, then success.
    for (save_as, tabs, fails) in [
        (None, 2, false),
        (Some(dir.join("missing").join("a.lsch")), 2, true),
        (Some(saved.clone()), 1, false),
    ] {
        if ui.tab_count() == 1 {
            ui.open_new_tab();
            ui.session
                .execute("sch.wire.add", &json!({ "a": [0, 0], "b": [40, 0] }))
                .map_err(|e| e.to_string())?;
        }
        let ctx = egui::Context::default();
        assert!(!ui.request_close_tab(1));
        // Enter answers the question with Save.
        for events in [Vec::new(), vec![enter()]] {
            let input = egui::RawInput {
                events,
                ..egui::RawInput::default()
            };
            let _ = ctx.run(input, |ctx| ui.ui(ctx));
        }
        let dialogs = MockDialogs {
            open: None,
            folder: None,
            save_as,
            export_spice: None,
            script: None,
        };
        let error = process_platform_requests(
            &mut ui,
            &mut Vec::new(),
            &dialogs,
            &mut assistant_host,
            &sim_host,
            &python_host,
            None,
        );
        assert_eq!(error.is_some(), fails, "{error:?}");
        assert_eq!(ui.tab_count(), tabs);
    }
    assert!(saved.is_file());
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_sibling_child_sheet_is_loaded_and_saved_to_its_own_file() -> Result<(), String> {
    // Saving inside a child used to write the child sheet over the parent's file. A library
    // folder added after opening also has a `subcell.sch`: a library comes first in a search, but
    // the edit must still go to the file the sheet was loaded from, not over the library's.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("lunarschem_child_sheet_{nanos}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let top_text =
        "v {xschem version=3.4.8 file_version=1.2}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
    let top = dir.join("top.sch");
    let child = dir.join("subcell.sch");
    fs::write(&top, top_text).map_err(|e| e.to_string())?;
    fs::write(
        &child,
        "v {xschem version=3.4.8 file_version=1.2}\nN 0 0 40 0 {lab=SUB}\n",
    )
    .map_err(|e| e.to_string())?;

    let lib = dir.join("lib");
    fs::create_dir_all(&lib).map_err(|e| e.to_string())?;
    let lib_text = "v {xschem version=3.4.8 file_version=1.2}\nN 0 0 40 0 {lab=LIB}\n";
    fs::write(lib.join("subcell.sch"), lib_text).map_err(|e| e.to_string())?;

    let mut ui = LunarSchemUi::new();
    load_file_into_ui(&mut ui, &top, &[], true)?;
    assert_eq!(
        design_search_dirs(&ui, &top, std::slice::from_ref(&lib)).find("subcell.sch"),
        Some(lib.join("subcell.sch"))
    );
    ui.descend_hierarchy("x1")?;
    ui.session
        .execute("sch.wire.add", &json!({ "a": [0, 60], "b": [40, 60] }))
        .map_err(|e| e.to_string())?;
    assert!(ui.is_active_dirty());

    ui.request_save();
    let dialogs = MockDialogs {
        open: None,
        folder: None,
        save_as: None,
        export_spice: None,
        script: None,
    };
    let error = process_platform_requests(
        &mut ui,
        &mut vec![lib.clone()],
        &dialogs,
        &mut DesktopAssistantHost::with_secret_store(
            Box::new(lunarschem_assistant::MemorySecretStore::new()),
            || {},
        ),
        &DesktopSimHost::new(|| {}),
        &DesktopPythonHost::new(|| {}),
        None,
    );
    assert_eq!(error, None);
    let lib_after = fs::read_to_string(lib.join("subcell.sch")).map_err(|e| e.to_string())?;
    assert_eq!(lib_after, lib_text, "the library's sheet is left alone");
    let top_after = fs::read_to_string(&top).map_err(|e| e.to_string())?;
    let child_after = fs::read_to_string(&child).map_err(|e| e.to_string())?;
    assert!(
        top_after.contains("subcell.sym"),
        "top keeps the top sheet: {top_after}"
    );
    assert!(
        !top_after.contains("lab=SUB"),
        "and not the child: {top_after}"
    );
    assert!(
        child_after.contains("N 0 60 40 60"),
        "child edit in its file: {child_after}"
    );
    assert!(!ui.is_active_dirty());
    ui.ascend_hierarchy()?;
    assert!(!ui.is_active_dirty(), "every sheet is in its file");
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// A fresh folder for one test.
fn scratch_dir(name: &str) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("lunarschem_{name}_{nanos}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Answer every queued request as the desktop app does, with preferences at `prefs`.
fn pump(ui: &mut LunarSchemUi, prefs: &Path) -> Option<String> {
    let dialogs = MockDialogs {
        open: None,
        folder: None,
        save_as: None,
        export_spice: None,
        script: None,
    };
    let mut assistant_host = DesktopAssistantHost::with_secret_store(
        Box::new(lunarschem_assistant::MemorySecretStore::new()),
        || {},
    );
    process_platform_requests_with_env(
        ui,
        &mut Vec::new(),
        &dialogs,
        &mut assistant_host,
        &DesktopSimHost::new(|| {}),
        &DesktopPythonHost::new(|| {}),
        None,
        Some(prefs),
        None,
    )
}

fn wire_count(ui: &mut LunarSchemUi) -> Result<u64, String> {
    ui.session
        .execute("sch.wire.count", &serde_json::Value::Null)
        .map_err(|e| e.to_string())?
        .as_u64()
        .ok_or_else(|| "no wire count".to_owned())
}

#[test]
fn a_saved_file_reopens_with_its_undo_history_until_it_changes_on_disk() -> Result<(), String> {
    let dir = scratch_dir("kept_history")?;
    let prefs = dir.join("config").join("prefs.json");
    let design = dir.join("top.sch");
    fs::write(&design, "v {xschem version=3.4.8 file_version=1.2}\n").map_err(|e| e.to_string())?;
    let open = |prefs: &Path| -> Result<LunarSchemUi, String> {
        let mut ui = LunarSchemUi::new();
        ui.set_history_store_available(true);
        load_file_into_ui(&mut ui, &design, &[], true)?;
        assert_eq!(pump(&mut ui, prefs), None);
        Ok(ui)
    };

    let mut ui = open(&prefs)?;
    for x in [40, 80] {
        ui.session
            .execute("sch.wire.add", &json!({ "a": [0, x], "b": [40, x] }))
            .map_err(|e| e.to_string())?;
    }
    ui.request_save();
    // The save, then the history it hands over.
    assert_eq!(pump(&mut ui, &prefs), None);
    assert_eq!(pump(&mut ui, &prefs), None);
    assert!(!ui.is_active_dirty());

    let mut reopened = open(&prefs)?;
    assert_eq!(wire_count(&mut reopened)?, 2);
    reopened.undo()?;
    reopened.undo()?;
    assert_eq!(wire_count(&mut reopened)?, 0, "undo reaches the last start");

    // Changed outside LunarSchem: the history no longer applies.
    let text = fs::read_to_string(&design).map_err(|e| e.to_string())?;
    fs::write(&design, format!("{text}\n")).map_err(|e| e.to_string())?;
    let changed = open(&prefs)?;
    assert_eq!(changed.session.history().len(), 1);
    assert!(!changed.session.history().can_undo());
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn unsaved_tabs_of_an_app_that_stopped_come_back_but_not_while_it_runs() -> Result<(), String> {
    use super::recovery::RecoveryJournal;
    use lunarschem_ui_egui::RecoveryAnswer;

    let dir = scratch_dir("recovery")?;
    let design = dir.join("amp.sch");
    fs::write(&design, "v {xschem version=3.4.8 file_version=1.2}\n").map_err(|e| e.to_string())?;
    let mut ui = LunarSchemUi::new();
    load_file_into_ui(&mut ui, &design, &[], true)?;
    for x in [40, 80] {
        ui.session
            .execute("sch.wire.add", &json!({ "a": [0, x], "b": [40, x] }))
            .map_err(|e| e.to_string())?;
    }
    let mut running = RecoveryJournal::start(&dir).ok_or("no journal")?;
    assert!(
        running.tick(&mut ui, 0.0).is_some(),
        "waits for changes to settle"
    );
    assert_eq!(running.tick(&mut ui, 10.0), None);

    let other = RecoveryJournal::start(&dir).ok_or("no second journal")?;
    assert!(
        other.orphan_names().is_empty(),
        "the running app keeps its own file"
    );
    drop(other);

    // The app stops without finishing, as in a crash.
    drop(running);
    let mut next = RecoveryJournal::start(&dir).ok_or("no journal after the stop")?;
    assert_eq!(next.orphan_names(), vec!["amp.sch".to_owned()]);
    let mut fresh = LunarSchemUi::new();
    let errors = next.settle_orphans(RecoveryAnswer::Recover, &mut fresh, &[]);
    assert_eq!(errors, Vec::<String>::new());
    assert!(fresh.is_active_dirty(), "recovered work is unsaved");
    assert_eq!(
        fresh.source_path.as_deref(),
        Some(design.to_string_lossy().as_ref())
    );
    assert_eq!(wire_count(&mut fresh)?, 2);
    fresh.undo()?;
    assert_eq!(wire_count(&mut fresh)?, 1, "its history came along");

    // A second stop right after, now with a tab that does not open: neither is lost.
    drop(next);
    let kept = fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|ext| ext == "json"))
        .ok_or("the recovered work is not kept")?;
    let mut record: serde_json::Value =
        serde_json::from_slice(&fs::read(&kept).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    record["tabs"]
        .as_array_mut()
        .ok_or("no tabs")?
        .push(json!({ "title": "bad.lsch", "source_path": null, "text": "(lunarschem_sch" }));
    fs::write(&kept, record.to_string()).map_err(|e| e.to_string())?;
    let mut third = RecoveryJournal::start(&dir).ok_or("no journal")?;
    assert_eq!(third.orphan_names(), ["amp.sch", "bad.lsch"]);
    let mut ui = LunarSchemUi::new();
    let errors = third.settle_orphans(RecoveryAnswer::Recover, &mut ui, &[]);
    assert_eq!(errors.len(), 1, "{errors:?}");
    third.finish(&mut LunarSchemUi::new());
    let mut last = RecoveryJournal::start(&dir).ok_or("no journal")?;
    assert_eq!(last.orphan_names(), ["bad.lsch"]);
    last.settle_orphans(RecoveryAnswer::Discard, &mut ui, &[]);
    assert!(
        RecoveryJournal::start(&dir)
            .ok_or("no journal")?
            .orphan_names()
            .is_empty(),
        "discarded files are gone"
    );
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// The second of two kept versions of a file, and its record, were thrown away.
#[test]
fn two_kept_versions_of_one_file_both_come_back() -> Result<(), String> {
    use super::recovery::RecoveryJournal;
    use lunarschem_ui_egui::RecoveryAnswer;

    let dir = scratch_dir("recover_two")?;
    let (design, source) = (dir.join("amp.sch"), dir.join("counter.v"));
    fs::write(&design, "v {xschem version=3.4.8 file_version=1.2}\n").map_err(|e| e.to_string())?;
    fs::write(&source, "module counter; endmodule\n").map_err(|e| e.to_string())?;
    let start = || RecoveryJournal::start(&dir).ok_or("no journal");
    // Two apps that ran at the same time, with one and with two wires.
    let (one, two) = (start()?, start()?);
    for (mut journal, wires) in [(one, 1), (two, 2)] {
        let mut ui = LunarSchemUi::new();
        open_files(&mut ui, std::slice::from_ref(&source), &[]);
        let file = ui.digital.active_file_mut().ok_or("no source")?;
        file.text.push_str(&format!("// {wires}\n"));
        load_file_into_ui(&mut ui, &design, &[], true)?;
        for n in 0..wires {
            let wire = json!({ "a": [0, n * 40], "b": [40, n * 40] });
            let added = ui.session.execute("sch.wire.add", &wire);
            added.map_err(|e| e.to_string())?;
        }
        journal.finish(&mut ui);
    }
    let mut ui = LunarSchemUi::new();
    let errors = start()?.settle_orphans(RecoveryAnswer::Recover, &mut ui, &[]);
    assert_eq!(errors, Vec::<String>::new());
    let tabs = ui.tab_summaries();
    let tabs: Vec<_> = tabs.iter().filter(|t| t.dirty).collect();
    let paths: Vec<bool> = tabs.iter().map(|t| t.source_path.is_some()).collect();
    assert_eq!(paths, [true, false], "one goes with the file");
    let mut wires = Vec::new();
    for tab in tabs.iter().map(|t| t.index) {
        ui.reveal_tab(tab);
        wires.push(wire_count(&mut ui)?);
    }
    wires.sort_unstable();
    assert_eq!(wires, [1, 2]);
    let sources = ui.unsaved_sources();
    let mut kept: Vec<_> = sources
        .iter()
        .filter_map(|s| s.text.lines().last())
        .collect();
    kept.sort_unstable();
    assert_eq!(kept, ["// 1", "// 2"]);
    assert_eq!(sources.iter().filter(|s| s.disk_path.is_some()).count(), 1);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

fn enter() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn a_child_sheet_uses_the_workspace_symbol_over_a_built_in_of_the_same_name() -> Result<(), String>
{
    // A child sheet placed `nand2.lsym` from its own folder, and the desktop app drew and
    // netlisted the built-in digital gate instead, because a built-in of that name counted
    // as already loaded. The file next to the design wins, as it does on the top sheet.
    let dir = scratch_dir("child_symbol_over_builtin")?;
    let top = dir.join("tb.lsch");
    fs::write(
        &top,
        "(lunarschem_sch\n  (version 1)\n  (instance \"cell.lsym\" (at 0 0) (rot 0) (flip false) (prop \"name\" \"X1\"))\n)\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        dir.join("cell.lsym"),
        "(lunarschem_sym\n  (version 1)\n  (prop \"type\" \"subcircuit\")\n  (prop \"format\" \"@name @pinlist @symname\")\n  (pin \"p\" (dir inout) (at 0 0) (size 5 5))\n)\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        dir.join("cell.lsch"),
        "(lunarschem_sch\n  (version 1)\n  (instance \"nand2.lsym\" (at 0 0) (rot 0) (flip false) (prop \"name\" \"XNAND\"))\n)\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        dir.join("nand2.lsym"),
        "(lunarschem_sym\n  (version 1)\n  (prop \"type\" \"subcircuit\")\n  (prop \"format\" \"@name @pinlist @symname\")\n  (pin \"a\" (dir in) (at -40 -20) (size 5 5))\n  (pin \"b\" (dir in) (at -40 20) (size 5 5))\n  (pin \"y\" (dir out) (at 60 0) (size 5 5))\n  (pin \"vdd\" (dir inout) (at 0 -50) (size 5 5))\n)\n",
    )
    .map_err(|e| e.to_string())?;

    let mut ui = LunarSchemUi::new();
    load_file_into_ui(&mut ui, &top, &[], true)?;
    // Loaded into the design's own library, which comes before the built-ins.
    assert!(
        ui.session.library.contains_symbol("nand2.lsym"),
        "the workspace nand2.lsym is loaded: {:?}",
        ui.session.library.symbol_names()
    );
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// A cell placed in an open testbench was drawn, but its circuit was read only when the testbench
/// was opened again, so the first run failed. A change saved in the cell's own tab never came.
#[test]
fn a_placed_cell_is_simulated_with_its_circuit_as_last_saved() -> Result<(), String> {
    let dir = scratch_dir("placed_cell")?;
    let sheet = |value: &str| {
        format!(
            "(lunarschem_sch\n  (version 1)\n  (instance \"devices/res.sym\" (at 0 0) (rot 0) (flip false) (prop \"name\" \"R1\") (prop \"value\" \"{value}\") (prop \"m\" \"1\"))\n)\n"
        )
    };
    let write = |name: &str, text: &str| -> Result<PathBuf, String> {
        let path = dir.join(name);
        fs::write(&path, text).map_err(|e| e.to_string())?;
        Ok(path)
    };
    write(
        "cell.lsym",
        "(lunarschem_sym\n  (version 1)\n  (prop \"type\" \"subcircuit\")\n  (prop \"format\" \"@name @pinlist @symname\")\n  (pin \"p\" (dir inout) (at 0 0) (size 5 5))\n)\n",
    )?;
    let cell = write("cell.lsch", &sheet("1k"))?;
    let bench = write("tb.lsch", "(lunarschem_sch\n  (version 1)\n)\n")?;

    let mut ui = LunarSchemUi::new();
    load_file_into_ui(&mut ui, &cell, &[], true)?;
    load_file_into_ui(&mut ui, &bench, &[], true)?;
    let mut parts = PartsLoaded::default();
    parts.load_new(&mut ui, &[]);
    let place = json!({ "symbol": "cell.lsym", "pos": [0, 0], "name": "X1" });
    ui.session
        .execute("sch.instance.place", &place)
        .map_err(|e| e.to_string())?;
    parts.load_new(&mut ui, &[]);
    let netlist = |ui: &mut LunarSchemUi| -> Result<String, String> {
        let out = ui.session.execute("netlist.spice", &json!({}));
        Ok(out.map_err(|e| e.to_string())?["spice"].to_string())
    };
    assert!(
        netlist(&mut ui)?.contains(" 1k "),
        "the cell is in the netlist"
    );

    let bench_tab = ui.active_tab_index();
    assert!(ui.switch_tab(bench_tab - 1));
    ui.session
        .execute(
            "sch.prop.set",
            &json!({ "target": { "kind": "instance", "name": "R1" }, "key": "value", "value": "2k" }),
        )
        .map_err(|e| e.to_string())?;
    ui.request_save();
    layouts::pump_until(&mut ui, None, |ui| !ui.is_saving_any())?;
    assert!(ui.switch_tab(bench_tab));
    assert!(
        netlist(&mut ui)?.contains(" 2k "),
        "the saved change is used"
    );
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// Several files picked or dropped together: each opens by what it is, and one that cannot be
/// read is reported without keeping the others from opening.
#[test]
fn files_opened_together_each_get_their_tab() -> Result<(), String> {
    let dir = scratch_dir("open_files")?;
    let wave = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/engine/tests/fixtures/digital/counter.vcd"
    );
    let write = |name: &str, bytes: &[u8]| -> Result<PathBuf, String> {
        let path = dir.join(name);
        fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(path)
    };
    let paths = [
        write("a.vcd", &fs::read(wave).map_err(|e| e.to_string())?)?,
        write("broken.raw", b"nothing")?,
        write("b.vcd", &fs::read(wave).map_err(|e| e.to_string())?)?,
        write("inv.lsch", b"(lunarschem_sch (version 1))\n")?,
        write("counter.v", b"module counter; endmodule\n")?,
    ];
    let mut ui = LunarSchemUi::new();
    open_files(&mut ui, &paths, &[]);
    let names: Vec<&str> = ui.file_tabs().iter().map(|tab| tab.name()).collect();
    assert_eq!(names, ["a.vcd", "b.vcd", "counter.v"]);
    assert_eq!(ui.session.document_name.as_deref(), Some("inv.lsch"));
    assert_eq!(ui.digital.files.len(), 1, "Verilog is not a schematic");
    assert!(ui.last_error().is_some(), "the broken file is reported");
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
