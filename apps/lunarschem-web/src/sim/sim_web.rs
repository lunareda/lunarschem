// SPDX-License-Identifier: GPL-3.0-or-later
//! Host-testable asynchronous Web simulation controller ([`WebSimHost`])
//! supporting lazy `ngspice-wasm` Web Worker runs (with `MEMFS` library models)
//! and opt-in Local Power Mode (`lunarschem-cli sim-bridge`) `fetch` runs.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex};

use lunarschem_ui_egui::{CosimPlan, LunarSchemUi, SimDelivery, WebSimBackendMode};

use crate::library_web::WebLibraryHost;

mod cells;
mod hdl;
mod layout;
mod models;
mod trim;
pub use hdl::{BLOCKS_NEED_BRIDGE, RunIds, parse_bridge_hdl_output};
pub use layout::BridgeLayoutTools;
pub use models::parse_bridge_model_answer;

/// Default loopback endpoint for `lunarschem-cli sim-bridge`.
pub const DEFAULT_SIM_BRIDGE_URL: &str = "http://127.0.0.1:17410";

/// Format a combined `sim-bridge` health version string including optional OpenVAF availability.
#[must_use]
pub fn format_bridge_health_version(
    ngspice_version: Option<&str>,
    openvaf_version: Option<&str>,
) -> String {
    let base = ngspice_version
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("connected");
    match openvaf_version.map(str::trim).filter(|s| !s.is_empty()) {
        Some(opv) => format!("{base} + {opv}"),
        None => base.to_owned(),
    }
}
/// Hard cap (64 MiB) on `.raw` waveform payloads accepted from Web Worker or `sim-bridge`.
pub const MAX_WEB_RAW_BYTES: usize = 64 * 1024 * 1024;
const MAX_PENDING_SIM_EVENTS: usize = 32;

/// The address of `lunarschem-cli serve`, when it gave this page.
pub(crate) static SERVED_FROM: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Validate a `sim-bridge` base URL (allows `https://` or loopback `http://127.0.0.1`,
/// `http://localhost`, `http://[::1]` with optional `:port`; strips trailing slashes).
pub fn validate_sim_bridge_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    // The page itself came from there, encrypted or not.
    if SERVED_FROM.get().is_some_and(|origin| origin == trimmed) {
        return Ok(trimmed.to_owned());
    }
    if trimmed.is_empty() {
        return Err("Bridge URL cannot be empty".to_owned());
    }
    if trimmed.chars().any(char::is_whitespace) || trimmed.contains(['?', '#']) {
        return Err("Bridge URL cannot contain whitespace, `?`, or `#`".to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix("https://") {
        let host = rest.split('/').next().unwrap_or("");
        if host.is_empty() {
            return Err("Bridge URL is missing a host".to_owned());
        }
        return Ok(trimmed.to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix("http://") {
        let host_port = rest.split('/').next().unwrap_or("");
        if rest.contains('/') {
            return Err(
                "Bridge URL should be the base origin (e.g. http://127.0.0.1:17410)".to_owned(),
            );
        }
        if is_loopback_host_port(host_port) {
            return Ok(trimmed.to_owned());
        }
        return Err(
            "Plain http:// Bridge URL is restricted to localhost / 127.0.0.1 / [::1] (use https:// for remote hosts)"
                .to_owned(),
        );
    }
    Err("Bridge URL must start with http:// (localhost) or https://".to_owned())
}

fn is_loopback_host_port(host_port: &str) -> bool {
    if let Some(rest) = host_port.strip_prefix("[::1]") {
        return rest.is_empty() || valid_port_suffix(rest);
    }
    for host in ["127.0.0.1", "localhost"] {
        if let Some(rest) = host_port.strip_prefix(host) {
            return rest.is_empty() || valid_port_suffix(rest);
        }
    }
    false
}

fn valid_port_suffix(rest: &str) -> bool {
    let Some(port) = rest.strip_prefix(':') else {
        return false;
    };
    !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
}

/// Prepared simulation run request routed to `ngspice_worker.js` or `sim-bridge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSimRunRequest {
    pub run_id: u64,
    pub tab_id: u64,
    pub deck: String,
    pub timeout_ms: u64,
    pub model_files: Vec<(String, String)>,
    pub spiceinit: Option<String>,
    /// The Verilog and VHDL blocks for the bridge to build (`{ jobs, digital_nodes }` as
    /// JSON), when the deck has any.
    pub cosim_json: Option<String>,
    /// The design's folder on the computer that serves the page, where its includes are.
    pub working_dir: Option<String>,
}

/// Outbound Web simulation action consumed by `sim_web_wasm` or a host test dispatcher.
#[derive(Clone, PartialEq, Eq)]
pub enum WebSimAction {
    RunWasmWorker(WebSimRunRequest),
    RunBridge {
        request: WebSimRunRequest,
        bridge_url: String,
        token: String,
    },
    CheckBridgeHealth {
        bridge_url: String,
        token: String,
    },
    CancelRun {
        run_id: u64,
    },
    /// A Verilog or VHDL check (`lint`) or run on the Local Bridge.
    RunBridgeHdl {
        run_id: u64,
        tab_id: u64,
        lint: bool,
        /// The `HdlRequest` as JSON.
        request_json: String,
        bridge_url: String,
        token: String,
    },
    /// A DRC, LVS or extraction on the Local Bridge.
    RunBridgeLayout {
        run_id: u64,
        /// The message of `RemoteRun::take_request`.
        request_json: String,
        bridge_url: String,
        token: String,
    },
    CancelLayout {
        run_id: u64,
    },
    /// Library cells for the layout editor, read by the Local Bridge.
    ReadCells {
        id: u64,
        /// The message of `CellRead::answer_or_ask`.
        request_json: String,
        bridge_url: String,
        token: String,
    },
    /// A model download the user allowed, fetched by the Local Bridge.
    FetchModel {
        id: u64,
        /// `{ "url": string, "sources": [string] }`.
        request_json: String,
        bridge_url: String,
        token: String,
    },
}

impl fmt::Debug for WebSimAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RunWasmWorker(req) => f.debug_tuple("RunWasmWorker").field(req).finish(),
            Self::RunBridge {
                request,
                bridge_url,
                token,
            } => f
                .debug_struct("RunBridge")
                .field("request", request)
                .field("bridge_url", bridge_url)
                .field("token", &if token.is_empty() { "" } else { "[REDACTED]" })
                .finish(),
            Self::CheckBridgeHealth { bridge_url, .. } => f
                .debug_struct("CheckBridgeHealth")
                .field("bridge_url", bridge_url)
                .field("token", &"[REDACTED]")
                .finish(),
            Self::CancelRun { run_id } => {
                f.debug_struct("CancelRun").field("run_id", run_id).finish()
            }
            Self::RunBridgeHdl {
                run_id,
                lint,
                bridge_url,
                ..
            } => f
                .debug_struct("RunBridgeHdl")
                .field("run_id", run_id)
                .field("lint", lint)
                .field("bridge_url", bridge_url)
                .field("token", &"[REDACTED]")
                .finish(),
            Self::RunBridgeLayout {
                run_id, bridge_url, ..
            } => f
                .debug_struct("RunBridgeLayout")
                .field("run_id", run_id)
                .field("bridge_url", bridge_url)
                .field("token", &"[REDACTED]")
                .finish(),
            Self::CancelLayout { run_id } => f
                .debug_struct("CancelLayout")
                .field("run_id", run_id)
                .finish(),
            Self::ReadCells { id, bridge_url, .. } => f
                .debug_struct("ReadCells")
                .field("id", id)
                .field("bridge_url", bridge_url)
                .field("token", &"[REDACTED]")
                .finish(),
            Self::FetchModel { id, bridge_url, .. } => f
                .debug_struct("FetchModel")
                .field("id", id)
                .field("bridge_url", bridge_url)
                .field("token", &"[REDACTED]")
                .finish(),
        }
    }
}

/// Health check payload returned by `lunarschem-cli sim-bridge` `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeHealthInfo {
    pub version: String,
    pub openvaf_version: Option<String>,
    pub pdk_vars: BTreeMap<String, String>,
    /// `None` from a bridge that is too old to run layout checks.
    pub layout: Option<BridgeLayoutTools>,
}

/// Asynchronous Web simulation or bridge health event delivered back to `WebApp::update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebSimEvent {
    RunFinished {
        run_id: u64,
        tab_id: u64,
        outcome: Result<SimDelivery, String>,
    },
    BridgeHealth(Result<BridgeHealthInfo, String>),
    /// A Verilog or VHDL check or run finished on the Local Bridge.
    HdlFinished {
        run_id: u64,
        tab_id: u64,
        lint: bool,
        outcome: Result<lunarschem_hdl::HdlOutput, String>,
    },
    /// The Local Bridge's answer to a layout check.
    LayoutFinished {
        run_id: u64,
        answer: Result<String, String>,
    },
    /// The Local Bridge's answer to a question for library cells.
    CellsRead {
        id: u64,
        answer: Result<String, String>,
    },
    /// The Local Bridge's answer to a model download, with the file's bytes.
    ModelFetched {
        id: u64,
        outcome: Result<(lunarschem_engine::library::fetch::DownloadedModel, Vec<u8>), String>,
    },
}

#[derive(Debug, Default)]
struct SimChannelInner {
    events: Vec<WebSimEvent>,
    egui_ctx: Option<egui::Context>,
}

/// Thread/frame-safe event queue waking `egui::Context` when Web Worker or `fetch` settles.
#[derive(Debug, Clone, Default)]
pub struct WebSimChannel {
    inner: Arc<Mutex<SimChannelInner>>,
}

impl WebSimChannel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.egui_ctx = Some(ctx);
        }
    }

    pub fn push_event(&self, event: WebSimEvent) {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.events.len() >= MAX_PENDING_SIM_EVENTS {
                guard.events.remove(0);
            }
            guard.events.push(event);
            if let Some(ctx) = guard.egui_ctx.as_ref() {
                ctx.request_repaint();
            }
        }
    }

    #[must_use]
    pub fn drain_events(&self) -> Vec<WebSimEvent> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut guard.events)
    }
}

type CustomSimDispatcher = Box<dyn Fn(WebSimAction, WebSimChannel)>;

/// Host controller managing `ngspice-wasm` Web Worker runs and `sim-bridge` HTTP calls.
#[derive(Default)]
pub struct WebSimHost {
    channel: WebSimChannel,
    cancelled_runs: BTreeSet<u64>,
    active_run: Option<(u64, u64)>,
    last_bridge_openvaf: Option<String>,
    waiting_check: Option<layout::WaitingCheck>,
    waiting_cells: Vec<cells::WaitingCells>,
    next_cells: u64,
    custom_dispatcher: Option<CustomSimDispatcher>,
    working_dir: Option<String>,
}

impl WebSimHost {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the OpenVAF version reported by the last successful `sim-bridge` health check.
    #[must_use]
    pub fn bridge_openvaf_version(&self) -> Option<&str> {
        self.last_bridge_openvaf.as_deref()
    }

    /// Construct a host with an injected async dispatcher (used in host-side unit tests).
    #[must_use]
    pub fn with_dispatcher(dispatcher: impl Fn(WebSimAction, WebSimChannel) + 'static) -> Self {
        Self {
            channel: WebSimChannel::new(),
            cancelled_runs: BTreeSet::new(),
            active_run: None,
            last_bridge_openvaf: None,
            waiting_check: None,
            waiting_cells: Vec::new(),
            next_cells: 0,
            custom_dispatcher: Some(Box::new(dispatcher)),
            working_dir: None,
        }
    }

    #[must_use]
    pub fn channel(&self) -> WebSimChannel {
        self.channel.clone()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        self.channel.set_context(ctx);
    }

    /// The folder of the next run on the computer that serves the page.
    pub(crate) fn set_working_dir(&mut self, dir: Option<String>) {
        self.working_dir = dir;
    }

    #[must_use]
    pub const fn has_active_run(&self) -> bool {
        self.active_run.is_some()
    }

    /// Route [`lunarschem_ui_egui::PlatformRequest::RunSimulation`] according to `ui.web_sim`.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_run(
        &mut self,
        ui: &mut LunarSchemUi,
        library: &WebLibraryHost,
        run_id: u64,
        tab_id: u64,
        deck: String,
        timeout_ms: u64,
        spiceinit: Option<String>,
        spiceinit_wasm: Option<String>,
    ) {
        self.dispatch_run_with_blocks(
            ui,
            library,
            RunIds { run_id, tab_id },
            deck,
            timeout_ms,
            (spiceinit, spiceinit_wasm),
            None,
        );
    }

    /// As [`Self::dispatch_run`], for a deck that may hold Verilog and VHDL blocks. Blocks are
    /// built by the Local Bridge; the in-browser ngspice cannot run them.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_run_with_blocks(
        &mut self,
        ui: &mut LunarSchemUi,
        library: &WebLibraryHost,
        ids: RunIds,
        deck: String,
        timeout_ms: u64,
        (spiceinit, spiceinit_wasm): (Option<String>, Option<String>),
        cosim: Option<Box<CosimPlan>>,
    ) {
        let RunIds { run_id, tab_id } = ids;
        let cosim_json = cosim.and_then(|plan| serde_json::to_string(&plan).ok());
        let (mode, bridge_url, bridge_token) = match ui.web_sim.as_ref() {
            Some(cfg) => (cfg.mode, cfg.bridge_url.clone(), cfg.bridge_token.clone()),
            None => (
                WebSimBackendMode::InBrowserWasm,
                DEFAULT_SIM_BRIDGE_URL.to_owned(),
                String::new(),
            ),
        };

        match mode {
            WebSimBackendMode::RawOnly => {
                ui.deliver_sim_result(
                    run_id,
                    tab_id,
                    Err(
                        "Simulation execution is disabled in `.raw File Import Only` mode. Switch to In-Browser (ngspice-wasm) or Local Bridge (sim-bridge), or use Import waveforms."
                            .to_owned(),
                    ),
                );
            }
            WebSimBackendMode::LocalBridge => {
                let clean_url = match validate_sim_bridge_url(&bridge_url) {
                    Ok(u) => u,
                    Err(err) => {
                        ui.deliver_sim_result(run_id, tab_id, Err(err));
                        return;
                    }
                };
                if bridge_token.trim().is_empty() {
                    ui.deliver_sim_result(
                        run_id,
                        tab_id,
                        Err(
                            "Local Bridge requires a Bearer token. Start `lunarschem-cli sim-bridge` and paste its printed token in Setup & Log or Preferences."
                                .to_owned(),
                        ),
                    );
                    return;
                }
                let model_files = library.model_files_snapshot();
                let working_dir = self.working_dir.take();
                self.active_run = Some((run_id, tab_id));
                self.emit_action(WebSimAction::RunBridge {
                    request: WebSimRunRequest {
                        run_id,
                        tab_id,
                        deck,
                        timeout_ms,
                        model_files,
                        spiceinit,
                        cosim_json,
                        working_dir,
                    },
                    bridge_url: clean_url,
                    token: bridge_token.trim().to_owned(),
                });
            }
            WebSimBackendMode::InBrowserWasm if cosim_json.is_some() => {
                ui.deliver_sim_result(run_id, tab_id, Err(BLOCKS_NEED_BRIDGE.to_owned()));
            }
            WebSimBackendMode::InBrowserWasm => {
                let (deck, model_files) = trim::only_used(deck, library.model_files_snapshot());
                self.active_run = Some((run_id, tab_id));
                self.emit_action(WebSimAction::RunWasmWorker(WebSimRunRequest {
                    run_id,
                    tab_id,
                    deck,
                    timeout_ms,
                    model_files,
                    spiceinit: spiceinit_wasm,
                    cosim_json: None,
                    working_dir: None,
                }));
            }
        }
    }

    /// Cancel `run_id` and discard any late worker/`fetch` response on arrival.
    pub fn dispatch_cancel(&mut self, run_id: u64) {
        self.cancelled_runs.insert(run_id);
        if self.active_run.is_some_and(|(rid, _)| rid == run_id) {
            self.active_run = None;
        }
        self.emit_action(WebSimAction::CancelRun { run_id });
    }

    /// Probe `GET <url>/health` on `lunarschem-cli sim-bridge`, which also checks `token`.
    pub fn dispatch_health_check(&self, url: String, token: String) {
        match validate_sim_bridge_url(&url) {
            Ok(clean_url) => {
                self.emit_action(WebSimAction::CheckBridgeHealth {
                    bridge_url: clean_url,
                    token,
                });
            }
            Err(err) => {
                self.channel.push_event(WebSimEvent::BridgeHealth(Err(err)));
            }
        }
    }

    fn emit_action(&self, action: WebSimAction) {
        if let Some(dispatcher) = self.custom_dispatcher.as_ref() {
            dispatcher(action, self.channel.clone());
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            crate::sim_web_wasm::dispatch_action(action, self.channel.clone());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let event = match action {
                WebSimAction::RunWasmWorker(req) | WebSimAction::RunBridge { request: req, .. } => {
                    WebSimEvent::RunFinished {
                        run_id: req.run_id,
                        tab_id: req.tab_id,
                        outcome: Err(
                            "Web simulation worker / fetch requires wasm32 target".to_owned()
                        ),
                    }
                }
                WebSimAction::CheckBridgeHealth { .. } => WebSimEvent::BridgeHealth(Err(
                    "Local Bridge health check requires wasm32 target".to_owned(),
                )),
                WebSimAction::RunBridgeHdl {
                    run_id,
                    tab_id,
                    lint,
                    ..
                } => WebSimEvent::HdlFinished {
                    run_id,
                    tab_id,
                    lint,
                    outcome: Err("Local Bridge requests require wasm32 target".to_owned()),
                },
                WebSimAction::FetchModel { id, .. } => WebSimEvent::ModelFetched {
                    id,
                    outcome: Err("Local Bridge requests require wasm32 target".to_owned()),
                },
                WebSimAction::RunBridgeLayout { run_id, .. } => WebSimEvent::LayoutFinished {
                    run_id,
                    answer: Err("Local Bridge requests require wasm32 target".to_owned()),
                },
                WebSimAction::ReadCells { id, .. } => WebSimEvent::CellsRead {
                    id,
                    answer: Err("Local Bridge requests require wasm32 target".to_owned()),
                },
                WebSimAction::CancelRun { .. } | WebSimAction::CancelLayout { .. } => return,
            };
            self.channel.push_event(event);
        }
    }

    /// Drain completed simulation and health-check events into `ui`.
    pub fn pump_events(&mut self, ui: &mut LunarSchemUi) -> usize {
        let ready = self.bridge_ready(ui).is_ok();
        ui.set_digital_runs_available(ready);
        ui.set_layout_checks_bridge(ready);
        let events = self.channel.drain_events();
        let mut applied = 0usize;
        for ev in events {
            match ev {
                WebSimEvent::RunFinished {
                    run_id,
                    tab_id,
                    outcome,
                } => {
                    if self.active_run.is_some_and(|(rid, _)| rid == run_id) {
                        self.active_run = None;
                    }
                    if self.cancelled_runs.remove(&run_id) {
                        continue;
                    }
                    ui.deliver_sim_result(run_id, tab_id, outcome);
                    applied = applied.saturating_add(1);
                }
                WebSimEvent::BridgeHealth(result) => {
                    match result {
                        Ok(info) => {
                            self.last_bridge_openvaf =
                                info.openvaf_version.filter(|v| !v.trim().is_empty());
                            if let Some(layout) = &info.layout {
                                ui.set_layout_tools_found(layout.found());
                            }
                            ui.deliver_sim_bridge_health(Ok(info.version));
                            if !info.pdk_vars.is_empty() {
                                ui.sync_pdk_vars(&info.pdk_vars, true);
                            }
                        }
                        Err(err) => {
                            self.last_bridge_openvaf = None;
                            ui.deliver_sim_bridge_health(Err(err));
                        }
                    }
                    applied = applied.saturating_add(1);
                }
                WebSimEvent::HdlFinished {
                    run_id,
                    tab_id,
                    lint,
                    outcome,
                } => {
                    if self.cancelled_runs.remove(&run_id) {
                        continue;
                    }
                    ui.deliver_hdl_result(run_id, tab_id, lint, outcome);
                    applied = applied.saturating_add(1);
                }
                WebSimEvent::LayoutFinished { run_id, answer } => {
                    if self.deliver_layout_answer(ui, run_id, answer) {
                        applied = applied.saturating_add(1);
                    }
                }
                WebSimEvent::CellsRead { id, answer } => {
                    if self.deliver_cells(ui, id, &answer) {
                        applied = applied.saturating_add(1);
                    }
                }
                WebSimEvent::ModelFetched { id, outcome } => {
                    ui.deliver_model_download(id, outcome);
                    applied = applied.saturating_add(1);
                }
            }
        }
        applied
    }
}
