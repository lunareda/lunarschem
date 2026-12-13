// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_web::pwa` through the public API.

use ferroschem_core::Point;
use ferroschem_ui_egui::{
    FerroSchemUi, HostRuntimeKind, PersistenceStatus, UiThemeId, WebSimBackendMode, WireElbowMode,
};
use ferroschem_web::file_io::WebFileIoHost;
use ferroschem_web::pwa::{
    BeforeUnloadGuard, derive_persistence_status, derive_web_environment_status, has_any_dirty_tab,
    should_warn_before_unload,
};
use ferroschem_web::sim_web::WebSimHost;
use ferroschem_web::storage::{AUTO_SAVE_DEBOUNCE_SECS, MemoryStorageBackend, WebStorageHost};

#[test]
fn clean_workspace_and_settled_storage_do_not_warn() {
    let ui = FerroSchemUi::new();
    let storage = WebStorageHost::with_backend(Box::new(MemoryStorageBackend::new()));

    assert!(!has_any_dirty_tab(&ui));
    assert!(!should_warn_before_unload(&ui, &storage));
}

#[test]
fn editing_active_tab_enables_dirty_warning() {
    let mut ui = FerroSchemUi::new();
    let storage = WebStorageHost::with_backend(Box::new(MemoryStorageBackend::new()));

    ui.commit_wire(
        Point::new(0.0, 0.0),
        Point::new(40.0, 0.0),
        WireElbowMode::HorizontalFirst,
    );

    assert!(has_any_dirty_tab(&ui));
    assert!(should_warn_before_unload(&ui, &storage));
}

#[test]
fn background_dirty_tab_keeps_warning_enabled_when_switching_to_clean_tab() {
    let mut ui = FerroSchemUi::new();
    let storage = WebStorageHost::with_backend(Box::new(MemoryStorageBackend::new()));

    ui.commit_wire(
        Point::new(0.0, 0.0),
        Point::new(40.0, 0.0),
        WireElbowMode::HorizontalFirst,
    );
    assert!(ui.is_active_dirty());

    let _second_tab_id = ui.open_new_tab();
    assert!(!ui.is_active_dirty());
    assert!(has_any_dirty_tab(&ui));
    assert!(should_warn_before_unload(&ui, &storage));
}

#[test]
fn pending_autosave_warns_until_debounced_flush_completes() {
    let backend = MemoryStorageBackend::new();
    let mut storage = WebStorageHost::with_backend(Box::new(backend));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = ferroschem_web::library_web::WebLibraryHost::new();
    let mut ui = FerroSchemUi::new();

    storage.request_bootstrap(&ui);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

    ui.set_theme(UiThemeId::Gruvbox);
    assert!(storage.tick(&mut ui, &file_host, &lib_host, 1.0).is_some());
    assert!(!has_any_dirty_tab(&ui));
    assert!(storage.has_pending_save());
    assert!(should_warn_before_unload(&ui, &storage));

    assert!(
        storage
            .tick(
                &mut ui,
                &file_host,
                &lib_host,
                1.0 + AUTO_SAVE_DEBOUNCE_SECS + 0.1
            )
            .is_none()
    );
    assert!(!storage.has_pending_save());
    assert!(!should_warn_before_unload(&ui, &storage));
}

#[test]
fn guard_sync_transitions_warn_state_cleanly() {
    let guard = BeforeUnloadGuard::install();
    assert!(!guard.is_warn_enabled());
    assert!(guard.sync(true));
    assert!(guard.is_warn_enabled());
    assert!(!guard.sync(false));
    assert!(!guard.is_warn_enabled());
}

#[test]
fn derive_persistence_status_tracks_loading_saving_saved_and_offline_states() {
    let backend = MemoryStorageBackend::new();
    let mut storage = WebStorageHost::with_backend(Box::new(backend));
    let mut file_host = WebFileIoHost::new();
    let mut lib_host = ferroschem_web::library_web::WebLibraryHost::new();
    let mut ui = FerroSchemUi::new();

    assert_eq!(
        derive_persistence_status(&storage, true),
        PersistenceStatus::Loading
    );

    storage.request_bootstrap(&ui);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);
    assert_eq!(
        derive_persistence_status(&storage, true),
        PersistenceStatus::SavedLocal { offline: false }
    );
    assert_eq!(
        derive_persistence_status(&storage, false),
        PersistenceStatus::SavedLocal { offline: true }
    );

    ui.set_theme(UiThemeId::Gruvbox);
    assert!(storage.tick(&mut ui, &file_host, &lib_host, 1.0).is_some());
    assert_eq!(
        derive_persistence_status(&storage, true),
        PersistenceStatus::Saving { offline: false }
    );
    assert_eq!(
        derive_persistence_status(&storage, false),
        PersistenceStatus::Saving { offline: true }
    );

    assert!(
        storage
            .tick(
                &mut ui,
                &file_host,
                &lib_host,
                1.0 + AUTO_SAVE_DEBOUNCE_SECS + 0.1
            )
            .is_none()
    );
    assert_eq!(
        derive_persistence_status(&storage, false),
        PersistenceStatus::SavedLocal { offline: true }
    );
}

#[test]
fn derive_web_environment_status_projects_wasm_bridge_and_offline_states() {
    let backend = MemoryStorageBackend::new();
    let mut storage = WebStorageHost::with_backend(Box::new(backend));
    let sim_host = WebSimHost::new();
    let mut ui = FerroSchemUi::new();
    ui.enable_web_sim();

    let initial = derive_web_environment_status(
        &ui,
        &storage,
        &sim_host,
        true,
        Some(true),
        Some(true),
        false,
    );
    assert_eq!(initial.runtime, HostRuntimeKind::WebWasm);
    assert_eq!(initial.ngspice.slug(), "ready");
    assert_eq!(initial.lua_sandbox.slug(), "ready");
    assert_eq!(initial.python_runtime.slug(), "unavailable");
    assert_eq!(initial.storage_sync.slug(), "checking");

    let mut file_host = WebFileIoHost::new();
    let mut lib_host = ferroschem_web::library_web::WebLibraryHost::new();
    storage.request_bootstrap(&ui);
    let _ = storage.pump_events(&mut ui, &mut file_host, &mut lib_host);

    if let Some(cfg) = ui.web_sim.as_mut() {
        cfg.mode = WebSimBackendMode::LocalBridge;
    }
    let untested_bridge = derive_web_environment_status(
        &ui,
        &storage,
        &sim_host,
        false,
        Some(true),
        Some(true),
        false,
    );
    assert_eq!(untested_bridge.ngspice.slug(), "disabled");
    assert_eq!(untested_bridge.storage_sync.slug(), "ready");
    assert!(untested_bridge.storage_sync.detail().contains("Offline"));

    ui.deliver_sim_bridge_health(Ok("ngspice-47".to_owned()));
    let connected = derive_web_environment_status(
        &ui,
        &storage,
        &sim_host,
        true,
        Some(false),
        Some(true),
        false,
    );
    assert_eq!(connected.ngspice.slug(), "ready");
    assert!(connected.ngspice.detail().contains("ngspice-47"));
}
