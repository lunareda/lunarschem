// SPDX-License-Identifier: GPL-3.0-or-later
//! PWA lifecycle & `beforeunload` dirty-state guard for `ferroschem-web`
//! (M7 Phase 3, ADR 0008).
//!
//! Pure state helpers ([`has_any_dirty_tab`], [`should_warn_before_unload`])
//! run on all targets so `cargo test` verifies tab-dirty and pending-autosave
//! protection without requiring a browser. On `wasm32`, [`BeforeUnloadGuard`]
//! attaches a `Drop`-cleaned `window` `"beforeunload"` listener.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ferroschem_ui_egui::{FerroSchemUi, PersistenceStatus};

use crate::storage::WebStorageHost;

/// Return `true` if any open workspace tab (active or background) has unsaved edits.
#[must_use]
pub fn has_any_dirty_tab(ui: &FerroSchemUi) -> bool {
    ui.tab_summaries().iter().any(|tab| tab.dirty)
}

/// Return `true` when closing or reloading the browser tab could lose unsaved work:
/// either any open tab is dirty relative to its saved file cursor, or `IndexedDB`
/// auto-save still has a pending debounced write.
#[must_use]
pub fn should_warn_before_unload(ui: &FerroSchemUi, storage_host: &WebStorageHost) -> bool {
    has_any_dirty_tab(ui) || storage_host.has_pending_save()
}

/// Derive the host-agnostic [`PersistenceStatus`] badge from `IndexedDB` storage state
/// and browser connectivity (`navigator.onLine`).
#[must_use]
pub fn derive_persistence_status(storage_host: &WebStorageHost, online: bool) -> PersistenceStatus {
    let offline = !online;
    if !storage_host.is_bootstrap_complete() {
        PersistenceStatus::Loading
    } else if let Some(err) = storage_host.last_storage_error() {
        PersistenceStatus::Error {
            message: err.to_owned(),
            offline,
        }
    } else if storage_host.has_pending_save() {
        PersistenceStatus::Saving { offline }
    } else {
        PersistenceStatus::SavedLocal { offline }
    }
}

/// Return `true` when the browser reports network connectivity (`navigator.onLine`).
/// Always returns `true` on non-`wasm32` hosts.
#[must_use]
pub fn is_browser_online() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window().is_none_or(|w| w.navigator().on_line())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        true
    }
}

/// RAII listener that wakes `egui` immediately when the browser transitions online/offline.
pub struct OnlineStatusGuard {
    #[cfg(target_arch = "wasm32")]
    _listeners: Option<wasm::WasmOnlineListeners>,
}

impl OnlineStatusGuard {
    /// Attach browser `"online"` / `"offline"` listeners on `wasm32` (no-op on native).
    #[must_use]
    pub fn install(ctx: egui::Context) -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                _listeners: wasm::WasmOnlineListeners::attach(ctx),
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            Self {}
        }
    }
}

/// RAII `beforeunload` guard that prompts before unloading when `warn_enabled` is `true`.
pub struct BeforeUnloadGuard {
    warn_enabled: Arc<AtomicBool>,
    #[cfg(target_arch = "wasm32")]
    _listener: Option<wasm::WasmBeforeUnloadListener>,
}

impl Default for BeforeUnloadGuard {
    fn default() -> Self {
        Self::install()
    }
}

impl BeforeUnloadGuard {
    /// Install the `beforeunload` guard (attaches a browser listener on `wasm32`).
    #[must_use]
    pub fn install() -> Self {
        let warn_enabled = Arc::new(AtomicBool::new(false));
        #[cfg(target_arch = "wasm32")]
        let listener = wasm::WasmBeforeUnloadListener::attach(Arc::clone(&warn_enabled));
        Self {
            warn_enabled,
            #[cfg(target_arch = "wasm32")]
            _listener: listener,
        }
    }

    /// Update whether the next `beforeunload` event should prompt the user.
    pub fn sync(&self, warn: bool) -> bool {
        self.warn_enabled.store(warn, Ordering::Relaxed);
        warn
    }

    /// Return the current guard state.
    #[must_use]
    pub fn is_warn_enabled(&self) -> bool {
        self.warn_enabled.load(Ordering::Relaxed)
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use web_sys::{BeforeUnloadEvent, Event};

    pub struct WasmBeforeUnloadListener {
        closure: Closure<dyn FnMut(BeforeUnloadEvent)>,
    }

    impl WasmBeforeUnloadListener {
        pub fn attach(warn_enabled: Arc<AtomicBool>) -> Option<Self> {
            let window = web_sys::window()?;
            let closure = Closure::wrap(Box::new(move |event: BeforeUnloadEvent| {
                if warn_enabled.load(Ordering::Relaxed) {
                    event.prevent_default();
                    // Setting an empty returnValue triggers the standard browser prompt
                    // per the HTML specification.
                    event.set_return_value("");
                }
            }) as Box<dyn FnMut(BeforeUnloadEvent)>);

            if window
                .add_event_listener_with_callback("beforeunload", closure.as_ref().unchecked_ref())
                .is_err()
            {
                return None;
            }
            Some(Self { closure })
        }
    }

    impl Drop for WasmBeforeUnloadListener {
        fn drop(&mut self) {
            if let Some(window) = web_sys::window() {
                let _ = window.remove_event_listener_with_callback(
                    "beforeunload",
                    self.closure.as_ref().unchecked_ref(),
                );
            }
        }
    }

    pub struct WasmOnlineListeners {
        online: Closure<dyn FnMut(Event)>,
        offline: Closure<dyn FnMut(Event)>,
    }

    impl WasmOnlineListeners {
        pub fn attach(ctx: egui::Context) -> Option<Self> {
            let window = web_sys::window()?;
            let make_cb = |egui_ctx: egui::Context| {
                Closure::wrap(Box::new(move |_event: Event| {
                    egui_ctx.request_repaint();
                }) as Box<dyn FnMut(Event)>)
            };
            let online = make_cb(ctx.clone());
            let offline = make_cb(ctx);
            window
                .add_event_listener_with_callback("online", online.as_ref().unchecked_ref())
                .ok()?;
            if window
                .add_event_listener_with_callback("offline", offline.as_ref().unchecked_ref())
                .is_err()
            {
                let _ = window
                    .remove_event_listener_with_callback("online", online.as_ref().unchecked_ref());
                return None;
            }
            Some(Self { online, offline })
        }
    }

    impl Drop for WasmOnlineListeners {
        fn drop(&mut self) {
            if let Some(window) = web_sys::window() {
                let _ = window.remove_event_listener_with_callback(
                    "online",
                    self.online.as_ref().unchecked_ref(),
                );
                let _ = window.remove_event_listener_with_callback(
                    "offline",
                    self.offline.as_ref().unchecked_ref(),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferroschem_core::Point;
    use ferroschem_ui_egui::{UiThemeId, WireElbowMode};

    use crate::file_io::WebFileIoHost;
    use crate::storage::{AUTO_SAVE_DEBOUNCE_SECS, MemoryStorageBackend};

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
        let mut lib_host = crate::library_web::WebLibraryHost::new();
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
        let mut lib_host = crate::library_web::WebLibraryHost::new();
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
}
