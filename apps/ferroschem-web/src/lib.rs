// SPDX-License-Identifier: GPL-3.0-or-later
//! Early read-only `wasm32` WebAssembly runner (`eframe`) and `window.ferroschem`
//! verification bridge (Tier 3 visual verification per ADR 0004).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod assistant_web;
pub mod bridge;
pub mod file_io;
#[cfg(target_arch = "wasm32")]
mod file_io_wasm;
pub mod pwa;
pub mod storage;
mod storage_schema;
#[cfg(target_arch = "wasm32")]
mod storage_wasm;

#[cfg(target_arch = "wasm32")]
mod wasm_entry {
    use std::sync::OnceLock;
    use std::time::Duration;

    use ferroschem_ui_egui::FerroSchemUi;
    use serde_json::{Value, json};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    use crate::assistant_web::WebAssistantHost;
    use crate::bridge::{
        SharedBridge, apply_bridge_command, handle_web_platform_requests_with_all_hosts,
        snapshot_ui,
    };
    use crate::file_io::{WebFileIoHost, WebPickedFile};
    use crate::pwa::{BeforeUnloadGuard, should_warn_before_unload};
    use crate::storage::WebStorageHost;

    static BRIDGE: OnceLock<SharedBridge> = OnceLock::new();

    fn shared_bridge() -> &'static SharedBridge {
        BRIDGE.get_or_init(SharedBridge::new)
    }

    struct WebApp {
        ui: FerroSchemUi,
        bridge: SharedBridge,
        assistant_host: WebAssistantHost,
        file_host: WebFileIoHost,
        storage_host: WebStorageHost,
        before_unload: BeforeUnloadGuard,
    }

    impl WebApp {
        fn new(ctx: &egui::Context, bridge: SharedBridge) -> Self {
            bridge.set_context(ctx.clone());
            let assistant_host = WebAssistantHost::new();
            assistant_host.set_context(ctx.clone());
            let file_host = WebFileIoHost::new();
            file_host.set_context(ctx.clone());
            let mut storage_host = WebStorageHost::new();
            storage_host.set_context(ctx.clone());
            let before_unload = BeforeUnloadGuard::install();
            let ui = FerroSchemUi::new();
            storage_host.request_bootstrap(&ui);
            before_unload.sync(false);
            bridge.publish_snapshot(snapshot_ui(&ui));
            Self {
                ui,
                bridge,
                assistant_host,
                file_host,
                storage_host,
                before_unload,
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
            self.file_host.ingest_dropped_files(&mut self.ui, files);
        }
    }

    impl eframe::App for WebApp {
        fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
            for (cmd, params) in self.bridge.drain_commands() {
                match apply_bridge_command(&mut self.ui, &cmd, &params) {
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
                            "ferroschem dispatch `{cmd}` error: {err}"
                        )));
                    }
                }
            }
            if self.assistant_host.pump_responses(&mut self.ui) > 0 {
                ctx.request_repaint();
            }
            if self.file_host.pump_events(&mut self.ui) > 0 {
                ctx.request_repaint();
            }
            if self
                .storage_host
                .pump_events(&mut self.ui, &mut self.file_host)
                > 0
            {
                ctx.request_repaint();
            }
            self.handle_dropped_files(ctx);
            self.ui.ui(ctx);
            self.file_host.prune_closed_tabs(&self.ui);
            handle_web_platform_requests_with_all_hosts(
                &mut self.ui,
                &mut self.assistant_host,
                &mut self.file_host,
                &mut self.storage_host,
            );
            let now_secs = ctx.input(|i| i.time);
            if let Some(wait_secs) = self
                .storage_host
                .tick(&mut self.ui, &self.file_host, now_secs)
            {
                ctx.request_repaint_after(Duration::from_secs_f64(wait_secs));
            }
            self.before_unload
                .sync(should_warn_before_unload(&self.ui, &self.storage_host));
            self.bridge.publish_snapshot(snapshot_ui(&self.ui));
        }
    }

    /// Start the `eframe` WebGL2/glow canvas app on `<canvas id="canvas_id">`.
    #[wasm_bindgen]
    pub async fn start_ferroschem(canvas_id: String) -> Result<(), JsValue> {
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

    /// Return the latest [`crate::bridge::WebStatusSnapshot`] as JSON.
    #[wasm_bindgen]
    pub fn ferroschem_state_json() -> String {
        match shared_bridge().latest_snapshot() {
            Some(snap) => serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_owned()),
            None => "{}".to_owned(),
        }
    }

    /// Return the JSON payload produced by the most recent dispatched command.
    #[wasm_bindgen]
    pub fn ferroschem_last_result_json() -> String {
        match shared_bridge().last_result() {
            Some(val) => serde_json::to_string(&val).unwrap_or_else(|_| "null".to_owned()),
            None => "null".to_owned(),
        }
    }

    /// Queue a JSON command for execution on the next frame (`window.ferroschem.dispatch`).
    #[wasm_bindgen]
    pub fn ferroschem_dispatch(cmd: String, params_json: String) -> String {
        let params: Value = if params_json.trim().is_empty() {
            Value::Null
        } else {
            match serde_json::from_str(&params_json) {
                Ok(v) => v,
                Err(err) => {
                    return json!({
                        "ok": false,
                        "error": format!("invalid params JSON: {err}")
                    })
                    .to_string();
                }
            }
        };
        shared_bridge().enqueue(cmd, params);
        json!({ "ok": true }).to_string()
    }
}
