// SPDX-License-Identifier: GPL-3.0-or-later
//! PWA lifecycle & `beforeunload` dirty-state guard for `ferroschem-web`
//! (M7 Phase 3, ADR 0008).
//!
//! Pure state helpers ([`has_any_dirty_tab`], [`should_warn_before_unload`])
//! run on all targets so `cargo test` verifies tab-dirty and pending-autosave
//! protection without requiring a browser. On `wasm32`, [`BeforeUnloadGuard`]
//! attaches a `Drop`-cleaned `window` `"beforeunload"` listener.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ferroschem_ui_egui::{
    FerroSchemUi, HostEnvironmentStatus, HostRuntimeKind, PersistenceStatus, ToolProbeStatus,
    WebBridgeHealth, WebSimBackendMode,
};

use crate::sim_web::WebSimHost;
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

/// Derive [`HostEnvironmentStatus`] for `ferroschem-web` from live storage, simulation,
/// bridge health, and PWA asset readiness without fabricating checks.
#[must_use]
pub fn derive_web_environment_status(
    ui: &FerroSchemUi,
    storage_host: &WebStorageHost,
    sim_host: &WebSimHost,
    online: bool,
    sw_active: Option<bool>,
    worker_staged: Option<bool>,
    probing: bool,
) -> HostEnvironmentStatus {
    let mode = ui
        .web_sim
        .as_ref()
        .map_or(WebSimBackendMode::InBrowserWasm, |c| c.mode);
    let bridge_health = ui
        .web_sim
        .as_ref()
        .map_or(&WebBridgeHealth::Unknown, |c| &c.bridge_health);

    let ngspice = match mode {
        WebSimBackendMode::InBrowserWasm => match worker_staged {
            Some(true) => ToolProbeStatus::Ready {
                detail: "ngspice-wasm worker staged (in-browser)".to_owned(),
            },
            Some(false) => ToolProbeStatus::Unavailable {
                detail: "ngspice-wasm assets not found in ./sim/".to_owned(),
            },
            None => ToolProbeStatus::Available {
                detail: "ngspice-wasm Web Worker (lazy load)".to_owned(),
            },
        },
        WebSimBackendMode::LocalBridge => match bridge_health {
            WebBridgeHealth::Unknown => ToolProbeStatus::Disabled {
                detail: "Local Bridge not tested (click Test Health or Refresh)".to_owned(),
            },
            WebBridgeHealth::Checking => ToolProbeStatus::Checking,
            WebBridgeHealth::Connected { version } => ToolProbeStatus::Ready {
                detail: format!("sim-bridge: {version}"),
            },
            WebBridgeHealth::Failed { message } => ToolProbeStatus::Error {
                detail: format!("sim-bridge: {message}"),
            },
        },
        WebSimBackendMode::RawOnly => ToolProbeStatus::Disabled {
            detail: "Manual .raw import only".to_owned(),
        },
    };

    let openvaf = match (mode, bridge_health, sim_host.bridge_openvaf_version()) {
        (WebSimBackendMode::LocalBridge, WebBridgeHealth::Connected { .. }, Some(opv)) => {
            ToolProbeStatus::Available {
                detail: format!("Via sim-bridge: {opv}"),
            }
        }
        (WebSimBackendMode::LocalBridge, WebBridgeHealth::Connected { .. }, None) => {
            ToolProbeStatus::Unavailable {
                detail: "openvaf not detected on sim-bridge host".to_owned(),
            }
        }
        _ => ToolProbeStatus::Unavailable {
            detail: "Desktop / Local Bridge (sim-bridge) only".to_owned(),
        },
    };

    let storage_sync = match derive_persistence_status(storage_host, online) {
        PersistenceStatus::Loading => ToolProbeStatus::Checking,
        PersistenceStatus::SavedLocal { offline: false } => ToolProbeStatus::Ready {
            detail: if sw_active == Some(true) {
                "IndexedDB + PWA offline cache active".to_owned()
            } else {
                "IndexedDB auto-save active (online)".to_owned()
            },
        },
        PersistenceStatus::SavedLocal { offline: true } => ToolProbeStatus::Ready {
            detail: if sw_active == Some(true) {
                "Offline · IndexedDB + PWA cache ready".to_owned()
            } else {
                "Offline · IndexedDB auto-save active".to_owned()
            },
        },
        PersistenceStatus::Saving { offline } => ToolProbeStatus::Ready {
            detail: if offline {
                "Offline · flushing to IndexedDB...".to_owned()
            } else {
                "Flushing edits to IndexedDB...".to_owned()
            },
        },
        PersistenceStatus::Error { message, .. } => ToolProbeStatus::Error { detail: message },
    };

    HostEnvironmentStatus {
        runtime: HostRuntimeKind::WebWasm,
        ngspice,
        openvaf,
        xspice_cc: ToolProbeStatus::Unavailable {
            detail: "Desktop native C compiler only".to_owned(),
        },
        lua_sandbox: ToolProbeStatus::Ready {
            detail: "Built-in piccolo Lua 5.4 (in-browser)".to_owned(),
        },
        tcl_runtime: ToolProbeStatus::Ready {
            detail: "Built-in Tcl sandbox (xschemrc / tcleval)".to_owned(),
        },
        python_runtime: ToolProbeStatus::Unavailable {
            detail: "Desktop / ferroschem-cli rpc only".to_owned(),
        },
        control_channel: ToolProbeStatus::Ready {
            detail: "Browser JS bridge (window.ferroschem)".to_owned(),
        },
        storage_sync,
        probing,
        last_checked_label: Some(if online {
            "Browser live".to_owned()
        } else {
            "Browser offline".to_owned()
        }),
    }
}

/// Non-blocking browser PWA & `ngspice-wasm` asset probe state for `apps/ferroschem-web`.
#[derive(Debug, Clone, Default)]
pub struct WebRuntimeProbe {
    inner: Arc<Mutex<WebRuntimeProbeInner>>,
}

#[derive(Debug, Default)]
struct WebRuntimeProbeInner {
    sw_active: Option<bool>,
    worker_staged: Option<bool>,
    probing: bool,
    egui_ctx: Option<egui::Context>,
}

impl WebRuntimeProbe {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.egui_ctx = Some(ctx);
        }
    }

    #[must_use]
    pub fn sw_active(&self) -> Option<bool> {
        self.inner.lock().ok().and_then(|g| g.sw_active)
    }

    #[must_use]
    pub fn worker_staged(&self) -> Option<bool> {
        self.inner.lock().ok().and_then(|g| g.worker_staged)
    }

    #[must_use]
    pub fn is_probing(&self) -> bool {
        self.inner.lock().ok().is_some_and(|g| g.probing)
    }

    /// Trigger a lightweight async browser check for Service Worker + `./sim/ngspice_worker.js`.
    pub fn trigger_probe(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            if let Ok(mut guard) = self.inner.lock() {
                if guard.probing {
                    return;
                }
                guard.probing = true;
            }
            let inner = Arc::clone(&self.inner);
            wasm::spawn_runtime_probe(move |sw_active, worker_staged| {
                if let Ok(mut guard) = inner.lock() {
                    guard.sw_active = Some(sw_active);
                    guard.worker_staged = Some(worker_staged);
                    guard.probing = false;
                    if let Some(ctx) = guard.egui_ctx.as_ref() {
                        ctx.request_repaint();
                    }
                }
            });
        }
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

/// How much of the bottom of the page a phone's on-screen keyboard covers,
/// in CSS pixels: the part of the layout viewport below the visual one.
/// Phone browsers that shrink the page for the keyboard report 0.
/// Always returns 0 on non-`wasm32` hosts.
#[must_use]
pub fn keyboard_inset_css_px() -> f32 {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(window) = web_sys::window() else {
            return 0.0;
        };
        let Some(viewport) = window.visual_viewport() else {
            return 0.0;
        };
        let layout_height = window
            .inner_height()
            .ok()
            .and_then(|h| h.as_f64())
            .unwrap_or(0.0);
        let covered = layout_height - viewport.height() - viewport.offset_top();
        // A few pixels of rounding or a hidden address bar are not a keyboard.
        if covered > 80.0 { covered as f32 } else { 0.0 }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0.0
    }
}

/// `true` when the browser's main pointer is a finger, as on phones and
/// tablets (the CSS `(pointer: coarse)` media query).
/// Always returns `false` on non-`wasm32` hosts.
#[must_use]
pub fn has_coarse_pointer() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.match_media("(pointer: coarse)").ok().flatten())
            .is_some_and(|query| query.matches())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        false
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
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::{JsFuture, spawn_local};
    use web_sys::{BeforeUnloadEvent, Event};

    #[wasm_bindgen(inline_js = r#"
    export async function js_probe_web_runtime() {
      let swActive = false;
      try {
        swActive = Boolean(navigator && navigator.serviceWorker && navigator.serviceWorker.controller);
      } catch (_err) {
        swActive = false;
      }

      let workerStaged = false;
      try {
        if (typeof caches !== "undefined") {
          const hit = await caches.match("./sim/ngspice_worker.js");
          if (hit) {
            workerStaged = true;
          }
        }
      } catch (_err) {
        // Ignore CacheStorage access errors and fall through to HEAD fetch.
      }
      if (!workerStaged) {
        try {
          const resp = await fetch("./sim/ngspice_worker.js", { method: "HEAD", cache: "no-store" });
          workerStaged = Boolean(resp && resp.ok);
        } catch (_err) {
          workerStaged = false;
        }
      }
      return { swActive, workerStaged };
    }
    "#)]
    extern "C" {
        fn js_probe_web_runtime() -> js_sys::Promise;
    }

    pub fn spawn_runtime_probe(on_done: impl FnOnce(bool, bool) + 'static) {
        let promise = js_probe_web_runtime();
        spawn_local(async move {
            let (sw_active, worker_staged) = match JsFuture::from(promise).await {
                Ok(val) => {
                    let sw = js_sys::Reflect::get(&val, &JsValue::from_str("swActive"))
                        .ok()
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let worker = js_sys::Reflect::get(&val, &JsValue::from_str("workerStaged"))
                        .ok()
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    (sw, worker)
                }
                Err(_) => (false, false),
            };
            on_done(sw_active, worker_staged);
        });
    }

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
        let mut lib_host = crate::library_web::WebLibraryHost::new();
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
}
