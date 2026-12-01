// SPDX-License-Identifier: GPL-3.0-or-later
//! Host-agnostic JS↔WASM command bridge and state snapshot helpers for `ferroschem-web`.

use std::sync::{Arc, Mutex};

use ferroschem_assistant::{ProviderKind, SecretString};
use ferroschem_render::{PalettePreset, ViewportRect};
use ferroschem_ui_egui::{
    ActiveTool, AppView, FerroSchemUi, PlatformRequest, UiThemeId, builtin_samples,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::assistant_web::WebAssistantHost;
use crate::file_io::WebFileIoHost;
use crate::storage::WebStorageHost;

/// Axis-aligned pixel rectangle exported to JS automation (`window.ferroschem.state()`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WebRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl From<egui::Rect> for WebRect {
    fn from(rect: egui::Rect) -> Self {
        Self {
            x: rect.left(),
            y: rect.top(),
            width: rect.width(),
            height: rect.height(),
        }
    }
}

impl From<ViewportRect> for WebRect {
    fn from(vp: ViewportRect) -> Self {
        Self {
            x: vp.x as f32,
            y: vp.y as f32,
            width: vp.width as f32,
            height: vp.height as f32,
        }
    }
}

/// Complete serializable snapshot of the live viewer for Tier 3 browser verification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebStatusSnapshot {
    pub view: String,
    pub document_name: Option<String>,
    pub theme: String,
    pub palette: String,
    pub zoom: f64,
    pub offset_x: f64,
    pub offset_y: f64,
    pub show_grid: bool,
    pub show_pins: bool,
    pub hidden_layers: Vec<String>,
    pub browser_collapsed: bool,
    pub inspector_collapsed: bool,
    pub show_ai_features: bool,
    pub assistant_panel_open: bool,
    pub assistant_busy: bool,
    pub assistant_has_key: bool,
    pub ai_review_before_apply: bool,
    pub pending_proposals: usize,
    pub assistant_message_count: usize,
    pub selection: String,
    pub active_tool: String,
    pub wire_elbow: String,
    pub wire_count: usize,
    pub instance_count: usize,
    pub revision: u64,
    pub history_len: usize,
    pub history_cursor: usize,
    pub tab_count: usize,
    pub dirty: bool,
    pub toast_error: Option<String>,
    pub canvas_rect: Option<WebRect>,
    pub unoccluded_rect: Option<WebRect>,
    pub assistant_panel_rect: Option<WebRect>,
    pub spice_preview_rect: Option<WebRect>,
    pub registered_controls: Vec<String>,
}

/// Capture a JSON-serializable [`WebStatusSnapshot`] from [`FerroSchemUi`].
#[must_use]
pub fn snapshot_ui(ui: &FerroSchemUi) -> WebStatusSnapshot {
    let view = match ui.view {
        AppView::Home => "home",
        AppView::Workspace => "workspace",
    }
    .to_owned();

    let sel = &ui.session.selection;
    let selection = if sel.is_empty() {
        "none".to_owned()
    } else if sel.len() > 1 {
        format!("multi:{}", sel.len())
    } else if let Some(idx) = sel.instances.first() {
        format!("instance:{idx}")
    } else if let Some(idx) = sel.wires.first() {
        format!("wire:{idx}")
    } else if let Some(idx) = sel.pins.first() {
        format!("pin:{idx}")
    } else {
        "none".to_owned()
    };
    let hist = ui.session.history();
    let active_tool = match ui.active_tool {
        ActiveTool::Select => "select",
        ActiveTool::BoxSelect => "box_select",
        ActiveTool::Wire => "wire",
        ActiveTool::Place => "place",
    }
    .to_owned();
    let (wire_count, instance_count) = ui
        .session
        .document
        .as_schematic()
        .map_or((0, 0), |s| (s.wires.len(), s.instances.len()));

    WebStatusSnapshot {
        view,
        document_name: ui.session.document_name.clone(),
        theme: ui.theme_id.slug().to_owned(),
        palette: ui.palette_preset.as_str().to_owned(),
        zoom: ui.camera.zoom,
        offset_x: ui.camera.offset.x,
        offset_y: ui.camera.offset.y,
        show_grid: ui.show_grid,
        show_pins: ui.show_pins,
        hidden_layers: ui.hidden_layers.iter().map(|r| format!("{r:?}")).collect(),
        browser_collapsed: ui.browser_collapsed,
        inspector_collapsed: ui.inspector_collapsed,
        show_ai_features: ui.show_ai_features,
        assistant_panel_open: ui.assistant.panel_open,
        assistant_busy: ui.assistant.is_busy(),
        assistant_has_key: ui.assistant.has_api_key(),
        ai_review_before_apply: ui.session.ai_review_before_apply(),
        pending_proposals: ui.session.proposals().len(),
        assistant_message_count: ui.assistant.session.messages().len(),
        selection,
        active_tool,
        wire_elbow: ui.wire_draw.elbow.short_label().to_owned(),
        wire_count,
        instance_count,
        revision: ui.session.revision(),
        history_len: hist.len(),
        history_cursor: hist.cursor(),
        tab_count: ui.tab_count(),
        dirty: ui.is_active_dirty(),
        toast_error: ui.last_command_error.clone(),
        canvas_rect: ui.last_layout.canvas_rect.map(WebRect::from),
        unoccluded_rect: ui.last_layout.unoccluded_rect.map(WebRect::from),
        assistant_panel_rect: ui.last_layout.assistant_panel_rect.map(WebRect::from),
        spice_preview_rect: ui.last_layout.spice_preview_rect.map(WebRect::from),
        registered_controls: ui.last_layout.registered_controls.iter().cloned().collect(),
    }
}

fn parse_palette(raw: &str) -> Option<PalettePreset> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "dark_ic" | "dark ic" | "dark" => Some(PalettePreset::DarkIc),
        "light_cad" | "light cad" | "light" => Some(PalettePreset::LightCad),
        "paper" => Some(PalettePreset::Paper),
        _ => None,
    }
}

/// Drain [`PlatformRequest`] intents in the web runner using fresh ephemeral hosts.
pub fn handle_web_platform_requests(ui: &mut FerroSchemUi) {
    let mut assistant_host = WebAssistantHost::new();
    let mut file_host = WebFileIoHost::new();
    let mut storage_host = WebStorageHost::new();
    handle_web_platform_requests_with_all_hosts(
        ui,
        &mut assistant_host,
        &mut file_host,
        &mut storage_host,
    );
}

/// Drain [`PlatformRequest`] intents with a caller-supplied [`WebAssistantHost`] and
/// fresh ephemeral file/storage hosts (convenience wrapper used in assistant tests).
pub fn handle_web_platform_requests_with_host(
    ui: &mut FerroSchemUi,
    assistant_host: &mut WebAssistantHost,
) {
    let mut file_host = WebFileIoHost::new();
    let mut storage_host = WebStorageHost::new();
    handle_web_platform_requests_with_all_hosts(
        ui,
        assistant_host,
        &mut file_host,
        &mut storage_host,
    );
}

/// Drain [`PlatformRequest`] intents with caller-supplied assistant and file hosts plus a
/// fresh ephemeral [`WebStorageHost`] (convenience wrapper used in file I/O tests).
pub fn handle_web_platform_requests_with_hosts(
    ui: &mut FerroSchemUi,
    assistant_host: &mut WebAssistantHost,
    file_host: &mut WebFileIoHost,
) {
    let mut storage_host = WebStorageHost::new();
    handle_web_platform_requests_with_all_hosts(ui, assistant_host, file_host, &mut storage_host);
}

/// Drain [`PlatformRequest`] intents in the web runner, routing file intents to
/// [`WebFileIoHost`], recent-file loads to [`WebStorageHost`], and BYOA assistant requests
/// to [`WebAssistantHost`].
pub fn handle_web_platform_requests_with_all_hosts(
    ui: &mut FerroSchemUi,
    assistant_host: &mut WebAssistantHost,
    file_host: &mut WebFileIoHost,
    storage_host: &mut WebStorageHost,
) {
    for req in ui.drain_platform_requests() {
        match req {
            PlatformRequest::ExportSpiceDialog {
                suggested_name,
                spice,
            } => {
                ui.spice_preview = Some(spice.clone());
                ui.show_spice_preview = true;
                file_host.dispatch_export_spice(suggested_name, spice);
            }
            PlatformRequest::OpenFileDialog => {
                file_host.dispatch_open_dialog();
            }
            PlatformRequest::OpenRecent { id } => {
                storage_host.request_open_recent(ui, id);
            }
            PlatformRequest::SaveFile {
                tab_id, path, text, ..
            } => {
                file_host.dispatch_save_file(tab_id, path, text);
            }
            PlatformRequest::SaveFileAsDialog {
                tab_id,
                suggested_name,
                is_symbol,
            } => {
                file_host.dispatch_save_as(ui, tab_id, suggested_name, is_symbol);
            }
            PlatformRequest::AssistantHttp {
                request_id,
                request,
            } => {
                assistant_host.dispatch_http(request_id, request);
            }
            PlatformRequest::AssistantSecretLoad { slot } => {
                match assistant_host.load_secret(&slot) {
                    Ok(secret) => ui.set_assistant_secret_loaded(&slot, secret),
                    Err(err) => {
                        ui.set_assistant_secret_loaded(&slot, None);
                        ui.assistant.last_error = Some(err);
                    }
                }
            }
            PlatformRequest::AssistantSecretSave { slot, secret } => {
                if let Err(err) = assistant_host.save_secret(&slot, &secret) {
                    ui.assistant.last_error = Some(err);
                }
            }
            PlatformRequest::AssistantSecretDelete { slot } => {
                if let Err(err) = assistant_host.delete_secret(&slot) {
                    ui.assistant.last_error = Some(err);
                }
            }
        }
    }
}

/// Apply one `window.ferroschem.dispatch(cmd, params)` call to [`FerroSchemUi`].
pub fn apply_bridge_command(
    ui: &mut FerroSchemUi,
    cmd: &str,
    params: &Value,
) -> Result<Value, String> {
    match cmd {
        "state" => serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string()),
        "load_sample" => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `id` for `load_sample`".to_owned())?;
            let sample = builtin_samples()
                .iter()
                .find(|s| s.id == id || s.doc_name == id)
                .ok_or_else(|| format!("unknown sample `{id}`"))?;
            ui.load_sample(sample);
            ui.view = AppView::Workspace;
            ui.fit_to_view();
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "load_document" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `name` for `load_document`".to_owned())?;
            let text = params
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `text` for `load_document`".to_owned())?;
            ui.load_document_text(name, text)?;
            ui.view = AppView::Workspace;
            ui.fit_to_view();
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "register_symbol" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `name` for `register_symbol`".to_owned())?;
            let text = params
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `text` for `register_symbol`".to_owned())?;
            ui.register_symbol_text(name, text)?;
            Ok(json!({ "registered": name }))
        }
        "set_view" => {
            let view = params
                .get("view")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `view` for `set_view`".to_owned())?;
            ui.view = match view.trim().to_ascii_lowercase().as_str() {
                "home" => AppView::Home,
                "workspace" => AppView::Workspace,
                other => return Err(format!("unknown view `{other}`")),
            };
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "set_theme" => {
            let theme = params
                .get("theme")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `theme` for `set_theme`".to_owned())?;
            let parsed =
                UiThemeId::from_slug(theme).ok_or_else(|| format!("unknown UI theme `{theme}`"))?;
            ui.set_theme(parsed);
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "set_palette" => {
            let palette = params
                .get("palette")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `palette` for `set_palette`".to_owned())?;
            let parsed = parse_palette(palette)
                .ok_or_else(|| format!("unknown canvas palette `{palette}`"))?;
            ui.set_palette(parsed);
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "set_panels" => {
            if let Some(browser) = params.get("browser_collapsed").and_then(Value::as_bool) {
                ui.browser_collapsed = browser;
            }
            if let Some(inspector) = params.get("inspector_collapsed").and_then(Value::as_bool) {
                ui.inspector_collapsed = inspector;
            }
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "fit" => {
            ui.fit_to_view();
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "zoom" => {
            let factor = params
                .get("factor")
                .and_then(Value::as_f64)
                .ok_or_else(|| "missing finite number `factor` for `zoom`".to_owned())?;
            if !factor.is_finite() || factor <= 0.0 {
                return Err("`factor` must be positive and finite".to_owned());
            }
            ui.zoom_center(factor);
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "toggle_grid" => {
            ui.show_grid = params
                .get("show")
                .and_then(Value::as_bool)
                .unwrap_or(!ui.show_grid);
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "set_tool" => {
            let tool = params
                .get("tool")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `tool` for `set_tool`".to_owned())?;
            let parsed = match tool.trim().to_ascii_lowercase().as_str() {
                "select" => ActiveTool::Select,
                "box" | "box_select" => ActiveTool::BoxSelect,
                "wire" => ActiveTool::Wire,
                "place" => ActiveTool::Place,
                other => return Err(format!("unknown tool `{other}`")),
            };
            ui.set_tool(parsed);
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "set_ai_features" => {
            let enabled = params
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or_else(|| "missing boolean `enabled` for `set_ai_features`".to_owned())?;
            ui.set_show_ai_features(enabled);
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "set_assistant_panel" => {
            let open = params
                .get("open")
                .and_then(Value::as_bool)
                .ok_or_else(|| "missing boolean `open` for `set_assistant_panel`".to_owned())?;
            if open && !ui.show_ai_features {
                return Err(
                    "cannot open assistant panel while `show_ai_features` is false".to_owned(),
                );
            }
            if ui.assistant.panel_open != open {
                ui.toggle_assistant_panel();
            }
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "configure_assistant" => {
            if !ui.show_ai_features {
                return Err("AI features are disabled".to_owned());
            }
            if let Some(raw_provider) = params.get("provider").and_then(Value::as_str) {
                let provider = match raw_provider.trim().to_ascii_lowercase().as_str() {
                    "openai" | "openai_compatible" | "openai-compatible" => {
                        ProviderKind::OpenAiCompatible
                    }
                    "anthropic" => ProviderKind::Anthropic,
                    other => return Err(format!("unknown assistant provider `{other}`")),
                };
                ui.assistant.session.config.provider = provider;
            }
            if let Some(url) = params.get("endpoint_url").and_then(Value::as_str) {
                ui.assistant.session.config.endpoint_url = url.to_owned();
            }
            if let Some(model) = params.get("model").and_then(Value::as_str) {
                ui.assistant.session.config.model = model.to_owned();
            }
            if let Some(review) = params.get("review_before_apply").and_then(Value::as_bool) {
                ui.set_ai_review_before_apply(review)?;
            }
            if params
                .get("clear_api_key")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                ui.delete_assistant_api_key();
            } else if let Some(key) = params.get("api_key").and_then(Value::as_str) {
                ui.save_assistant_api_key(SecretString::new(key));
            }
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "assistant_send" => {
            let prompt = params
                .get("prompt")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `prompt` for `assistant_send`".to_owned())?;
            ui.assistant.prompt_draft = prompt.to_owned();
            let request_id = ui.send_assistant_prompt()?;
            Ok(json!({
                "request_id": request_id,
                "busy": ui.assistant.is_busy(),
            }))
        }
        "assistant_stop" => {
            ui.stop_assistant_turn();
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "assistant_clear" => {
            ui.clear_assistant_chat();
            serde_json::to_value(snapshot_ui(ui)).map_err(|e| e.to_string())
        }
        "execute" => {
            let command = params
                .get("command")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `command` for `execute`".to_owned())?;
            let inner = params.get("params").unwrap_or(&Value::Null);
            let res = ui
                .session
                .execute(command, inner)
                .map_err(|e| e.to_string())?;
            ui.sync_from_revision();
            Ok(res)
        }
        other => Err(format!("unknown bridge command `{other}`")),
    }
}

#[derive(Debug, Default)]
struct BridgeChannel {
    pending: Vec<(String, Value)>,
    latest_snapshot: Option<WebStatusSnapshot>,
    last_result: Option<Value>,
    egui_ctx: Option<egui::Context>,
}

/// Thread-safe command queue and snapshot channel shared between JS exports and `WebApp`.
#[derive(Debug, Clone, Default)]
pub struct SharedBridge {
    inner: Arc<Mutex<BridgeChannel>>,
}

impl SharedBridge {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.egui_ctx = Some(ctx);
        }
    }

    pub fn enqueue(&self, cmd: String, params: Value) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.pending.push((cmd, params));
            if let Some(ctx) = guard.egui_ctx.as_ref() {
                ctx.request_repaint();
            }
        }
    }

    #[must_use]
    pub fn drain_commands(&self) -> Vec<(String, Value)> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut guard.pending)
    }

    pub fn publish_snapshot(&self, snap: WebStatusSnapshot) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.latest_snapshot = Some(snap);
        }
    }

    #[must_use]
    pub fn latest_snapshot(&self) -> Option<WebStatusSnapshot> {
        self.inner
            .lock()
            .ok()
            .and_then(|guard| guard.latest_snapshot.clone())
    }

    pub fn publish_result(&self, result: Value) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.last_result = Some(result);
        }
    }

    #[must_use]
    pub fn last_result(&self) -> Option<Value> {
        self.inner
            .lock()
            .ok()
            .and_then(|guard| guard.last_result.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_commands_switch_samples_themes_palettes_panels_and_export_state() -> Result<(), String>
    {
        let mut ui = FerroSchemUi::new();

        apply_bridge_command(&mut ui, "load_sample", &json!({ "id": "divider_fsch" }))?;
        apply_bridge_command(&mut ui, "set_theme", &json!({ "theme": "ferro_light" }))?;
        apply_bridge_command(&mut ui, "set_palette", &json!({ "palette": "paper" }))?;
        apply_bridge_command(
            &mut ui,
            "set_panels",
            &json!({ "browser_collapsed": true, "inspector_collapsed": true }),
        )?;
        apply_bridge_command(&mut ui, "toggle_grid", &json!({ "show": false }))?;

        let snap = snapshot_ui(&ui);
        assert_eq!(snap.document_name.as_deref(), Some("divider.fsch"));
        assert_eq!(snap.theme, "ferro_light");
        assert_eq!(snap.palette, "paper");
        assert!(snap.browser_collapsed);
        assert!(snap.inspector_collapsed);
        assert!(!snap.show_grid);

        let err = apply_bridge_command(&mut ui, "zoom", &json!({ "factor": -1.0 }));
        assert!(err.is_err());
        Ok(())
    }

    #[test]
    fn shared_bridge_queues_and_drains_commands_without_panicking() {
        let bridge = SharedBridge::new();
        bridge.enqueue("fit".to_owned(), json!({}));
        bridge.enqueue("set_theme".to_owned(), json!({ "theme": "gruvbox" }));

        let drained = bridge.drain_commands();
        assert_eq!(drained.len(), 2);
        assert!(bridge.drain_commands().is_empty());

        let ui = FerroSchemUi::new();
        bridge.publish_snapshot(snapshot_ui(&ui));
        assert!(bridge.latest_snapshot().is_some());

        bridge
            .publish_result(json!({ "ok": true, "command": "net.list", "result": { "nets": [] } }));
        let res = bridge.last_result();
        assert_eq!(
            res.as_ref()
                .and_then(|v| v.get("command"))
                .and_then(Value::as_str),
            Some("net.list")
        );
    }

    #[test]
    fn web_platform_handler_opens_spice_preview_and_drains_file_intents() {
        let mut ui = FerroSchemUi::new();
        let mut assistant_host = WebAssistantHost::new();
        let mut file_host = WebFileIoHost::new();

        ui.request_export_spice();
        handle_web_platform_requests_with_hosts(&mut ui, &mut assistant_host, &mut file_host);
        assert!(ui.pending_platform_requests().is_empty());
        assert_eq!(file_host.pump_events(&mut ui), 1);
        assert!(ui.show_spice_preview);
        assert!(
            ui.spice_preview
                .as_deref()
                .is_some_and(|s| s.contains("R1"))
        );

        ui.request_open_file();
        handle_web_platform_requests_with_hosts(&mut ui, &mut assistant_host, &mut file_host);
        assert!(ui.pending_platform_requests().is_empty());
        assert_eq!(file_host.pump_events(&mut ui), 1);
        assert!(ui.last_command_error.is_some());
    }

    #[test]
    fn bridge_assistant_commands_gate_features_and_never_expose_api_key() -> Result<(), String> {
        let mut ui = FerroSchemUi::new();
        assert!(!snapshot_ui(&ui).show_ai_features);
        assert!(
            apply_bridge_command(&mut ui, "set_assistant_panel", &json!({ "open": true })).is_err()
        );

        apply_bridge_command(&mut ui, "set_ai_features", &json!({ "enabled": true }))?;
        apply_bridge_command(&mut ui, "set_assistant_panel", &json!({ "open": true }))?;
        let configured = apply_bridge_command(
            &mut ui,
            "configure_assistant",
            &json!({
                "provider": "anthropic",
                "endpoint_url": "https://api.anthropic.com/v1/messages",
                "model": "claude-sonnet",
                "api_key": "sk-ant-never-leak-to-bridge",
                "review_before_apply": true,
            }),
        )?;
        assert!(!configured.to_string().contains("sk-ant-never-leak"));

        let snap = snapshot_ui(&ui);
        assert!(snap.show_ai_features);
        assert!(snap.assistant_panel_open);
        assert!(snap.assistant_has_key);
        assert!(snap.ai_review_before_apply);

        let sent =
            apply_bridge_command(&mut ui, "assistant_send", &json!({ "prompt": "List nets" }))?;
        assert_eq!(sent.get("busy").and_then(Value::as_bool), Some(true));
        assert!(snapshot_ui(&ui).assistant_busy);

        apply_bridge_command(&mut ui, "assistant_stop", &json!({}))?;
        assert!(!snapshot_ui(&ui).assistant_busy);

        apply_bridge_command(&mut ui, "assistant_clear", &json!({}))?;
        assert_eq!(snapshot_ui(&ui).assistant_message_count, 0);
        Ok(())
    }
}
