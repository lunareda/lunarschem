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

#[cfg(target_arch = "wasm32")]
mod wasm_entry {
    use std::sync::OnceLock;

    use ferroschem_ui_egui::{AppView, FerroSchemUi};
    use serde_json::{Value, json};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    use crate::assistant_web::WebAssistantHost;
    use crate::bridge::{
        SharedBridge, apply_bridge_command, handle_web_platform_requests_with_host, snapshot_ui,
    };

    static BRIDGE: OnceLock<SharedBridge> = OnceLock::new();

    fn shared_bridge() -> &'static SharedBridge {
        BRIDGE.get_or_init(SharedBridge::new)
    }

    struct WebApp {
        ui: FerroSchemUi,
        bridge: SharedBridge,
        assistant_host: WebAssistantHost,
    }

    impl WebApp {
        fn new(ctx: &egui::Context, bridge: SharedBridge) -> Self {
            bridge.set_context(ctx.clone());
            let assistant_host = WebAssistantHost::new();
            assistant_host.set_context(ctx.clone());
            let ui = FerroSchemUi::new();
            bridge.publish_snapshot(snapshot_ui(&ui));
            Self {
                ui,
                bridge,
                assistant_host,
            }
        }

        fn handle_dropped_files(&mut self, ctx: &egui::Context) {
            let dropped = ctx.input(|i| i.raw.dropped_files.clone());
            let Some(first) = dropped.into_iter().next() else {
                return;
            };
            if let Some(bytes) = first.bytes
                && let Ok(text) = std::str::from_utf8(&bytes)
            {
                let name = if first.name.is_empty() {
                    "dropped.sch".to_owned()
                } else {
                    first.name
                };
                if self.ui.open_document_in_new_tab(&name, text, None).is_ok() {
                    self.ui.view = AppView::Workspace;
                    self.ui.fit_to_view();
                }
            }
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
            self.handle_dropped_files(ctx);
            self.ui.ui(ctx);
            handle_web_platform_requests_with_host(&mut self.ui, &mut self.assistant_host);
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
