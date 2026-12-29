// SPDX-License-Identifier: GPL-3.0-or-later
//! Host-agnostic JS↔WASM command bridge, [`WebHosts`] bundle, and state snapshot
//! helpers for `lunarschem-web`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use lunarschem_assistant::{ProviderKind, SecretString};
use lunarschem_render::ViewportRect;
use lunarschem_ui_egui::{
    ActiveTool, AppView, CanvasPerfStats, CodeFontFamily, HomeSection, LunarSchemUi, PanelId,
    PersistenceStatus, PlatformRequest, ScriptLang, SimRunStatus, UiFontFamily, UiRubberbandMode,
    UiThemeId, WaveformViewMode, WebBridgeHealth, WebSimBackendMode, builtin_samples,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::assistant_web::WebAssistantHost;
use crate::file_io::{
    MAX_OPEN_BATCH_FILES, MAX_WEB_FILE_BYTES, WebFileEvent, WebFileIoHost, WebOpenSource,
    WebPickedFile,
};
use crate::library_web::{MAX_WEB_LIB_MODELS, MAX_WEB_LIB_SYMBOLS, WebLibraryHost};
use crate::panel_bridge::{
    WebPanelState, WebPinnedPanel, panel_states, pin_panel, pinned_states, set_open, set_panel,
    set_pinned_panel,
};
use crate::pwa::{
    WebRuntimeProbe, derive_persistence_status, derive_web_environment_status,
    should_warn_before_unload,
};
use crate::served::ServedHost;
use crate::sim_web::{DEFAULT_SIM_BRIDGE_URL, RunIds, WebSimHost};
use crate::storage::WebStorageHost;

/// Bundled platform hosts owned by the `lunarschem-web` runner and tests.
#[derive(Default)]
pub struct WebHosts {
    pub assistant: WebAssistantHost,
    pub file: WebFileIoHost,
    pub library: WebLibraryHost,
    pub sim: WebSimHost,
    pub storage: WebStorageHost,
    pub runtime_probe: WebRuntimeProbe,
    /// The computer that serves the page; none for the web app on its own.
    pub served: Option<ServedHost>,
}

impl WebHosts {
    /// Construct fresh ephemeral/browser hosts.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Start with the computer that serves the page once the browser's own record is read, and
    /// bring its answers into `ui`.
    pub fn pump_served(&mut self, ui: &mut LunarSchemUi) -> usize {
        let Some(served) = self.served.as_mut() else {
            return 0;
        };
        if !served.is_started() {
            if !self.storage.is_bootstrap_complete() {
                return 0;
            }
            served.start(ui, std::mem::take(&mut self.storage.reopen));
        }
        served.pump(ui, &mut self.library)
    }

    /// Attach an `egui::Context` to all async host channels so settled callbacks wake the UI.
    pub fn set_context(&self, ctx: egui::Context) {
        self.assistant.set_context(ctx.clone());
        self.file.set_context(ctx.clone());
        self.library.set_context(ctx.clone());
        self.sim.set_context(ctx.clone());
        self.storage.set_context(ctx.clone());
        self.runtime_probe.set_context(ctx);
    }
}

/// Axis-aligned pixel rectangle exported to JS automation (`window.lunarschem.state()`).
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

/// Complete serializable snapshot of the live Web IDE for Tier 3 browser verification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebStatusSnapshot {
    pub view: String,
    pub home_section: String,
    pub document_name: Option<String>,
    pub document_kind: String,
    pub theme: String,
    pub palette: String,
    pub ui_font: String,
    pub code_font: String,
    pub ui_font_size: f32,
    pub code_font_size: f32,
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
    pub pin_count: usize,
    pub revision: u64,
    pub history_len: usize,
    pub history_cursor: usize,
    pub tab_count: usize,
    pub dirty: bool,
    pub pending_close_tab: Option<String>,
    pub toast_error: Option<String>,
    pub storage_bootstrap_complete: bool,
    pub storage_pending_save: bool,
    pub storage_recovered_corrupt: usize,
    pub storage_error: Option<String>,
    pub persistence_status: Option<String>,
    pub env_runtime: String,
    pub env_ngspice_status: String,
    pub env_openvaf_status: String,
    pub cached_symbol_count: usize,
    pub imported_library_count: usize,
    pub imported_library_symbol_count: usize,
    pub component_picker_open: bool,
    pub waveform_mode: String,
    pub sim_has_results: bool,
    pub sim_stale: bool,
    pub sim_drawer_open: bool,
    pub sim_running: bool,
    pub sim_status: String,
    pub sim_save_currents: bool,
    pub sim_show_op_badges: bool,
    pub sim_op_voltage_count: usize,
    pub sim_backend_mode: String,
    pub sim_bridge_url: String,
    pub sim_bridge_has_token: bool,
    pub sim_bridge_health: String,
    pub waveform_pane_count: usize,
    pub waveform_traces: Vec<String>,
    pub waveform_pane_traces: Vec<Vec<String>>,
    pub waveform_pane_weights: Vec<f32>,
    pub waveform_can_undo: bool,
    pub waveform_can_redo: bool,
    pub waveform_x_range: Option<(f64, f64)>,
    pub waveform_cursors_enabled: bool,
    pub waveform_y_cursors_enabled: bool,
    pub waveform_shortcuts_open: bool,
    pub waveform_auto_line_styles: bool,
    pub waveform_thick_traces: bool,
    pub waveform_large_targets: bool,
    pub waveform_theme: String,
    pub waveform_active_plot: usize,
    pub waveform_overlay_plots: Vec<usize>,
    pub waveform_overlay_count: usize,
    pub sim_corner_count: usize,
    pub recent_count: usize,
    pub before_unload_warn: bool,
    pub online: bool,
    pub canvas_rect: Option<WebRect>,
    pub unoccluded_rect: Option<WebRect>,
    pub assistant_panel_rect: Option<WebRect>,
    pub netlist_preview_rect: Option<WebRect>,
    pub component_picker_rect: Option<WebRect>,
    pub waveform_rect: Option<WebRect>,
    pub script_console_open: bool,
    pub script_console_collapsed: bool,
    pub script_console_lang: String,
    pub script_console_log_count: usize,
    pub script_console_rect: Option<WebRect>,
    pub panels: BTreeMap<String, WebPanelState>,
    pub pinned_panels: Vec<WebPinnedPanel>,
    pub highlighted_nets: Vec<String>,
    pub rubberband_mode: String,
    pub clipboard_present: bool,
    pub erc_error_count: Option<usize>,
    pub erc_warning_count: Option<usize>,
    pub canvas_stats: CanvasPerfStats,
    pub workspace_root: Option<String>,
    pub workspace_files: Vec<String>,
    pub workspace_dirs: Vec<String>,
    pub workspace_extra_folders: Vec<String>,
    pub quick_open_open: bool,
    pub registered_controls: Vec<String>,
    /// Where each control was laid out in the last frame, by id, in CSS pixels. A control can be
    /// laid out but scrolled away or covered, so a rect does not prove that it is visible.
    pub control_rects: BTreeMap<String, WebRect>,
}

/// Capture a JSON-serializable [`WebStatusSnapshot`] from [`LunarSchemUi`] and [`WebHosts`].
#[must_use]
pub fn snapshot_ui(ui: &LunarSchemUi, hosts: &WebHosts, online: bool) -> WebStatusSnapshot {
    let view = match ui.view {
        AppView::Home => "home",
        AppView::Workspace => "workspace",
    }
    .to_owned();

    let home_section = match ui.home_section {
        HomeSection::Start => "start",
        HomeSection::Recents => "recents",
        HomeSection::Examples => "examples",
        HomeSection::Libraries => "libraries",
        HomeSection::Workspace => "workspace",
        HomeSection::Environment => "environment",
        HomeSection::Preferences => "preferences",
        HomeSection::Shortcuts => "shortcuts",
        HomeSection::About => "about",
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
    } else if let Some(idx) = sel.lines.first() {
        format!("line:{idx}")
    } else if let Some(idx) = sel.rects.first() {
        format!("rect:{idx}")
    } else if let Some(idx) = sel.arcs.first() {
        format!("arc:{idx}")
    } else if let Some(idx) = sel.polygons.first() {
        format!("polygon:{idx}")
    } else if let Some(idx) = sel.texts.first() {
        format!("text:{idx}")
    } else {
        "none".to_owned()
    };
    let hist = ui.session.history();
    let active_tool = match ui.active_tool {
        ActiveTool::Select => "select",
        ActiveTool::BoxSelect => "box_select",
        ActiveTool::Wire => "wire",
        ActiveTool::Place => "place",
        ActiveTool::Paste => "paste",
        ActiveTool::Move => "move",
        ActiveTool::Probe => "probe",
        ActiveTool::DrawPin => "draw_pin",
        ActiveTool::DrawLine => "draw_line",
        ActiveTool::DrawRect => "draw_rect",
        ActiveTool::DrawArc => "draw_arc",
        ActiveTool::DrawPolygon => "draw_polygon",
        ActiveTool::DrawText => "draw_text",
    }
    .to_owned();
    let document_kind = if ui.session.document.as_symbol().is_some() {
        "symbol"
    } else {
        "schematic"
    }
    .to_owned();
    let (wire_count, instance_count) = ui
        .session
        .document
        .as_schematic()
        .map_or((0, 0), |s| (s.wires.len(), s.instances.len()));
    let pin_count = ui.session.document.as_symbol().map_or(0, |s| s.pins.len());

    let typo = ui.typography.sanitized();
    WebStatusSnapshot {
        view,
        home_section,
        document_name: ui.session.document_name.clone(),
        document_kind,
        theme: ui.theme_id.slug().to_owned(),
        palette: ui.palette_preset.as_str().to_owned(),
        ui_font: typo.ui_font.slug().to_owned(),
        code_font: typo.code_font.slug().to_owned(),
        ui_font_size: typo.ui_size,
        code_font_size: typo.code_size,
        zoom: ui.camera.zoom,
        offset_x: ui.camera.offset.x,
        offset_y: ui.camera.offset.y,
        show_grid: ui.show_grid,
        show_pins: ui.show_pins,
        hidden_layers: ui.hidden_layers.iter().map(|r| format!("{r:?}")).collect(),
        browser_collapsed: ui.panels.browser.collapsed,
        inspector_collapsed: ui.panels.inspector.collapsed,
        show_ai_features: ui.show_ai_features,
        assistant_panel_open: ui.panels.assistant.open,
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
        pin_count,
        revision: ui.session.revision(),
        history_len: hist.len(),
        history_cursor: hist.cursor(),
        tab_count: ui.tab_count(),
        dirty: ui.is_active_dirty(),
        pending_close_tab: ui.pending_tab_close.as_ref().map(|p| p.title.clone()),
        toast_error: ui.last_error().map(str::to_owned),
        storage_bootstrap_complete: hosts.storage.is_bootstrap_complete(),
        storage_pending_save: hosts.storage.has_pending_save(),
        storage_recovered_corrupt: hosts.storage.recovered_corrupt_records(),
        storage_error: hosts.storage.last_storage_error().map(str::to_owned),
        persistence_status: ui
            .persistence_status
            .as_ref()
            .map(PersistenceStatus::status_slug)
            .map(str::to_owned),
        env_runtime: ui.env_status.runtime.slug().to_owned(),
        env_ngspice_status: ui.env_status.ngspice.slug().to_owned(),
        env_openvaf_status: ui.env_status.openvaf.slug().to_owned(),
        cached_symbol_count: hosts.file.cached_symbol_count(),
        imported_library_count: hosts.library.bundle_count(),
        imported_library_symbol_count: hosts.library.total_symbol_count(),
        component_picker_open: ui.component_picker.open,
        waveform_mode: ui.waveform_mode().slug().to_owned(),
        sim_has_results: ui.session.sim_dataset().is_some(),
        sim_stale: ui.session.is_sim_stale(),
        // For the active document, wherever its Sim Setup is.
        sim_drawer_open: ui.panel_open_here(PanelId::SimSetup),
        sim_running: matches!(ui.sim_ui.status, SimRunStatus::Running { .. }),
        sim_status: match &ui.sim_ui.status {
            SimRunStatus::Idle => "idle".to_owned(),
            SimRunStatus::Running { .. } => "running".to_owned(),
            SimRunStatus::Completed { summary, .. } => format!("completed:{summary}"),
            SimRunStatus::Failed { message } => format!("failed:{message}"),
            SimRunStatus::Stopped { summary } => format!("stopped:{summary}"),
        },
        sim_save_currents: ui.sim_ui.save_currents,
        sim_show_op_badges: ui.sim_ui.show_op_badges,
        sim_op_voltage_count: ui.sim_ui.cached_op_voltages.len(),
        sim_backend_mode: ui
            .web_sim
            .as_ref()
            .map_or(WebSimBackendMode::InBrowserWasm, |c| c.mode)
            .slug()
            .to_owned(),
        sim_bridge_url: ui.web_sim.as_ref().map_or_else(
            || DEFAULT_SIM_BRIDGE_URL.to_owned(),
            |c| c.bridge_url.clone(),
        ),
        sim_bridge_has_token: ui
            .web_sim
            .as_ref()
            .is_some_and(|c| !c.bridge_token.trim().is_empty()),
        sim_bridge_health: ui.web_sim.as_ref().map_or_else(
            || WebBridgeHealth::Unknown.status_slug(),
            |c| c.bridge_health.status_slug(),
        ),
        waveform_pane_count: ui.waveform_ui.panes.len(),
        waveform_traces: ui
            .waveform_ui
            .panes
            .iter()
            .flat_map(|p| p.traces.iter().map(|t| t.expr.clone()))
            .collect(),
        waveform_pane_traces: ui
            .waveform_ui
            .panes
            .iter()
            .map(|p| p.traces.iter().map(|t| t.expr.clone()).collect())
            .collect(),
        waveform_pane_weights: ui
            .waveform_ui
            .panes
            .iter()
            .map(|p| p.height_weight)
            .collect(),
        waveform_can_undo: ui.waveform_ui.can_undo(),
        waveform_can_redo: ui.waveform_ui.can_redo(),
        waveform_x_range: ui.waveform_ui.x_range,
        waveform_cursors_enabled: ui.waveform_ui.cursors_enabled,
        waveform_y_cursors_enabled: ui.waveform_ui.extras.y_cursors.is_some(),
        waveform_shortcuts_open: ui.waveform_ui.extras.show_shortcuts_help,
        waveform_auto_line_styles: ui.waveform_ui.auto_line_styles,
        waveform_thick_traces: ui.waveform_ui.thick_traces,
        waveform_large_targets: ui.waveform_ui.large_targets,
        waveform_theme: ui.waveform_ui.theme_choice.slug().to_owned(),
        waveform_active_plot: ui.waveform_ui.active_plot_idx,
        waveform_overlay_plots: ui
            .session
            .sim_dataset()
            .map_or_else(Vec::new, |ds| ui.waveform_ui.effective_overlay_plots(ds)),
        waveform_overlay_count: ui
            .session
            .sim_dataset()
            .map_or(0, |ds| ui.waveform_ui.effective_overlay_plots(ds).len()),
        sim_corner_count: ui.sim_ui.corners.len(),
        recent_count: ui.recent_docs.len(),
        before_unload_warn: should_warn_before_unload(ui, &hosts.storage),
        online,
        canvas_rect: ui.last_layout.canvas_rect.map(WebRect::from),
        unoccluded_rect: ui.last_layout.unoccluded_rect.map(WebRect::from),
        assistant_panel_rect: ui.last_layout.assistant_panel_rect.map(WebRect::from),
        netlist_preview_rect: ui.last_layout.netlist_preview_rect.map(WebRect::from),
        component_picker_rect: ui.last_layout.component_picker_rect.map(WebRect::from),
        waveform_rect: ui.last_layout.waveform_rect.map(WebRect::from),
        script_console_open: ui.panels.script_console.open,
        script_console_collapsed: ui.panels.script_console.collapsed,
        script_console_lang: ui.script_console.lang.as_str().to_owned(),
        script_console_log_count: ui.script_console.log.len(),
        script_console_rect: ui.last_layout.script_console_rect.map(WebRect::from),
        panels: panel_states(ui),
        pinned_panels: pinned_states(ui),
        highlighted_nets: ui.session.highlighted_nets().keys().cloned().collect(),
        rubberband_mode: ui.rubberband_mode.as_str().to_owned(),
        clipboard_present: ui.clipboard_snippet.is_some()
            || ui.session.clipboard_snippet().is_some(),
        erc_error_count: ui.erc_panel.report.as_ref().map(|r| r.error_count),
        erc_warning_count: ui.erc_panel.report.as_ref().map(|r| r.warning_count),
        canvas_stats: ui.last_canvas_stats,
        workspace_root: ui.workspace_ui.root.clone(),
        workspace_files: ui.workspace_ui.files.clone(),
        workspace_dirs: ui.workspace_ui.dirs.clone(),
        workspace_extra_folders: ui
            .workspace_ui
            .extra_folders
            .iter()
            .map(|e| e.root.clone())
            .collect(),
        quick_open_open: ui.workspace_ui.quick_open.open,
        registered_controls: ui.last_layout.registered_controls.iter().cloned().collect(),
        control_rects: ui
            .last_layout
            .control_rects
            .iter()
            .map(|(id, rect)| (id.clone(), WebRect::from(*rect)))
            .collect(),
    }
}

/// Drain [`PlatformRequest`] intents in the web runner, routing file intents to
/// [`WebFileIoHost`], recent-file loads to [`WebStorageHost`], and BYOA assistant requests
/// to [`WebAssistantHost`].
pub fn handle_web_platform_requests(ui: &mut LunarSchemUi, hosts: &mut WebHosts) {
    for req in ui.drain_platform_requests() {
        let req = match hosts.served.as_mut() {
            Some(served) => match served.take(ui, req) {
                Some(req) => req,
                None => continue,
            },
            None => req,
        };
        match req {
            PlatformRequest::ExportNetlistDialog {
                format,
                suggested_name,
                content,
            } => {
                ui.netlist_preview.format = format;
                ui.netlist_preview.text = Some(content.clone());
                ui.open_panel(PanelId::Netlist);
                ui.netlist_preview.is_error = false;
                hosts
                    .file
                    .dispatch_export_netlist(format, suggested_name, content);
            }
            PlatformRequest::DownloadCopy { name, bytes } => {
                let mime = "application/octet-stream".to_owned();
                hosts.file.dispatch_download_bytes(name, mime, bytes);
            }
            PlatformRequest::DeleteStoredDesign { id } => hosts.storage.delete_design(ui, &id),
            PlatformRequest::ExportXschem(export) => match export.zip() {
                Ok(bytes) => {
                    let name = format!("{}.zip", export.folder());
                    ui.finish_xschem_export(&export, &name);
                    hosts
                        .file
                        .dispatch_download_bytes(name, "application/zip".to_owned(), bytes);
                }
                Err(err) => ui.report_error(err),
            },
            PlatformRequest::OpenFileDialog => {
                hosts.file.dispatch_open_dialog();
            }
            PlatformRequest::ImportLibraryFolder => {
                hosts.library.request_import_folder();
            }
            PlatformRequest::OpenRecent { id } => {
                match crate::files::workspace_web::open_workspace_design(
                    ui,
                    &hosts.library,
                    &hosts.file,
                    &id,
                ) {
                    Some(Err(err)) => ui.report_error(err),
                    Some(Ok(())) => {}
                    None => hosts.storage.request_open_recent(ui, id),
                }
            }
            PlatformRequest::SaveFile {
                save_id,
                tab_id,
                path,
                text,
                sheets,
                replace,
                ..
            } => {
                // Every sheet of the design goes with it there.
                if ui.saves_in_browser() && !hosts.file.has_file_handle(tab_id) {
                    let (ids, file) = ((tab_id, save_id), (path, text));
                    hosts.storage.save_design(ui, ids, file, replace);
                    continue;
                }
                // As for Save As: the sheets follow once the design is written.
                hosts.file.hold_sheets(save_id, sheets);
                hosts.file.dispatch_save_file(tab_id, save_id, path, text);
            }
            PlatformRequest::SaveFileAsDialog {
                save_id,
                tab_id,
                suggested_name,
                is_symbol,
                sheets,
            } => {
                if ui.saves_in_browser() {
                    ui.ask_browser_name(tab_id, save_id, &suggested_name);
                    continue;
                }
                // Written only once the dialog is confirmed (see `pump_events`).
                hosts.file.hold_sheets(save_id, sheets);
                hosts
                    .file
                    .dispatch_save_as(ui, tab_id, save_id, suggested_name, is_symbol);
            }
            PlatformRequest::AssistantHttp {
                request_id,
                request,
            } => {
                hosts.assistant.dispatch_http(request_id, request);
            }
            // A browser starts no programs, so this only tells the model so, at once.
            PlatformRequest::AssistantRun { request_id, run } => {
                if let Some(run) = run.take() {
                    ui.handle_assistant_run(request_id, run.run());
                }
            }
            PlatformRequest::AssistantRunStop => {}
            PlatformRequest::AssistantDetectLocal { request_id } => {
                hosts.assistant.detect_local(request_id);
            }
            // Coding assistants run as programs on the user's computer; the
            // browser cannot start one, and the panel shows no Start button.
            PlatformRequest::AssistantAgentStart { .. }
            | PlatformRequest::AssistantAgentPrompt { .. }
            | PlatformRequest::AssistantAgentSetModel { .. } => {
                ui.handle_agent_events(vec![lunarschem_assistant::acp::AcpEvent::Stopped(
                    "coding assistants run only in the desktop app".to_owned(),
                )]);
            }
            PlatformRequest::AssistantAgentCancel
            | PlatformRequest::AssistantAgentPermission { .. }
            | PlatformRequest::AssistantAgentFormAnswer { .. }
            | PlatformRequest::AssistantAgentStop => {}
            PlatformRequest::AssistantSecretLoad { slot } => {
                match hosts.assistant.load_secret(&slot) {
                    Ok(secret) => ui.set_assistant_secret_loaded(&slot, secret),
                    Err(err) => ui.set_assistant_secret_failed(&slot, err),
                }
            }
            PlatformRequest::AssistantSecretSave { slot, secret } => {
                if let Err(err) = hosts.assistant.save_secret(&slot, &secret) {
                    ui.assistant.last_error = Some(err);
                }
            }
            PlatformRequest::AssistantSecretDelete { slot } => {
                if let Err(err) = hosts.assistant.delete_secret(&slot) {
                    ui.assistant.last_error = Some(err);
                }
            }
            PlatformRequest::RunSimulation {
                run_id,
                tab_id,
                deck,
                timeout_ms,
                spiceinit,
                spiceinit_wasm,
                cosim,
                working_dir,
            } => {
                hosts
                    .sim
                    .set_working_dir(working_dir.filter(|_| hosts.served.is_some()));
                // Verilog and VHDL blocks are built by the Local Bridge.
                hosts.sim.dispatch_run_with_blocks(
                    ui,
                    &hosts.library,
                    RunIds { run_id, tab_id },
                    deck,
                    timeout_ms,
                    (spiceinit, spiceinit_wasm),
                    cosim,
                );
            }
            PlatformRequest::CancelSimulation { run_id, .. } => {
                hosts.sim.dispatch_cancel(run_id);
            }
            // Checks and digital runs in the browser go to the Local Bridge.
            PlatformRequest::RunHdl {
                run_id,
                tab_id,
                lint,
                request,
            } => {
                hosts
                    .sim
                    .dispatch_hdl(ui, RunIds { run_id, tab_id }, lint, &request);
            }
            PlatformRequest::RunLayoutFlow { run_id, .. } => {
                let answer = "Layouts are made by the desktop app".to_owned();
                ui.deliver_layout_flow(run_id, Err(answer));
            }
            PlatformRequest::CancelLayoutFlow { .. } => {}
            PlatformRequest::CancelHdl { run_id } => {
                hosts.sim.dispatch_cancel(run_id);
            }
            // A page cannot fetch from other sites, so the Local Bridge does it.
            PlatformRequest::ModelFetch { job } => {
                hosts.sim.dispatch_model_fetch(ui, &job);
            }
            PlatformRequest::OpenHdlFilesDialog => {
                hosts.file.dispatch_open_hdl_dialog();
            }
            // A browser cannot start Magic, KLayout or Netgen; the Local Bridge does.
            PlatformRequest::RunLayoutCheck {
                run_id,
                tab_id,
                check,
            } => {
                hosts
                    .sim
                    .dispatch_layout_check(ui, RunIds { run_id, tab_id }, &check);
            }
            PlatformRequest::CancelLayoutCheck { run_id } => {
                hosts.sim.cancel_layout_check(run_id);
            }
            PlatformRequest::OpenLayoutDialog => {
                hosts.file.dispatch_open_layout_dialog();
            }
            PlatformRequest::OpenCellFileDialog { tab_id } => {
                hosts.file.dispatch_open_cell_file_dialog(tab_id);
            }
            // The PDK is on the computer of the Local Bridge.
            PlatformRequest::ReadCells { tab_id, read } => {
                hosts.sim.dispatch_cells(ui, tab_id, read);
            }
            // A download: the browser picks the folder and does not say what became of the file.
            PlatformRequest::SaveLayout {
                save_id,
                tab_id,
                suggested_name,
                ..
            } => match ui.layout_to_write(tab_id, save_id, &suggested_name) {
                Ok(bytes) => {
                    hosts.file.dispatch_download_bytes(
                        suggested_name.clone(),
                        "application/octet-stream".to_owned(),
                        bytes,
                    );
                    ui.finish_layout_download(tab_id, save_id, &suggested_name);
                }
                Err(err) => {
                    ui.abandon_layout_save(tab_id, save_id);
                    ui.report_error(err);
                }
            },
            PlatformRequest::OpenWaveformsDialog => {
                hosts.file.dispatch_open_waveforms_dialog();
            }
            PlatformRequest::OpenModelFileDialog => {
                hosts.file.dispatch_open_model_dialog();
            }
            PlatformRequest::StoreDownloadedModels { models } => {
                hosts.storage.store_downloaded_models(&models);
            }
            PlatformRequest::LoadHdlProject { .. } => {
                ui.report_error(
                    "Project sources are read by the desktop app; open the files instead",
                );
            }
            PlatformRequest::SaveSource {
                save_id,
                tab_id,
                suggested_name,
                text,
                ..
            } => {
                hosts.file.dispatch_download_bytes(
                    suggested_name.clone(),
                    "text/plain".to_owned(),
                    text.into_bytes(),
                );
                ui.finish_source_download(tab_id, save_id, &suggested_name);
            }
            PlatformRequest::SaveBlockSymbol { name, text, .. } => {
                hosts.file.dispatch_download_bytes(
                    name,
                    "text/plain".to_owned(),
                    text.into_bytes(),
                );
            }
            PlatformRequest::TestSimBridge { url } => {
                let token = ui
                    .web_sim
                    .as_ref()
                    .map(|cfg| cfg.bridge_token.trim().to_owned())
                    .unwrap_or_default();
                hosts.sim.dispatch_health_check(url, token);
            }
            PlatformRequest::ImportRawFile { tab_id, append } => {
                hosts.file.dispatch_open_raw_dialog(tab_id, append);
            }
            PlatformRequest::ExportRawFile {
                suggested_name,
                bytes,
            } => {
                hosts.file.dispatch_download_bytes(
                    suggested_name,
                    "application/octet-stream".to_owned(),
                    bytes,
                );
            }
            PlatformRequest::ChatStore(request) => {
                hosts.storage.handle_chat_request(ui, request);
            }
            PlatformRequest::ExportChatMarkdown {
                suggested_name,
                text,
            } => {
                hosts.file.dispatch_download_bytes(
                    suggested_name,
                    "text/markdown".to_owned(),
                    text.into_bytes(),
                );
            }
            PlatformRequest::ExportPlotImage {
                suggested_name,
                mime,
                bytes,
            } => {
                hosts
                    .file
                    .dispatch_download_bytes(suggested_name, mime, bytes);
            }
            PlatformRequest::OpenScriptFileDialog => {
                hosts.file.dispatch_open_script_dialog();
            }
            PlatformRequest::RunPythonScript { run_id, .. } => {
                ui.deliver_python_script_result(
                    run_id,
                    Err(
                        "Python scripts are not supported in the Web IDE; use sandboxed Lua instead"
                            .to_owned(),
                    ),
                );
            }
            PlatformRequest::CancelPythonScript { .. } => {}
            PlatformRequest::OpenWorkspaceDialog | PlatformRequest::OpenWorkspace { .. } => {
                // The browser can only read a folder the user picks again.
                hosts.library.request_open_workspace();
            }
            PlatformRequest::AddWorkspaceFolderDialog => {
                hosts.library.request_attach_workspace_folder();
            }
            PlatformRequest::OpenWorkspaceFile { root, rel_path } => {
                let full = format!("{}/{}", root.trim_end_matches('/'), rel_path);
                match crate::files::workspace_web::open_workspace_design(
                    ui,
                    &hosts.library,
                    &hosts.file,
                    &full,
                ) {
                    Some(Ok(())) => {}
                    Some(Err(err)) => ui.report_error(err),
                    None => {
                        let kind =
                            lunarschem_ui_egui::workspace::WorkspaceFileKind::classify(&rel_path);
                        match kind {
                            lunarschem_ui_egui::workspace::WorkspaceFileKind::Config => {
                                ui.view = AppView::Home;
                                ui.home_section = HomeSection::Workspace;
                            }
                            _ => ui.toasts.push(
                                lunarschem_ui_egui::Severity::Info,
                                format!("Opening `{rel_path}` directly requires the desktop app."),
                            ),
                        }
                    }
                }
            }
            PlatformRequest::RefreshWorkspaceFiles { .. }
            | PlatformRequest::PickNewWorkspaceParentDir
            | PlatformRequest::BrowseToolPath { .. }
            | PlatformRequest::LinkCommandLine
            | PlatformRequest::SaveWorkspaceSession { .. } => {}
            PlatformRequest::SearchWorkspace { query, .. } => {
                crate::files::workspace_web::search_workspace(ui, &hosts.library, &query);
            }
            PlatformRequest::CreateNewWorkspace { .. } => {
                if let Err(message) = ui.finish_new_workspace(Err(
                    "Creating a workspace folder requires the desktop app or `lunarschem-cli`."
                        .to_owned(),
                )) {
                    ui.report_error(message);
                }
            }
            PlatformRequest::SaveWorkspaceSetting { .. }
            | PlatformRequest::InitWorkspace { .. }
            | PlatformRequest::CreateWorkspaceFile { .. }
            | PlatformRequest::CreateWorkspaceDir { .. }
            | PlatformRequest::RenameWorkspaceEntry { .. }
            | PlatformRequest::DuplicateWorkspaceFile { .. }
            | PlatformRequest::DeleteWorkspaceEntry { .. }
            | PlatformRequest::WorkspaceClean { .. }
            | PlatformRequest::WorkspaceWriteLock { .. }
            | PlatformRequest::OpenWorkspaceInNewWindow { .. }
            | PlatformRequest::RevealInFileManager { .. }
            | PlatformRequest::OpenInTerminal { .. }
            | PlatformRequest::BrowseWorkspaceFolderSetting { .. } => {
                ui.report_error(
                    "Writing workspace folders or running desktop programs requires the desktop app \
                     or `lunarschem-cli`."
                        .to_owned(),
                );
            }
            PlatformRequest::RefreshEnvironmentStatus => {
                hosts.runtime_probe.trigger_probe();
                if let Some(cfg) = ui.web_sim.as_ref()
                    && cfg.mode == WebSimBackendMode::LocalBridge
                {
                    ui.request_test_sim_bridge();
                } else {
                    ui.env_status.probing = hosts.runtime_probe.is_probing();
                }
            }
            PlatformRequest::InstallPdkPack { pack_id } => {
                if let Some(spec) = lunarschem_engine::find_pdk_pack(&pack_id) {
                    hosts
                        .library
                        .request_install_pdk_pack(spec.id, spec.web_url);
                } else {
                    let msg = format!("unknown PDK pack `{pack_id}`");
                    ui.set_pdk_pack_status(
                        &pack_id,
                        lunarschem_engine::PdkPackStatus::Error(msg.clone()),
                    );
                    ui.report_error(msg);
                }
            }
            PlatformRequest::RemovePdkPack { pack_id } => {
                hosts.library.remove_pdk_pack(ui, &pack_id);
            }
            PlatformRequest::RemoveLibrary { name } => {
                if lunarschem_engine::find_pdk_pack(&name).is_some() {
                    hosts.library.remove_pdk_pack(ui, &name);
                } else {
                    hosts.library.remove_bundle(ui, &name);
                }
            }
            // Histories go with the autosaved tabs here, so the per-file store
            // these name is a desktop one and is never asked for (ADR 0035).
            PlatformRequest::KeepHistory { .. }
            | PlatformRequest::LoadKeptHistory { .. }
            | PlatformRequest::ForgetKeptHistories => {}
        }
    }
}

fn snapshot_json(ui: &mut LunarSchemUi, hosts: &WebHosts, online: bool) -> Result<Value, String> {
    ui.persistence_status = Some(derive_persistence_status(&hosts.storage, online));
    let env = derive_web_environment_status(
        ui,
        &hosts.storage,
        &hosts.sim,
        online,
        hosts.runtime_probe.sw_active(),
        hosts.runtime_probe.worker_staged(),
        hosts.runtime_probe.is_probing(),
    );
    if env != ui.env_status {
        ui.set_environment_status(env);
    }
    serde_json::to_value(snapshot_ui(ui, hosts, online)).map_err(|e| e.to_string())
}

/// Apply one `window.lunarschem.dispatch(cmd, params)` call to [`LunarSchemUi`] and [`WebHosts`].
pub fn apply_bridge_command(
    ui: &mut LunarSchemUi,
    hosts: &mut WebHosts,
    online: bool,
    cmd: &str,
    params: &Value,
) -> Result<Value, String> {
    match cmd {
        "state" => snapshot_json(ui, hosts, online),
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
            snapshot_json(ui, hosts, online)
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
            snapshot_json(ui, hosts, online)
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
        "register_schematic" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `name` for `register_schematic`".to_owned())?;
            let text = params
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `text` for `register_schematic`".to_owned())?;
            ui.register_schematic_text(name, text)?;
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
            snapshot_json(ui, hosts, online)
        }
        "set_home_section" => {
            let section = params
                .get("section")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `section` for `set_home_section`".to_owned())?;
            ui.home_section = match section.trim().to_ascii_lowercase().as_str() {
                "start" => HomeSection::Start,
                "recents" => HomeSection::Recents,
                "examples" => HomeSection::Examples,
                "libraries" => HomeSection::Libraries,
                "workspace" => HomeSection::Workspace,
                "environment" => HomeSection::Environment,
                "preferences" => HomeSection::Preferences,
                "shortcuts" => HomeSection::Shortcuts,
                "about" => HomeSection::About,
                other => return Err(format!("unknown home section `{other}`")),
            };
            ui.view = AppView::Home;
            snapshot_json(ui, hosts, online)
        }
        "set_theme" => {
            let theme = params
                .get("theme")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `theme` for `set_theme`".to_owned())?;
            let parsed =
                UiThemeId::from_slug(theme).ok_or_else(|| format!("unknown UI theme `{theme}`"))?;
            ui.set_theme(parsed);
            snapshot_json(ui, hosts, online)
        }
        "set_palette" => {
            let palette = params
                .get("palette")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `palette` for `set_palette`".to_owned())?;
            if !ui.set_palette_slug(palette) {
                return Err(format!("unknown canvas palette `{palette}`"));
            }
            snapshot_json(ui, hosts, online)
        }
        "set_typography" => {
            if params
                .get("reset")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                ui.reset_typography();
            }
            if let Some(raw_font) = params.get("ui_font").and_then(Value::as_str) {
                let parsed = UiFontFamily::from_slug(raw_font)
                    .ok_or_else(|| format!("unknown UI font `{raw_font}`"))?;
                ui.set_ui_font(parsed);
            }
            if let Some(raw_code) = params.get("code_font").and_then(Value::as_str) {
                let parsed = CodeFontFamily::from_slug(raw_code)
                    .ok_or_else(|| format!("unknown code font `{raw_code}`"))?;
                ui.set_code_font(parsed);
            }
            if let Some(ui_size) = params.get("ui_size").and_then(Value::as_f64) {
                if !ui_size.is_finite() {
                    return Err("`ui_size` must be finite".to_owned());
                }
                ui.set_ui_font_size(ui_size as f32);
            }
            if let Some(code_size) = params.get("code_size").and_then(Value::as_f64) {
                if !code_size.is_finite() {
                    return Err("`code_size` must be finite".to_owned());
                }
                ui.set_code_font_size(code_size as f32);
            }
            snapshot_json(ui, hosts, online)
        }
        "set_panels" => {
            if let Some(browser) = params.get("browser_collapsed").and_then(Value::as_bool) {
                ui.set_panel_collapsed(PanelId::Browser, browser);
            }
            if let Some(inspector) = params.get("inspector_collapsed").and_then(Value::as_bool) {
                ui.set_panel_collapsed(PanelId::Inspector, inspector);
            }
            snapshot_json(ui, hosts, online)
        }
        "fit" => {
            ui.fit_to_view();
            snapshot_json(ui, hosts, online)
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
            snapshot_json(ui, hosts, online)
        }
        "toggle_grid" => {
            ui.show_grid = params
                .get("show")
                .and_then(Value::as_bool)
                .unwrap_or(!ui.show_grid);
            snapshot_json(ui, hosts, online)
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
                "paste" => ActiveTool::Paste,
                "move" => ActiveTool::Move,
                "probe" => ActiveTool::Probe,
                "draw_pin" | "pin" => ActiveTool::DrawPin,
                "draw_line" | "line" => ActiveTool::DrawLine,
                "draw_rect" | "rect" => ActiveTool::DrawRect,
                "draw_arc" | "arc" => ActiveTool::DrawArc,
                "draw_polygon" | "polygon" => ActiveTool::DrawPolygon,
                "draw_text" | "text" => ActiveTool::DrawText,
                other => return Err(format!("unknown tool `{other}`")),
            };
            ui.set_tool(parsed);
            snapshot_json(ui, hosts, online)
        }
        "set_waveform_mode" => {
            let mode = params
                .get("mode")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `mode` for `set_waveform_mode`".to_owned())?;
            let parsed = match mode.trim().to_ascii_lowercase().as_str() {
                "off" | "closed" => WaveformViewMode::Closed,
                "split_right" | "right" => WaveformViewMode::SplitRight,
                "split_bottom" | "bottom" | "docked" => WaveformViewMode::SplitBottom,
                "floating" | "float" => WaveformViewMode::Floating,
                "full_page" | "full" | "tab" => WaveformViewMode::FullPage,
                other => return Err(format!("unknown waveform mode `{other}`")),
            };
            ui.set_waveform_mode(parsed);
            snapshot_json(ui, hosts, online)
        }
        "set_waveform_plot" => {
            let idx_u64 = params
                .get("index")
                .and_then(Value::as_u64)
                .ok_or_else(|| "missing non-negative `index` for `set_waveform_plot`".to_owned())?;
            let idx = usize::try_from(idx_u64)
                .map_err(|_| "`index` overflow for `set_waveform_plot`".to_owned())?;
            let Some(ds) = ui.session.sim_dataset() else {
                return Err("no simulation dataset loaded".to_owned());
            };
            ui.waveform_ui.select_plot(idx, ds)?;
            snapshot_json(ui, hosts, online)
        }
        "set_waveform_overlays" => {
            let Some(ds) = ui.session.sim_dataset() else {
                return Err("no simulation dataset loaded".to_owned());
            };
            if params.get("all").and_then(Value::as_bool) == Some(true) {
                let compatible = ds.compatible_plot_indices(ui.waveform_ui.active_plot_idx);
                ui.waveform_ui.set_overlay_plots(&compatible, ds)?;
            } else if let Some(arr) = params.get("plots").and_then(Value::as_array) {
                let mut indices = Vec::with_capacity(arr.len());
                for item in arr {
                    let u = item.as_u64().ok_or_else(|| {
                        "`plots` entries must be non-negative integers".to_owned()
                    })?;
                    let idx = usize::try_from(u)
                        .map_err(|_| "plot index overflow in `plots`".to_owned())?;
                    indices.push(idx);
                }
                ui.waveform_ui.set_overlay_plots(&indices, ds)?;
            } else if let Some(toggle_u64) = params.get("toggle").and_then(Value::as_u64) {
                let idx = usize::try_from(toggle_u64)
                    .map_err(|_| "`toggle` index overflow".to_owned())?;
                if idx >= ds.plots.len() {
                    return Err(format!(
                        "plot index {idx} out of range ({} plot(s) loaded)",
                        ds.plots.len()
                    ));
                }
                ui.waveform_ui.toggle_overlay_plot(idx);
            } else {
                return Err(
                    "expected `all: true`, `plots: [...]`, or `toggle: <index>` for `set_waveform_overlays`"
                        .to_owned(),
                );
            }
            snapshot_json(ui, hosts, online)
        }
        "set_panel" => {
            set_panel(ui, params)?;
            snapshot_json(ui, hosts, online)
        }
        "pin_panel" => {
            pin_panel(ui, params)?;
            snapshot_json(ui, hosts, online)
        }
        "set_pinned_panel" => {
            set_pinned_panel(ui, params)?;
            snapshot_json(ui, hosts, online)
        }
        "set_sim_drawer" => {
            let open = params
                .get("open")
                .and_then(Value::as_bool)
                .ok_or_else(|| "missing boolean `open` for `set_sim_drawer`".to_owned())?;
            ui.set_panel_open(PanelId::SimSetup, open);
            snapshot_json(ui, hosts, online)
        }
        "set_ai_features" => {
            let enabled = params
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or_else(|| "missing boolean `enabled` for `set_ai_features`".to_owned())?;
            ui.set_show_ai_features(enabled);
            snapshot_json(ui, hosts, online)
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
            // Not a toggle: a panel open but hidden behind a tab must still close.
            if ui.panels.assistant.open != open {
                ui.set_panel_open(PanelId::Assistant, open);
            }
            snapshot_json(ui, hosts, online)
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
            snapshot_json(ui, hosts, online)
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
            snapshot_json(ui, hosts, online)
        }
        "assistant_clear" => {
            ui.clear_assistant_chat();
            snapshot_json(ui, hosts, online)
        }
        "storage_flush" => {
            hosts.storage.flush_now(ui, &hosts.file, &hosts.library);
            let _ = hosts
                .storage
                .pump_events(ui, &mut hosts.file, &mut hosts.library);
            snapshot_json(ui, hosts, online)
        }
        "open_recent" => {
            let id = params
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `id` for `open_recent`".to_owned())?;
            hosts.storage.request_open_recent(ui, id.to_owned());
            let _ = hosts
                .storage
                .pump_events(ui, &mut hosts.file, &mut hosts.library);
            snapshot_json(ui, hosts, online)
        }
        "open_component_picker" => {
            ui.open_component_picker();
            snapshot_json(ui, hosts, online)
        }
        "close_component_picker" => {
            ui.close_component_picker();
            snapshot_json(ui, hosts, online)
        }
        "open_workspace_bundle" => apply_workspace_bundle(ui, hosts, online, params, false),
        "attach_workspace_folder" => apply_workspace_bundle(ui, hosts, online, params, true),
        "import_library_bundle" => apply_import_library_bundle(ui, hosts, online, params),
        "remove_library_bundle" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `name` for `remove_library_bundle`".to_owned())?;
            let removed = hosts.library.remove_bundle(ui, name);
            Ok(json!({
                "removed": removed,
                "snapshot": snapshot_ui(ui, hosts, online),
            }))
        }
        "export_xschem" => {
            ui.request_export_xschem();
            handle_web_platform_requests(ui, hosts);
            snapshot_json(ui, hosts, online)
        }
        "export_spice" => {
            if ui.session.document.as_schematic().is_none() {
                return Err("SPICE export requires an open schematic".to_owned());
            }
            ui.request_export_netlist(lunarschem_ui_egui::NetlistExportFormat::Spice);
            handle_web_platform_requests(ui, hosts);
            let _ = hosts.file.pump_events(ui);
            ui.persistence_status = Some(derive_persistence_status(&hosts.storage, online));
            Ok(json!({
                "snapshot": snapshot_ui(ui, hosts, online),
                "spice": ui.netlist_preview.text,
            }))
        }
        "export_netlist" => {
            if ui.session.document.as_schematic().is_none() {
                return Err("Netlist export requires an open schematic".to_owned());
            }
            let fmt = params
                .get("format")
                .and_then(Value::as_str)
                .map_or(
                    Some(lunarschem_ui_egui::NetlistExportFormat::Spice),
                    lunarschem_ui_egui::NetlistExportFormat::from_str_name,
                )
                .ok_or_else(|| {
                    "unsupported `format` (expected spice, verilog, or vhdl)".to_owned()
                })?;
            ui.request_export_netlist(fmt);
            handle_web_platform_requests(ui, hosts);
            let _ = hosts.file.pump_events(ui);
            ui.persistence_status = Some(derive_persistence_status(&hosts.storage, online));
            Ok(json!({
                "snapshot": snapshot_ui(ui, hosts, online),
                "format": fmt,
                "content": ui.netlist_preview.text,
            }))
        }
        "save_file" => {
            ui.request_save();
            handle_web_platform_requests(ui, hosts);
            let _ = hosts.file.pump_events(ui);
            snapshot_json(ui, hosts, online)
        }
        "save_file_as" => {
            ui.request_save_as();
            handle_web_platform_requests(ui, hosts);
            let _ = hosts.file.pump_events(ui);
            snapshot_json(ui, hosts, online)
        }
        "new_symbol" => {
            ui.open_new_symbol_tab();
            snapshot_json(ui, hosts, online)
        }
        "make_symbol" => {
            let layout = params
                .get("pin_layout")
                .and_then(Value::as_str)
                .unwrap_or("classic");
            ui.make_symbol_from_active_schematic(layout)?;
            ui.fit_to_view();
            snapshot_json(ui, hosts, online)
        }
        "edit_symbol" => {
            if let Some(sym_ref) = params.get("symbol").and_then(Value::as_str) {
                ui.open_symbol_for_editing(sym_ref)?;
            } else {
                ui.open_selected_instance_symbol()?;
            }
            ui.fit_to_view();
            snapshot_json(ui, hosts, online)
        }
        "ingest_files" => apply_ingest_files(ui, hosts, online, params),
        "import_waveforms" => apply_import_waveforms(ui, hosts, online, params),
        "open_layout" => apply_open_layout(ui, hosts, online, params),
        "set_sim_backend" => apply_set_sim_backend(ui, hosts, online, params),
        "test_sim_bridge" => {
            ui.enable_web_sim();
            ui.request_test_sim_bridge();
            handle_web_platform_requests(ui, hosts);
            let _ = hosts.sim.pump_events(ui);
            snapshot_json(ui, hosts, online)
        }
        "run_sim" => {
            ui.trigger_run_sim();
            handle_web_platform_requests(ui, hosts);
            let _ = hosts.sim.pump_events(ui);
            snapshot_json(ui, hosts, online)
        }
        "cancel_sim" => {
            ui.cancel_running_sim();
            handle_web_platform_requests(ui, hosts);
            let _ = hosts.sim.pump_events(ui);
            snapshot_json(ui, hosts, online)
        }
        "set_script_console" => {
            if let Some(open) = params.get("open").and_then(Value::as_bool) {
                set_open(ui, PanelId::ScriptConsole, open);
            }
            if let Some(collapsed) = params.get("collapsed").and_then(Value::as_bool) {
                ui.set_script_console_collapsed(collapsed);
            }
            if let Some(lang) = params.get("lang").and_then(Value::as_str) {
                ui.script_console.lang = match lang.trim().to_ascii_lowercase().as_str() {
                    "lua" => ScriptLang::Lua,
                    "tcl" => ScriptLang::Tcl,
                    other => return Err(format!("unknown script language `{other}`")),
                };
            }
            snapshot_json(ui, hosts, online)
        }
        "eval_script" => {
            let code = params
                .get("code")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `code` for `eval_script`".to_owned())?;
            let lang = match params
                .get("lang")
                .and_then(Value::as_str)
                .unwrap_or("lua")
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "lua" => ScriptLang::Lua,
                "tcl" => ScriptLang::Tcl,
                other => return Err(format!("unknown script language `{other}`")),
            };
            ui.open_script_console();
            ui.script_console.load_code(lang, code);
            ui.run_script_console();
            snapshot_json(ui, hosts, online)
        }
        "copy" => {
            ui.copy_selection(None)?;
            snapshot_json(ui, hosts, online)
        }
        "cut" => {
            ui.cut_selection(None)?;
            snapshot_json(ui, hosts, online)
        }
        "paste" => {
            let snippet = params.get("snippet").and_then(Value::as_str);
            ui.begin_paste(snippet)?;
            snapshot_json(ui, hosts, online)
        }
        "duplicate" => {
            ui.duplicate_selection()?;
            snapshot_json(ui, hosts, online)
        }
        "set_rubberband" => {
            let mode = params
                .get("mode")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `mode` for `set_rubberband`".to_owned())?;
            ui.rubberband_mode = UiRubberbandMode::from_slug(mode)
                .ok_or_else(|| format!("unknown rubberband mode `{mode}`"))?;
            snapshot_json(ui, hosts, online)
        }
        "highlight_net" => {
            let net = params
                .get("net")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `net` for `highlight_net`".to_owned())?;
            ui.toggle_highlight_net(net);
            snapshot_json(ui, hosts, online)
        }
        "clear_highlights" => {
            ui.clear_highlighted_nets();
            snapshot_json(ui, hosts, online)
        }
        "find" => {
            let query = params
                .get("query")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing string `query` for `find`".to_owned())?;
            let replace_mode = params
                .get("replace")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            ui.open_find_replace(replace_mode);
            ui.find_replace.query = query.to_owned();
            ui.find_replace.scope_hierarchy = params
                .get("hierarchy")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            ui.run_find_query();
            Ok(json!({
                "matches": ui.find_replace.results,
                "snapshot": snapshot_ui(ui, hosts, online),
            }))
        }
        "erc_run" => {
            ui.erc_panel.hierarchy = params
                .get("hierarchy")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            ui.erc_panel.check_grid = params
                .get("check_grid")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            ui.run_erc();
            Ok(json!({
                "report": ui.erc_panel.report,
                "snapshot": snapshot_ui(ui, hosts, online),
            }))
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

fn apply_set_sim_backend(
    ui: &mut LunarSchemUi,
    hosts: &WebHosts,
    online: bool,
    params: &Value,
) -> Result<Value, String> {
    ui.enable_web_sim();
    let Some(cfg) = ui.web_sim.as_mut() else {
        return Err("failed to initialize web_sim config".to_owned());
    };
    if let Some(raw_mode) = params.get("mode").and_then(Value::as_str) {
        let parsed = WebSimBackendMode::from_slug(raw_mode)
            .ok_or_else(|| format!("unknown sim backend mode `{raw_mode}`"))?;
        if cfg.mode != parsed {
            cfg.mode = parsed;
            ui.toasts.clear_errors();
        }
    }
    if let Some(url) = params.get("bridge_url").and_then(Value::as_str) {
        cfg.bridge_url = crate::sim_web::validate_sim_bridge_url(url)?;
        cfg.bridge_health = WebBridgeHealth::Unknown;
    }
    if let Some(token) = params.get("bridge_token").and_then(Value::as_str) {
        cfg.bridge_token = token.to_owned();
    }
    snapshot_json(ui, hosts, online)
}

fn apply_ingest_files(
    ui: &mut LunarSchemUi,
    hosts: &mut WebHosts,
    online: bool,
    params: &Value,
) -> Result<Value, String> {
    let source = match params
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("drag_drop")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "drag_drop" | "drop" => WebOpenSource::DragDrop,
        "file_picker" | "picker" => WebOpenSource::FilePicker,
        other => return Err(format!("unknown ingest source `{other}`")),
    };
    let arr = params
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing array `files` for `ingest_files`".to_owned())?;
    if arr.is_empty() {
        return Err("`files` array must not be empty".to_owned());
    }
    if arr.len() > MAX_OPEN_BATCH_FILES {
        return Err(format!(
            "`files` batch exceeds maximum of {MAX_OPEN_BATCH_FILES} files"
        ));
    }
    let mut picked = Vec::with_capacity(arr.len());
    for entry in arr {
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "each file entry must have string `name`".to_owned())?;
        let text = entry
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "each file entry must have string `text`".to_owned())?;
        if text.len() > MAX_WEB_FILE_BYTES {
            return Err(format!(
                "file `{name}` exceeds {} MiB limit",
                MAX_WEB_FILE_BYTES / (1024 * 1024)
            ));
        }
        picked.push(WebPickedFile::from_bytes(
            name,
            text.as_bytes().to_vec(),
            None,
        ));
    }
    match source {
        WebOpenSource::DragDrop => hosts.file.ingest_dropped_files(ui, picked),
        WebOpenSource::FilePicker => {
            hosts.file.channel().push_event(WebFileEvent::Opened {
                source: WebOpenSource::FilePicker,
                files: picked,
            });
            let _ = hosts.file.pump_events(ui);
        }
    }
    snapshot_json(ui, hosts, online)
}

/// The `bytes_base64` of a bridge command that carries a binary file, size-checked before decoding.
fn bridge_file_bytes(params: &Value, name: &str, cmd: &str) -> Result<Vec<u8>, String> {
    let encoded = params
        .get("bytes_base64")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string `bytes_base64` for `{cmd}`"))?;
    // Base64 is four characters for three bytes; checked before decoding.
    if encoded.len() / 4 * 3 > MAX_WEB_FILE_BYTES {
        return Err(format!(
            "file `{name}` exceeds {} MiB limit",
            MAX_WEB_FILE_BYTES / (1024 * 1024)
        ));
    }
    lunarschem_engine::base64::decode(encoded)
        .map_err(|e| format!("`bytes_base64` of `{name}` is not valid base64: {e}"))
}

/// `open_layout { name, bytes_base64 }`: open a `.gds` or `.gds.gz` layout in its tab
/// exactly as the browser's open dialog does, through [`WebFileEvent::LayoutsOpened`].
fn apply_open_layout(
    ui: &mut LunarSchemUi,
    hosts: &mut WebHosts,
    online: bool,
    params: &Value,
) -> Result<Value, String> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| "missing string `name` for `open_layout`".to_owned())?;
    let bytes = bridge_file_bytes(params, name, "open_layout")?;
    hosts
        .file
        .channel()
        .push_event(WebFileEvent::LayoutsOpened {
            files: vec![WebPickedFile::from_bytes(name, bytes, None)],
        });
    let _ = hosts.file.pump_events(ui);
    snapshot_json(ui, hosts, online)
}

/// `import_waveforms { name, bytes_base64, append? }`: hand a waveform file (`.raw`, VCD or FST)
/// to the active tab exactly as the browser's open dialog does, through
/// [`WebFileEvent::RawImported`], so a browser test can open binary files the text-only
/// `ingest_files` cannot carry.
fn apply_import_waveforms(
    ui: &mut LunarSchemUi,
    hosts: &mut WebHosts,
    online: bool,
    params: &Value,
) -> Result<Value, String> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| "missing string `name` for `import_waveforms`".to_owned())?;
    let bytes = bridge_file_bytes(params, name, "import_waveforms")?;
    let append = params
        .get("append")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    hosts.file.channel().push_event(WebFileEvent::RawImported {
        tab_id: ui.active_tab_id(),
        file_name: name.to_owned(),
        bytes,
        append,
    });
    let _ = hosts.file.pump_events(ui);
    snapshot_json(ui, hosts, online)
}

fn apply_workspace_bundle(
    ui: &mut LunarSchemUi,
    hosts: &mut WebHosts,
    online: bool,
    params: &Value,
    attach: bool,
) -> Result<Value, String> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing string `name` for workspace bundle".to_owned())?
        .to_owned();
    let files_obj = params
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| "missing object `files` for workspace bundle".to_owned())?;
    let mut file_map = std::collections::BTreeMap::new();
    for (k, v) in files_obj {
        let text = v
            .as_str()
            .ok_or_else(|| format!("workspace file `{k}` must be a string"))?;
        file_map.insert(k.clone(), text.to_owned());
    }
    let extra_dirs: Vec<String> = params
        .get("dirs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    if attach {
        crate::files::workspace_web::attach_workspace_bundle(
            ui,
            &mut hosts.library,
            &name,
            &file_map,
            &extra_dirs,
        )?;
    } else {
        crate::files::workspace_web::open_workspace_bundle(
            ui,
            &mut hosts.library,
            &name,
            &file_map,
            &extra_dirs,
        )?;
    }
    snapshot_json(ui, hosts, online)
}

fn apply_import_library_bundle(
    ui: &mut LunarSchemUi,
    hosts: &mut WebHosts,
    online: bool,
    params: &Value,
) -> Result<Value, String> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing string `name` for `import_library_bundle`".to_owned())?
        .to_owned();
    let arr = params
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing array `files` for `import_library_bundle`".to_owned())?;
    let max_files = MAX_WEB_LIB_SYMBOLS + MAX_WEB_LIB_MODELS;
    if arr.len() > max_files {
        return Err(format!("library bundle exceeds {max_files} file limit"));
    }
    let mut picked = Vec::with_capacity(arr.len());
    for entry in arr {
        let fname = entry
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "each bundle file must have string `name`".to_owned())?;
        let text = entry
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "each bundle file must have string `text`".to_owned())?;
        picked.push(WebPickedFile::from_bytes(
            fname,
            text.as_bytes().to_vec(),
            None,
        ));
    }
    let summary = hosts.library.ingest_library_files(ui, name, picked)?;
    Ok(json!({
        "summary": summary,
        "snapshot": snapshot_ui(ui, hosts, online),
    }))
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

/// Validate raw JS bridge dispatch arguments before queueing onto [`SharedBridge`].
///
/// Rejects missing, non-string, or empty commands as well as malformed JSON parameter
/// strings so invalid automation calls return structured errors instead of trapping WASM.
pub fn parse_dispatch_inputs(
    cmd: Option<&str>,
    params_json: Option<&str>,
) -> Result<(String, Value), String> {
    let trimmed_cmd = cmd
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "invalid command: expected non-empty string".to_owned())?;

    let params = match params_json {
        None => Value::Null,
        Some(raw) if raw.trim().is_empty() => Value::Null,
        Some(raw) => {
            serde_json::from_str(raw).map_err(|err| format!("invalid params JSON: {err}"))?
        }
    };

    Ok((trimmed_cmd.to_owned(), params))
}
