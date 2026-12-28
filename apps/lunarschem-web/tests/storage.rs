// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_web::storage` through the public API.

use lunarschem_assistant::SecretString;
use lunarschem_core::Point;
use lunarschem_render::PalettePreset;
use lunarschem_ui_egui::{
    AppView, LunarSchemUi, NavigationPreset, PanelId, PanelPlacement, PlatformRequest,
    RecentDocEntry, UiThemeId, WireElbowMode,
};
use lunarschem_web::bridge::{WebHosts, handle_web_platform_requests};
use lunarschem_web::file_io::{WebFileIoHost, WebPickedFile};
use lunarschem_web::library_web::WebLibraryHost;
use lunarschem_web::storage::{
    KEY_PREFS, KEY_SYMBOLS, KEY_WORKSPACE, MAX_SAVED_DOCS, MemoryStorageBackend, PersistedTab,
    PersistedWorkspace, STORAGE_SCHEMA_VERSION, WebStorageHost,
};
use serde_json::json;

/// The stored records, and the unsaved layouts of closed pages.
const BOOTSTRAP_ANSWERS: usize = 2;

const CUSTOM_SYM: &str = "\
v {xschem version=3.4.8 file_version=1.2}
G {}
K {type=resistor
format=\"@name @pinlist @value\"
template=\"name=R1 value=1k\"}
V {}
S {}
E {}
L 4 0 -20 0 20 {}
B 5 -2.5 -22.5 2.5 -17.5 {name=P dir=inout}
B 5 -2.5 17.5 2.5 22.5 {name=M dir=inout}
";

const CUSTOM_SCH: &str = "\
v {xschem version=3.4.8 file_version=1.2}
G {}
K {}
V {}
S {}
E {}
N 0 -60 0 -20 {lab=VIN}
N 0 20 0 60 {lab=GND}
C {custom_r.sym} 0 0 0 0 {name=R1 value=4.7k}
";

#[test]
fn round_trips_preferences_tabs_symbols_and_recent_across_simulated_reload() -> Result<(), String> {
    let backend = MemoryStorageBackend::new();
    let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    let mut ui = LunarSchemUi::new();

    storage.request_bootstrap(&ui);
    assert_eq!(
        storage.pump_events(&mut ui, &mut file_host, &mut lib_host),
        BOOTSTRAP_ANSWERS
    );
    assert!(storage.is_bootstrap_complete());

    ui.set_theme(UiThemeId::Gruvbox);
    ui.set_palette(PalettePreset::Paper);
    ui.set_ui_font(lunarschem_ui_egui::UiFontFamily::IbmPlexSans);
    ui.set_code_font(lunarschem_ui_egui::CodeFontFamily::Hack);
    ui.set_ui_font_size(14.5);
    ui.set_code_font_size(15.0);
    ui.show_grid = false;
    ui.show_pins = false;
    ui.navigation.apply_preset(NavigationPreset::ClassicCad);
    ui.navigation.scroll_zooms = false;
    ui.set_show_ai_features(true);
    ui.docs.set_address("http://127.0.0.1:4321/docs/")?;
    ui.component_picker.toggle_favorite("devices/res.sym");
    ui.enable_web_sim();
    if let Some(cfg) = ui.web_sim.as_mut() {
        cfg.mode = lunarschem_ui_egui::WebSimBackendMode::LocalBridge;
        cfg.bridge_url = "http://127.0.0.1:18410".to_owned();
        cfg.bridge_token = "ephemeral-bridge-token".to_owned();
    }
    lib_host.ingest_library_files(
        &mut ui,
        "sky130A".to_owned(),
        // A process design kit is much larger than any other record.
        std::iter::once(WebPickedFile::from_bytes(
            "sky130_fd_pr/nfet.sym",
            CUSTOM_SYM.as_bytes().to_vec(),
            None,
        ))
        .chain((0..10).map(|n| {
            WebPickedFile::from_bytes(
                format!("models/corner{n}.lib"),
                vec![b'*'; 2 * 1024 * 1024],
                None,
            )
        }))
        .collect(),
    )?;

    file_host.ingest_dropped_files(
        &mut ui,
        vec![
            WebPickedFile::from_bytes("amp.sch", CUSTOM_SCH.as_bytes().to_vec(), None),
            WebPickedFile::from_bytes("custom_r.sym", CUSTOM_SYM.as_bytes().to_vec(), None),
        ],
    );
    ui.commit_wire(
        Point::new(0.0, -60.0),
        Point::new(80.0, -60.0),
        WireElbowMode::HorizontalFirst,
    );
    assert!(ui.is_active_dirty());
    assert_eq!(ui.tab_count(), 2);

    storage.flush_now(&mut ui, &file_host, &lib_host);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

    let mut ui2 = LunarSchemUi::new();
    ui2.enable_web_sim();
    let mut file_host2 = WebFileIoHost::new();
    let mut lib_host2 = WebLibraryHost::new();
    let mut storage2 = WebStorageHost::with_backend(Box::new(backend));
    storage2.request_bootstrap(&ui2);
    assert_eq!(
        storage2.pump_events(&mut ui2, &mut file_host2, &mut lib_host2),
        BOOTSTRAP_ANSWERS
    );

    assert_eq!(ui2.theme_id, UiThemeId::Gruvbox);
    assert_eq!(ui2.palette_preset, PalettePreset::Paper);
    assert_eq!(
        ui2.typography.ui_font,
        lunarschem_ui_egui::UiFontFamily::IbmPlexSans
    );
    assert_eq!(
        ui2.typography.code_font,
        lunarschem_ui_egui::CodeFontFamily::Hack
    );
    assert!((ui2.typography.ui_size - 14.5).abs() < 1e-4);
    assert!((ui2.typography.code_size - 15.0).abs() < 1e-4);
    assert!(!ui2.show_grid);
    assert!(!ui2.show_pins);
    assert_eq!(ui2.navigation.preset, NavigationPreset::ClassicCad);
    assert!(!ui2.navigation.scroll_zooms);
    assert!(ui2.show_ai_features);
    assert_eq!(ui2.docs.address(), "http://127.0.0.1:4321/docs");
    assert!(ui2.component_picker.favorites.contains("devices/res.sym"));
    assert_eq!(
        ui2.web_sim.as_ref().map(|c| c.mode),
        Some(lunarschem_ui_egui::WebSimBackendMode::LocalBridge)
    );
    assert_eq!(
        ui2.web_sim.as_ref().map(|c| c.bridge_url.as_str()),
        Some("http://127.0.0.1:18410")
    );
    assert_eq!(
        ui2.web_sim.as_ref().map(|c| c.bridge_token.as_str()),
        Some("")
    );
    assert_eq!(lib_host2.bundle_count(), 1);
    assert_eq!(lib_host2.total_symbol_count(), 1);
    assert_eq!(ui2.tab_count(), 2);
    assert_eq!(ui2.active_tab_index(), 1);
    assert_eq!(ui2.session.document_name.as_deref(), Some("amp.sch"));
    assert!(ui2.is_active_dirty());
    assert_eq!(file_host2.cached_symbol_count(), 1);
    assert!(ui2.session.library.contains_symbol("custom_r.sym"));

    let spice = ui2
        .session
        .execute("netlist.spice", &json!({}))
        .map_err(|e| e.to_string())?;
    assert!(
        spice
            .get("spice")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.contains("R1 VIN GND 4.7k"))
    );
    Ok(())
}

#[test]
fn debounced_autosave_coalesces_rapid_edits_until_interval_elapses() {
    let backend = MemoryStorageBackend::new();
    let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    let mut ui = LunarSchemUi::new();

    storage.request_bootstrap(&ui);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
    assert_eq!(backend.write_count(), 0);

    ui.set_theme(UiThemeId::Solarized);
    assert!(storage.tick(&mut ui, &file_host, &lib_host, 1.0).is_some());
    assert!(storage.has_pending_save());
    assert_eq!(backend.write_count(), 0);

    ui.show_grid = false;
    assert!(storage.tick(&mut ui, &file_host, &lib_host, 1.5).is_some());
    assert_eq!(backend.write_count(), 0);

    assert!(storage.tick(&mut ui, &file_host, &lib_host, 2.0).is_some());
    assert_eq!(backend.write_count(), 0);

    assert!(storage.tick(&mut ui, &file_host, &lib_host, 2.30).is_none());
    assert!(!storage.has_pending_save());
    assert!(backend.write_count() > 0);
    let writes_after_flush = backend.write_count();

    assert!(storage.tick(&mut ui, &file_host, &lib_host, 5.0).is_none());
    assert_eq!(backend.write_count(), writes_after_flush);
}

#[test]
fn open_recent_restores_closed_saved_doc_and_falls_back_to_builtin_samples() {
    let backend = MemoryStorageBackend::new();
    let mut hosts = WebHosts {
        storage: WebStorageHost::with_backend(Box::new(backend)),
        ..WebHosts::new()
    };
    let mut ui = LunarSchemUi::new();

    hosts.storage.request_bootstrap(&ui);
    let _ = hosts
        .storage
        .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

    hosts.file.ingest_dropped_files(
        &mut ui,
        vec![
            WebPickedFile::from_bytes("amp.sch", CUSTOM_SCH.as_bytes().to_vec(), None),
            WebPickedFile::from_bytes("custom_r.sym", CUSTOM_SYM.as_bytes().to_vec(), None),
        ],
    );
    hosts
        .storage
        .flush_now(&mut ui, &hosts.file, &hosts.library);
    let _ = hosts
        .storage
        .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

    assert!(ui.close_tab(1));
    assert_eq!(ui.tab_count(), 1);
    ui.view = AppView::Home;
    ui.request_open_recent("amp.sch");
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(
        hosts
            .storage
            .pump_events(&mut ui, &mut hosts.file, &mut hosts.library),
        1
    );

    assert_eq!(ui.view, AppView::Workspace);
    assert_eq!(ui.tab_count(), 2);
    assert_eq!(ui.session.document_name.as_deref(), Some("amp.sch"));
    assert!(ui.session.library.contains_symbol("custom_r.sym"));
    assert_eq!(ui.last_error(), None);

    assert!(ui.switch_tab(0));
    ui.request_open_recent("amp.sch");
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(ui.tab_count(), 2);
    assert_eq!(ui.session.document_name.as_deref(), Some("amp.sch"));

    ui.request_open_recent("divider.lsch");
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(
        hosts
            .storage
            .pump_events(&mut ui, &mut hosts.file, &mut hosts.library),
        1
    );
    assert_eq!(ui.session.document_name.as_deref(), Some("divider.lsch"));
    assert_eq!(ui.last_error(), None);
}

#[test]
fn corrupt_records_recover_gracefully_without_crashing() {
    let backend = MemoryStorageBackend::new();
    backend.insert_raw(KEY_PREFS, "{ not valid json!!!");
    backend.insert_raw(KEY_SYMBOLS, r#"{"schema_version":999,"symbols":{}}"#);
    backend.insert_raw(
        KEY_WORKSPACE,
        serde_json::to_string(&PersistedWorkspace {
            schema_version: STORAGE_SCHEMA_VERSION,
            active_tab: 1,
            tabs: vec![
                PersistedTab {
                    title: "broken.lsch".to_owned(),
                    source_path: None,
                    format: "native".to_owned(),
                    text: "(((unterminated".to_owned(),
                    dirty: false,
                    unsaved_sheets: Vec::new(),
                    sheets: Vec::new(),
                    in_browser: false,
                    history: None,
                },
                PersistedTab {
                    title: "good.lsch".to_owned(),
                    source_path: Some("good.lsch".to_owned()),
                    format: "native".to_owned(),
                    text: "(lunarschem_sch (version 1))\n".to_owned(),
                    dirty: true,
                    unsaved_sheets: Vec::new(),
                    sheets: Vec::new(),
                    in_browser: false,
                    history: None,
                },
            ],
            recent: vec![RecentDocEntry::new("good.lsch", "good.lsch")],
            saved_doc_ids: Vec::new(),
            sources: Vec::new(),
        })
        .unwrap_or_default(),
    );

    let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    let mut ui = LunarSchemUi::new();

    storage.request_bootstrap(&ui);
    assert_eq!(
        storage.pump_events(&mut ui, &mut file_host, &mut lib_host),
        BOOTSTRAP_ANSWERS
    );

    assert!(storage.is_bootstrap_complete());
    assert_eq!(storage.recovered_corrupt_records(), 3);
    let snap = backend.snapshot();
    assert!(!snap.contains_key(KEY_PREFS));
    assert!(!snap.contains_key(KEY_SYMBOLS));
    assert_eq!(ui.tab_count(), 1);
    assert_eq!(ui.session.document_name.as_deref(), Some("good.lsch"));
    assert!(ui.is_active_dirty());
}

#[test]
fn storage_never_persists_assistant_api_keys() {
    let backend = MemoryStorageBackend::new();
    let mut hosts = WebHosts {
        storage: WebStorageHost::with_backend(Box::new(backend.clone())),
        ..WebHosts::new()
    };
    let mut ui = LunarSchemUi::new();

    hosts.storage.request_bootstrap(&ui);
    let _ = hosts
        .storage
        .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

    let secret = "sk-live-secret-must-never-hit-indexeddb";
    let bridge_secret = "bridge-bearer-token-must-never-hit-indexeddb";
    ui.set_show_ai_features(true);
    ui.save_assistant_api_key(SecretString::new(secret));
    ui.enable_web_sim();
    if let Some(cfg) = ui.web_sim.as_mut() {
        cfg.mode = lunarschem_ui_egui::WebSimBackendMode::LocalBridge;
        cfg.bridge_token = bridge_secret.to_owned();
    }
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert!(ui.assistant.has_api_key());

    hosts
        .storage
        .flush_now(&mut ui, &hosts.file, &hosts.library);
    let _ = hosts
        .storage
        .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

    let persisted = backend.snapshot();
    assert!(persisted.contains_key(KEY_PREFS));
    for (k, v) in &persisted {
        assert!(!k.contains(secret), "secret leaked in key `{k}`");
        assert!(!v.contains(secret), "secret leaked in value for `{k}`");
        assert!(
            !k.contains(bridge_secret),
            "bridge token leaked in key `{k}`"
        );
        assert!(
            !v.contains(bridge_secret),
            "bridge token leaked in value for `{k}`"
        );
    }
}

#[test]
fn startup_restore_does_not_clobber_user_edits_made_before_bootstrap_settles() {
    let backend = MemoryStorageBackend::new();
    backend.insert_raw(
        KEY_WORKSPACE,
        serde_json::to_string(&PersistedWorkspace {
            schema_version: STORAGE_SCHEMA_VERSION,
            active_tab: 0,
            tabs: vec![PersistedTab {
                title: "old_session.lsch".to_owned(),
                source_path: Some("old_session.lsch".to_owned()),
                format: "native".to_owned(),
                text: "(lunarschem_sch (version 1))\n".to_owned(),
                dirty: false,
                unsaved_sheets: Vec::new(),
                sheets: Vec::new(),
                in_browser: false,
                history: None,
            }],
            recent: Vec::new(),
            saved_doc_ids: Vec::new(),
            sources: Vec::new(),
        })
        .unwrap_or_default(),
    );

    let mut storage = WebStorageHost::with_backend(Box::new(backend));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    let mut ui = LunarSchemUi::new();
    storage.request_bootstrap(&ui);

    ui.open_new_tab();
    assert_eq!(ui.tab_count(), 2);

    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
    assert_eq!(ui.tab_count(), 2);
    assert_eq!(ui.session.document_name.as_deref(), Some("Untitled.lsch"));
}

#[test]
fn saved_doc_index_evicts_oldest_entries_beyond_cap() {
    let backend = MemoryStorageBackend::new();
    let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    let mut ui = LunarSchemUi::new();
    storage.request_bootstrap(&ui);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

    for i in 0..(MAX_SAVED_DOCS + 4) {
        let name = format!("sheet_{i}.lsch");
        let _ = ui.load_document_text(&name, "(lunarschem_sch (version 1))\n");
        storage.flush_now(&mut ui, &file_host, &lib_host);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
    }

    let snap = backend.snapshot();
    let doc_keys = snap.keys().filter(|k| k.starts_with("doc:")).count();
    assert!(
        doc_keys <= MAX_SAVED_DOCS,
        "expected <= {MAX_SAVED_DOCS} stored docs, found {doc_keys}"
    );
}

/// A host that has loaded what `backend` holds, as after a reload.
fn booted_from(backend: &MemoryStorageBackend) -> (WebStorageHost, LunarSchemUi) {
    let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    let mut ui = LunarSchemUi::new();
    storage.request_bootstrap(&ui);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
    (storage, ui)
}

#[test]
fn auto_save_inside_a_subcircuit_keeps_the_top_sheet_under_its_own_name() -> Result<(), String> {
    // Auto-save used to store the child sheet shown under the parent's path.
    let backend = MemoryStorageBackend::new();
    let (mut storage, mut ui) = booted_from(&backend);
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    let top = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
    ui.open_document("top.sch", top, Some("top.sch".to_owned()))?;
    ui.register_schematic_text(
        "subcell.sch",
        "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=SUB}\n",
    )?;
    ui.descend_hierarchy("x1")?;
    ui.commit_wire(
        Point::new(0.0, 200.0),
        Point::new(40.0, 200.0),
        WireElbowMode::HorizontalFirst,
    );
    storage.flush_now(&mut ui, &file_host, &lib_host);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

    let (_, mut reloaded) = booted_from(&backend);
    let restored = reloaded
        .tab_summaries()
        .into_iter()
        .find(|t| t.source_path.as_deref() == Some("top.sch"))
        .ok_or("the tab of top.sch was not restored")?;
    assert_eq!(restored.title, "top.sch");
    let text = reloaded.export_tab_text(restored.id, "xschem")?;
    assert!(text.contains("subcell.sym"), "the top sheet: {text}");
    assert!(!text.contains("lab=SUB"), "not the child sheet: {text}");
    Ok(())
}

#[test]
fn edits_in_a_subcircuit_not_saved_yet_survive_a_reload() -> Result<(), String> {
    // Auto-save used to keep only the top sheet, so a reload lost the edits
    // of a child sheet that had not been saved to its own file.
    for go_back_up in [false, true] {
        let backend = MemoryStorageBackend::new();
        let (mut storage, mut ui) = booted_from(&backend);
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        let top = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
        ui.open_document("top.sch", top, Some("top.sch".to_owned()))?;
        ui.register_schematic_text(
            "subcell.sch",
            "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=SUB}\n",
        )?;
        ui.descend_hierarchy("x1")?;
        ui.commit_wire(
            Point::new(0.0, 200.0),
            Point::new(40.0, 200.0),
            WireElbowMode::HorizontalFirst,
        );
        if go_back_up {
            ui.ascend_hierarchy()?;
        }
        storage.flush_now(&mut ui, &file_host, &lib_host);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

        let (_, mut reloaded) = booted_from(&backend);
        let tab = reloaded
            .tab_summaries()
            .into_iter()
            .find(|t| t.source_path.as_deref() == Some("top.sch"))
            .ok_or("the tab of top.sch was not restored")?;
        assert!(tab.dirty, "the child edits are still in no file");
        let sheets = reloaded.unsaved_sheets(tab.id)?;
        let [sheet] = sheets.as_slice() else {
            return Err(format!("one unsaved sheet expected, got {sheets:?}"));
        };
        assert_eq!(sheet.name, "subcell.sch");
        assert!(
            sheet.text.contains("lab=SUB"),
            "the child sheet: {}",
            sheet.text
        );
        assert_eq!(
            sheet.text.matches("\nN ").count(),
            2,
            "the new wire is kept (up again: {go_back_up}): {}",
            sheet.text
        );
        let top_text = reloaded.export_tab_text(tab.id, "xschem")?;
        assert!(
            !top_text.contains("lab=SUB"),
            "the top sheet stays the top: {top_text}"
        );
    }
    Ok(())
}

/// A Verilog file with edits in no file comes back as unsaved, and goes once it is saved.
#[test]
fn an_unsaved_source_survives_a_reload_until_it_is_saved() -> Result<(), String> {
    let backend = MemoryStorageBackend::new();
    let (mut storage, mut ui) = booted_from(&backend);
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    ui.new_hdl_file();
    storage.flush_now(&mut ui, &file_host, &lib_host);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

    let (mut storage, mut again) = booted_from(&backend);
    let kept = again.unsaved_sources();
    let [source] = kept.as_slice() else {
        return Err(format!("one unsaved source expected, got {kept:?}"));
    };
    assert!(source.text.contains("module testbench"), "{}", source.text);

    again.request_save();
    let (save_id, tab_id) = again
        .drain_platform_requests()
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::SaveSource {
                save_id, tab_id, ..
            } => Some((save_id, tab_id)),
            _ => None,
        })
        .ok_or("saving asked nothing of the host")?;
    again.finish_source_download(tab_id, save_id, "testbench.v");
    storage.flush_now(&mut again, &file_host, &lib_host);
    let _ = storage.pump_events(&mut again, &mut file_host, &mut lib_host);
    assert!(booted_from(&backend).1.unsaved_sources().is_empty());
    Ok(())
}

#[test]
fn undo_survives_a_reload_unless_keeping_history_is_off() -> Result<(), String> {
    for keep in [true, false] {
        let backend = MemoryStorageBackend::new();
        let (mut storage, mut ui) = booted_from(&backend);
        let mut file_host = WebFileIoHost::new();
        let mut lib_host = WebLibraryHost::new();
        ui.keep_history = keep;
        ui.open_document(
            "top.sch",
            "v {xschem version=3.4.8}\n",
            Some("top.sch".to_owned()),
        )?;
        for y in [0.0, 40.0] {
            ui.commit_wire(
                Point::new(0.0, y),
                Point::new(40.0, y),
                WireElbowMode::HorizontalFirst,
            );
        }
        storage.flush_now(&mut ui, &file_host, &lib_host);
        let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

        let (_, mut reloaded) = booted_from(&backend);
        let tab = reloaded
            .tab_summaries()
            .into_iter()
            .find(|t| t.source_path.as_deref() == Some("top.sch"))
            .ok_or("the tab of top.sch was not restored")?;
        // Already shown when it is the only tab.
        let _ = reloaded.switch_tab(tab.index);
        assert_eq!(reloaded.active_tab_id(), tab.id);
        assert!(tab.dirty);
        assert_eq!(
            reloaded.session.history().can_undo(),
            keep,
            "undo after the reload (keeping history: {keep})"
        );
    }
    Ok(())
}

#[test]
fn a_tab_stored_before_sheets_were_kept_still_loads() -> Result<(), String> {
    let old =
        r#"{"title":"a.sch","source_path":null,"format":"xschem","text":"v {}","dirty":true}"#;
    let tab: PersistedTab = serde_json::from_str(old).map_err(|e| e.to_string())?;
    assert!(tab.unsaved_sheets.is_empty());
    let back = serde_json::to_string(&tab).map_err(|e| e.to_string())?;
    assert!(
        !back.contains("unsaved_sheets"),
        "an empty list is not written: {back}"
    );
    Ok(())
}

#[test]
fn the_panel_layout_survives_a_simulated_reload() -> Result<(), String> {
    let backend = MemoryStorageBackend::new();
    let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    let mut ui = LunarSchemUi::new();
    storage.request_bootstrap(&ui);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

    ui.set_panel_placement(PanelId::Erc, PanelPlacement::DockBottom);
    ui.open_panel(PanelId::Erc);
    ui.set_panel_placement(PanelId::FindReplace, PanelPlacement::Floating);
    ui.open_panel(PanelId::FindReplace);
    ui.panels.get_mut(PanelId::FindReplace).floating_pos = Some(egui::Pos2::new(200.0, 150.0));
    ui.set_panel_placement(PanelId::Waveforms, PanelPlacement::DockRight);
    ui.open_panel(PanelId::Waveforms);
    storage.flush_now(&mut ui, &file_host, &lib_host);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

    let (_, reloaded) = booted_from(&backend);
    assert_eq!(reloaded.saved_layout(), ui.saved_layout());
    assert_eq!(
        reloaded.panels.get(PanelId::Erc).placement,
        PanelPlacement::DockBottom
    );
    assert!(reloaded.panels.get(PanelId::Erc).open);
    assert_eq!(
        reloaded.panels.get(PanelId::FindReplace).floating_pos,
        Some(egui::Pos2::new(200.0, 150.0))
    );
    Ok(())
}

#[test]
fn a_damaged_layout_keeps_the_other_preferences_and_a_damaged_preference_keeps_the_layout() {
    let backend = MemoryStorageBackend::new();
    backend.insert_raw(
        KEY_PREFS,
        json!({
            "schema_version": 1,
            "theme": "gruvbox",
            "ui_font_size": 14.5,
            "layout": "garbage"
        })
        .to_string(),
    );
    let (_, ui) = booted_from(&backend);
    assert_eq!(ui.theme_id, UiThemeId::Gruvbox);
    assert!((ui.typography.ui_size - 14.5).abs() < 1e-4);
    // A fresh start then opens with the Clean startup layout.
    let mut fresh = LunarSchemUi::new();
    fresh.apply_startup_layout();
    assert_eq!(ui.saved_layout(), fresh.saved_layout());

    let backend = MemoryStorageBackend::new();
    backend.insert_raw(
        KEY_PREFS,
        json!({
            "schema_version": 1,
            "theme": 5,
            "ui_font_size": "big",
            "layout": { "version": 1,
                "panels": [{ "panel": "erc", "open": true, "placement": "right" }] }
        })
        .to_string(),
    );
    let (_, ui) = booted_from(&backend);
    assert!(ui.panels.get(PanelId::Erc).open);
    assert_eq!(
        ui.panels.get(PanelId::Erc).placement,
        PanelPlacement::DockRight
    );
}

#[test]
fn the_api_key_stays_out_of_storage_with_the_assistant_open_in_the_layout() {
    let backend = MemoryStorageBackend::new();
    let mut hosts = WebHosts {
        storage: WebStorageHost::with_backend(Box::new(backend.clone())),
        ..WebHosts::new()
    };
    let mut ui = LunarSchemUi::new();
    hosts.storage.request_bootstrap(&ui);
    let _ = hosts
        .storage
        .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

    let secret = "sk-open-assistant-secret-must-not-reach-storage";
    ui.set_show_ai_features(true);
    ui.set_panel_placement(PanelId::Assistant, PanelPlacement::DockLeft);
    ui.open_panel(PanelId::Assistant);
    ui.save_assistant_api_key(SecretString::new(secret));
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert!(ui.panels.assistant.open);

    hosts
        .storage
        .flush_now(&mut ui, &hosts.file, &hosts.library);
    let _ = hosts
        .storage
        .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

    let persisted = backend.snapshot();
    assert!(
        persisted
            .get(KEY_PREFS)
            .is_some_and(|v| v.contains("\"layout\""))
    );
    for (k, v) in &persisted {
        assert!(!k.contains(secret), "secret leaked in key `{k}`");
        assert!(!v.contains(secret), "secret leaked in value for `{k}`");
    }
}

#[test]
fn flush_pending_writes_a_waiting_change_at_once_and_writes_nothing_when_nothing_changed() {
    let backend = MemoryStorageBackend::new();
    let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    let mut ui = LunarSchemUi::new();

    storage.flush_pending(&mut ui, &file_host, &lib_host);
    assert_eq!(
        backend.write_count(),
        0,
        "nothing before the startup load settles"
    );

    storage.request_bootstrap(&ui);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
    storage.flush_pending(&mut ui, &file_host, &lib_host);
    assert_eq!(backend.write_count(), 0, "nothing changed");

    ui.set_theme(UiThemeId::Solarized);
    assert!(storage.tick(&mut ui, &file_host, &lib_host, 1.0).is_some());
    assert_eq!(backend.write_count(), 0, "still waiting for the debounce");
    storage.flush_pending(&mut ui, &file_host, &lib_host);
    assert!(!storage.has_pending_save());
    assert!(backend.write_count() > 0, "written without waiting");

    let writes = backend.write_count();
    storage.flush_pending(&mut ui, &file_host, &lib_host);
    assert_eq!(
        backend.write_count(),
        writes,
        "nothing pending, nothing written"
    );
}

#[test]
fn a_preferences_record_full_of_unknown_keys_loads_quickly_and_keeps_its_values() {
    let mut record = serde_json::Map::new();
    record.insert("schema_version".to_owned(), json!(1));
    record.insert("theme".to_owned(), json!("gruvbox"));
    record.insert("ui_font_size".to_owned(), json!(14.5));
    for i in 0..20_000 {
        record.insert(format!("unknown_key_{i}"), json!(i));
    }
    let backend = MemoryStorageBackend::new();
    backend.insert_raw(KEY_PREFS, serde_json::Value::Object(record).to_string());

    let started = std::time::Instant::now();
    let (_, ui) = booted_from(&backend);
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(5), "took {took:?}");
    assert_eq!(ui.theme_id, UiThemeId::Gruvbox);
    assert!((ui.typography.ui_size - 14.5).abs() < 1e-4);
}

/// Hand the UI's chat requests to `storage` and let browser storage answer.
fn run_chat_requests(storage: &mut WebStorageHost, ui: &mut LunarSchemUi) {
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    for request in ui.drain_platform_requests() {
        if let lunarschem_ui_egui::PlatformRequest::ChatStore(req) = request {
            storage.handle_chat_request(ui, req);
        }
    }
    // The index, then the chats it names, then the waiting requests.
    for _ in 0..4 {
        let _ = storage.pump_events(ui, &mut file_host, &mut lib_host);
    }
}

#[test]
fn a_saved_chat_is_one_record_and_survives_a_reload() -> Result<(), String> {
    use lunarschem_assistant::ChatMessage;
    use lunarschem_assistant::chats::{
        ChatKind, ChatLine, ChatLoadPurpose, ChatPlace, ChatStoreRequest, ChatSummary,
    };
    use lunarschem_web::chats_web::{KEY_CHAT_INDEX, chat_storage_key};

    let backend = MemoryStorageBackend::new();
    let (mut storage, mut ui) = booted_from(&backend);
    ui.set_show_ai_features(true);
    let id = "1765000000-0001";
    let summary = ChatSummary {
        id: id.to_owned(),
        title: "Explain this circuit".to_owned(),
        created: 1_765_000_000,
        updated: 1_765_000_000,
        provider_id: "endpoint.1".to_owned(),
        provider_name: "My endpoint".to_owned(),
        model: "small-model".to_owned(),
        kind: ChatKind::BuiltIn,
        messages: 0,
    };
    let lines = vec![
        ChatLine::Message {
            at: 1_765_000_000,
            message: ChatMessage::user("Explain this circuit"),
        },
        ChatLine::Message {
            at: 1_765_000_000,
            message: ChatMessage::assistant("An RC low-pass filter.", Vec::new()),
        },
    ];
    storage.handle_chat_request(
        &mut ui,
        ChatStoreRequest::Append {
            place: ChatPlace::UserData,
            summary,
            lines,
        },
    );
    run_chat_requests(&mut storage, &mut ui);
    let stored = backend.snapshot();
    assert!(stored.contains_key(KEY_CHAT_INDEX));
    assert!(
        stored
            .get(&chat_storage_key(id))
            .is_some_and(|text| text.lines().count() == 3)
    );

    // A reload reads the records back: History lists the chat and Open restores it.
    let (mut storage, mut ui) = booted_from(&backend);
    ui.set_show_ai_features(true);
    ui.toggle_chat_history();
    run_chat_requests(&mut storage, &mut ui);
    let listed = ui.assistant.history.list.clone().unwrap_or_default();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed.first().map(|c| c.title.as_str()),
        Some("Explain this circuit")
    );
    ui.request_saved_chat(id, ChatLoadPurpose::Open);
    run_chat_requests(&mut storage, &mut ui);
    assert_eq!(ui.assistant.session.messages().len(), 2);

    ui.delete_saved_chat(id);
    run_chat_requests(&mut storage, &mut ui);
    assert!(!backend.snapshot().contains_key(&chat_storage_key(id)));
    Ok(())
}

#[test]
fn fresh_web_boot_starts_on_home_with_blank_tab_and_honors_startup_view_pref() {
    use lunarschem_ui_egui::StartupView;
    use lunarschem_web::storage::PersistedPreferences;

    let backend = MemoryStorageBackend::new();
    let mut storage = WebStorageHost::with_backend(Box::new(backend.clone()));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = WebLibraryHost::new();
    let mut ui = LunarSchemUi::new_on_home();
    storage.request_bootstrap(&ui);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
    assert_eq!(ui.view, AppView::Home);
    assert!(ui.is_active_blank());
    assert!(ui.recent_docs.is_empty());

    let mut prefs = PersistedPreferences::default();
    prefs.startup_layout.view = StartupView::BlankCanvas;
    if let Ok(raw) = serde_json::to_string(&prefs) {
        backend.insert_raw(KEY_PREFS, raw);
    }
    let mut storage2 = WebStorageHost::with_backend(Box::new(backend));
    let mut ui2 = LunarSchemUi::new_on_home();
    storage2.request_bootstrap(&ui2);
    let _ = storage2.pump_events(&mut ui2, &mut file_host, &mut lib_host);
    assert_eq!(ui2.view, AppView::Workspace);
    assert!(ui2.is_active_blank());
}

/// A record above the limit for reading was removed at the next start, with all that was open.
#[test]
fn large_designs_survive_a_reload_and_what_has_no_room_is_named() -> Result<(), String> {
    let backend = MemoryStorageBackend::new();
    let (mut storage, mut ui) = booted_from(&backend);
    // Each takes 15 MiB of the 62 there are.
    let sheet = lunarschem_core::Schematic {
        comment: "'\n".repeat(5 * 1024 * 1024),
        ..Default::default()
    };
    let sheet = lunarschem_format::write_schematic(&sheet);
    let names = ["a.sch", "b.sch", "c.sch", "d.sch", "e.sch"];
    let edit = |ui: &mut LunarSchemUi| {
        let params = json!({ "a": [0, 0], "b": [40, 0] });
        let result = ui.session.execute("sch.wire.add", &params);
        result.map(|_| ()).map_err(|e| e.to_string())
    };
    for name in names {
        ui.open_document(name, &sheet, Some(name.to_owned()))?;
    }
    edit(&mut ui)?;
    storage.flush_now(&mut ui, &WebFileIoHost::new(), &WebLibraryHost::new());
    assert!(storage.left_out().is_empty(), "only unsaved work is named");

    let (mut storage, mut ui) = booted_from(&backend);
    assert_eq!(storage.recovered_corrupt_records(), 0);
    let tabs = ui.tab_summaries();
    let last = tabs.iter().find(|tab| tab.file_title == "e.sch");
    assert!(last.is_some_and(|tab| tab.dirty), "{tabs:?}");

    let missing = names.iter().find(|name| ui.find_open_path(name).is_none());
    let missing = missing.ok_or("all fit")?;
    ui.open_document(missing, &sheet, Some((*missing).to_owned()))?;
    for index in 0..ui.tab_count() {
        ui.switch_tab(index);
        edit(&mut ui)?;
    }
    storage.flush_now(&mut ui, &WebFileIoHost::new(), &WebLibraryHost::new());
    assert_eq!(storage.left_out().len(), 1);
    Ok(())
}
