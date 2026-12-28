// SPDX-License-Identifier: GPL-3.0-or-later
//! Full WebAssembly Schematic IDE (`eframe`, `IndexedDB`, progressive browser file
//! I/O, offline PWA) and `window.lunarschem` verification bridge (M7, ADR 0008).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

// The folders are private; every module keeps its public path through these re-exports.
pub mod assistant_web;
mod commands;
mod files;
mod persist;
pub mod pwa;
mod served;
mod sim;

pub use commands::{bridge, panel_bridge};
#[cfg(target_arch = "wasm32")]
use files::file_io_wasm;
pub use files::{file_io, library_web};
use persist::storage_schema;
#[cfg(target_arch = "wasm32")]
use persist::storage_wasm;
pub use persist::{chats_web, storage};
pub use sim::sim_web;
#[cfg(target_arch = "wasm32")]
use sim::sim_web_wasm;

#[cfg(target_arch = "wasm32")]
mod wasm_entry {
    use std::sync::OnceLock;
    use std::time::Duration;

    use egui::os::OperatingSystem;
    use lunarschem_ui_egui::host_keys::{EscapeKey, KeyHost, app_takes_key, set_key_host};
    use lunarschem_ui_egui::{FileHost, LunarSchemUi};
    use serde_json::json;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    use crate::bridge::{
        SharedBridge, WebHosts, apply_bridge_command, handle_web_platform_requests,
        parse_dispatch_inputs, snapshot_ui,
    };
    use crate::file_io::WebPickedFile;
    use crate::pwa::{
        BeforeUnloadGuard, OnlineStatusGuard, derive_persistence_status,
        derive_web_environment_status, has_coarse_pointer, is_browser_online,
        keyboard_inset_css_px, should_warn_before_unload,
    };

    /// Whether the app or the browser gets Esc.
    static ESCAPE: EscapeKey = EscapeKey::new();

    static BRIDGE: OnceLock<SharedBridge> = OnceLock::new();

    fn shared_bridge() -> &'static SharedBridge {
        BRIDGE.get_or_init(SharedBridge::new)
    }

    struct WebApp {
        ui: LunarSchemUi,
        bridge: SharedBridge,
        hosts: WebHosts,
        before_unload: BeforeUnloadGuard,
        _online_guard: OnlineStatusGuard,
    }

    impl WebApp {
        fn new(ctx: &egui::Context, bridge: SharedBridge) -> Self {
            bridge.set_context(ctx.clone());
            let mut hosts = WebHosts::new();
            hosts.set_context(ctx.clone());
            let before_unload = BeforeUnloadGuard::install();
            let online_guard = OnlineStatusGuard::install(ctx.clone());
            let mut ui = LunarSchemUi::new_on_home();
            ui.clock = || (js_sys::Date::now() / 1000.0) as u64;
            ui.enable_web_sim();
            // The service worker brings each new version (ADR 0036).
            ui.app_updates().set_unsupported(Some(
                "The web app updates itself: reload the page to get the newest version.".to_owned(),
            ));
            // A phone or tablet starts with touch sizes, before its first touch.
            if has_coarse_pointer() {
                ui.input_mode = lunarschem_ui_egui::InputMode::Touch;
            }
            hosts.served = crate::served::ServedHost::from_page(ctx.clone());
            if hosts.served.is_some() {
                hosts.storage.served = true;
                ui.app_updates().set_unsupported(Some(
                    "This page comes from the LunarSchem on your computer: update it there."
                        .to_owned(),
                ));
            }
            set_key_host(match ctx.os() {
                OperatingSystem::Mac | OperatingSystem::IOS => KeyHost::AppleBrowser,
                _ => KeyHost::Browser,
            });
            ui.file_host = if hosts.served.is_some() {
                FileHost::Disk
            } else if crate::file_io_wasm::can_write_files() {
                FileHost::Browser
            } else {
                FileHost::BrowserStorage
            };
            hosts.storage.request_bootstrap(&ui);
            hosts.runtime_probe.trigger_probe();
            let online = is_browser_online();
            ui.persistence_status = Some(derive_persistence_status(&hosts.storage, online));
            ui.set_environment_status(derive_web_environment_status(
                &ui,
                &hosts.storage,
                &hosts.sim,
                online,
                hosts.runtime_probe.sw_active(),
                hosts.runtime_probe.worker_staged(),
                hosts.runtime_probe.is_probing(),
            ));
            before_unload.sync(false);
            bridge.publish_snapshot(snapshot_ui(&ui, &hosts, online));
            Self {
                ui,
                bridge,
                hosts,
                before_unload,
                _online_guard: online_guard,
            }
        }

        fn handle_dropped_files(&mut self, ctx: &egui::Context) {
            let dropped = ctx.input(|i| i.raw.dropped_files.clone());
            if dropped.is_empty() {
                return;
            }
            let files: Vec<WebPickedFile> = dropped
                .into_iter()
                .filter_map(|file| {
                    let bytes = file.bytes?;
                    let name = if file.name.is_empty() {
                        "dropped.sch".to_owned()
                    } else {
                        file.name
                    };
                    Some(WebPickedFile::from_bytes(name, bytes.to_vec(), None))
                })
                .collect();
            self.hosts.file.ingest_dropped_files(&mut self.ui, files);
        }
    }

    impl eframe::App for WebApp {
        fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
            // Sheets and pages keep above a phone's keyboard (the plan, section 5).
            self.ui.keyboard_inset = keyboard_inset_css_px() / ctx.zoom_factor().max(0.1);
            let online = is_browser_online();
            for (cmd, params) in self.bridge.drain_commands() {
                match apply_bridge_command(&mut self.ui, &mut self.hosts, online, &cmd, &params) {
                    Ok(result) => {
                        self.bridge.publish_result(json!({
                            "ok": true,
                            "command": cmd,
                            "result": result,
                        }));
                    }
                    Err(err) => {
                        self.bridge.publish_result(json!({
                            "ok": false,
                            "command": cmd,
                            "error": err,
                        }));
                        web_sys::console::warn_1(&JsValue::from_str(&format!(
                            "lunarschem dispatch `{cmd}` error: {err}"
                        )));
                    }
                }
            }
            if self.hosts.assistant.pump_responses(&mut self.ui) > 0 {
                ctx.request_repaint();
            }
            if self.hosts.file.pump_events(&mut self.ui) > 0 {
                ctx.request_repaint();
            }
            if self.hosts.library.pump_events(&mut self.ui) > 0 {
                ctx.request_repaint();
            }
            if self.hosts.sim.pump_events(&mut self.ui) > 0 {
                ctx.request_repaint();
            }
            if self.hosts.storage.pump_events(
                &mut self.ui,
                &mut self.hosts.file,
                &mut self.hosts.library,
            ) > 0
            {
                ctx.request_repaint();
            }
            if self.hosts.pump_served(&mut self.ui) > 0 {
                ctx.request_repaint();
            }
            self.handle_dropped_files(ctx);
            self.ui.persistence_status =
                Some(derive_persistence_status(&self.hosts.storage, online));
            let env = derive_web_environment_status(
                &self.ui,
                &self.hosts.storage,
                &self.hosts.sim,
                online,
                self.hosts.runtime_probe.sw_active(),
                self.hosts.runtime_probe.worker_staged(),
                self.hosts.runtime_probe.is_probing(),
            );
            if env != self.ui.env_status {
                self.ui.set_environment_status(env);
            }
            self.ui.ui(ctx);
            ESCAPE.set_work(self.ui.escape_has_work(ctx));
            self.hosts.file.prune_closed_tabs(&self.ui);
            handle_web_platform_requests(&mut self.ui, &mut self.hosts);
            if !self.ui.pending_platform_requests().is_empty() {
                // An answer asked for something more, such as the prompt that waited for its key.
                ctx.request_repaint();
            }
            let now_secs = ctx.input(|i| i.time);
            let opening = self.hosts.served.as_ref().is_some_and(|s| s.is_opening());
            if !opening
                && let Some(wait_secs) = self.hosts.storage.tick(
                    &mut self.ui,
                    &self.hosts.file,
                    &self.hosts.library,
                    now_secs,
                )
            {
                ctx.request_repaint_after(Duration::from_secs_f64(wait_secs));
            }
            let served = self.hosts.served.as_mut();
            if let Some(wait_secs) = served.and_then(|served| served.tick(&self.ui, now_secs)) {
                ctx.request_repaint_after(Duration::from_secs_f64(wait_secs));
            }
            // The user may be about to leave the page.
            if !opening && ctx.input(|i| i.events.contains(&egui::Event::WindowFocused(false))) {
                self.hosts.storage.flush_pending(
                    &mut self.ui,
                    &self.hosts.file,
                    &self.hosts.library,
                );
            }
            self.ui.persistence_status =
                Some(derive_persistence_status(&self.hosts.storage, online));
            let env = derive_web_environment_status(
                &self.ui,
                &self.hosts.storage,
                &self.hosts.sim,
                online,
                self.hosts.runtime_probe.sw_active(),
                self.hosts.runtime_probe.worker_staged(),
                self.hosts.runtime_probe.is_probing(),
            );
            if env != self.ui.env_status {
                self.ui.set_environment_status(env);
            }
            self.before_unload
                .sync(should_warn_before_unload(&self.ui, &self.hosts.storage));
            self.bridge
                .publish_snapshot(snapshot_ui(&self.ui, &self.hosts, online));
        }

        fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
            self.hosts
                .storage
                .flush_pending(&mut self.ui, &self.hosts.file, &self.hosts.library);
        }
    }

    /// Start the `eframe` WebGL2/glow canvas app on `<canvas id="canvas_id">`.
    #[wasm_bindgen]
    pub async fn start_lunarschem(canvas_id: String) -> Result<(), JsValue> {
        let window =
            web_sys::window().ok_or_else(|| JsValue::from_str("missing browser Window"))?;
        let document = window
            .document()
            .ok_or_else(|| JsValue::from_str("missing browser Document"))?;
        let element = document
            .get_element_by_id(&canvas_id)
            .ok_or_else(|| JsValue::from_str(&format!("canvas `{canvas_id}` not found")))?;
        let canvas = element
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .map_err(|_| JsValue::from_str(&format!("element `{canvas_id}` is not a <canvas>")))?;

        let bridge = shared_bridge().clone();
        eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(move |cc| Ok(Box::new(WebApp::new(&cc.egui_ctx, bridge)))),
            )
            .await
    }

    /// Whether the page keeps a key press from the browser, because the app uses it. `repeat` marks those
    /// that the browser sends while the key stays down.
    #[wasm_bindgen]
    pub fn lunarschem_takes_key(
        key: &str,
        ctrl: bool,
        meta: bool,
        alt: bool,
        shift: bool,
        repeat: bool,
    ) -> bool {
        if key == "Escape" && !(ctrl || meta || alt) {
            return ESCAPE.take(repeat);
        }
        let modifiers = egui::Modifiers {
            alt,
            ctrl,
            shift,
            mac_cmd: meta,
            command: ctrl || meta,
        };
        app_takes_key(key, modifiers)
    }

    /// Return the latest [`crate::bridge::WebStatusSnapshot`] as JSON.
    #[wasm_bindgen]
    pub fn lunarschem_state_json() -> String {
        match shared_bridge().latest_snapshot() {
            Some(snap) => serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_owned()),
            None => "{}".to_owned(),
        }
    }

    /// Return the JSON payload produced by the most recent dispatched command.
    #[wasm_bindgen]
    pub fn lunarschem_last_result_json() -> String {
        match shared_bridge().last_result() {
            Some(val) => serde_json::to_string(&val).unwrap_or_else(|_| "null".to_owned()),
            None => "null".to_owned(),
        }
    }

    /// Queue a JSON command for execution on the next frame (`window.lunarschem.dispatch`).
    #[wasm_bindgen]
    pub fn lunarschem_dispatch(cmd: JsValue, params_json: JsValue) -> String {
        let Some(cmd_str) = cmd.as_string() else {
            return json!({
                "ok": false,
                "error": "invalid command: expected non-empty string"
            })
            .to_string();
        };
        let params_str = if params_json.is_null() || params_json.is_undefined() {
            None
        } else if let Some(s) = params_json.as_string() {
            Some(s)
        } else {
            return json!({
                "ok": false,
                "error": "invalid params: expected JSON string"
            })
            .to_string();
        };
        let (parsed_cmd, parsed_params) =
            match parse_dispatch_inputs(Some(&cmd_str), params_str.as_deref()) {
                Ok(pair) => pair,
                Err(err) => {
                    return json!({
                        "ok": false,
                        "error": err
                    })
                    .to_string();
                }
            };
        shared_bridge().enqueue(parsed_cmd, parsed_params);
        json!({ "ok": true, "queued": true }).to_string()
    }
}
