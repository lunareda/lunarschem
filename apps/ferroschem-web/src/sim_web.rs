// SPDX-License-Identifier: GPL-3.0-or-later
//! Host-testable asynchronous Web simulation controller ([`WebSimHost`])
//! supporting lazy `ngspice-wasm` Web Worker runs (with `MEMFS` library models)
//! and opt-in Local Power Mode (`ferroschem-cli sim-bridge`) `fetch` runs.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex};

use ferroschem_ui_egui::{FerroSchemUi, SimDelivery, WebSimBackendMode};

use crate::library_web::WebLibraryHost;

/// Default loopback endpoint for `ferroschem-cli sim-bridge`.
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

/// Validate a `sim-bridge` base URL (allows `https://` or loopback `http://127.0.0.1`,
/// `http://localhost`, `http://[::1]` with optional `:port`; strips trailing slashes).
pub fn validate_sim_bridge_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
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
    },
    CancelRun {
        run_id: u64,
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
            Self::CheckBridgeHealth { bridge_url } => f
                .debug_struct("CheckBridgeHealth")
                .field("bridge_url", bridge_url)
                .finish(),
            Self::CancelRun { run_id } => {
                f.debug_struct("CancelRun").field("run_id", run_id).finish()
            }
        }
    }
}

/// Health check payload returned by `ferroschem-cli sim-bridge` `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeHealthInfo {
    pub version: String,
    pub openvaf_version: Option<String>,
    pub pdk_vars: BTreeMap<String, String>,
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
    custom_dispatcher: Option<CustomSimDispatcher>,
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
            custom_dispatcher: Some(Box::new(dispatcher)),
        }
    }

    #[must_use]
    pub fn channel(&self) -> WebSimChannel {
        self.channel.clone()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        self.channel.set_context(ctx);
    }

    #[must_use]
    pub const fn has_active_run(&self) -> bool {
        self.active_run.is_some()
    }

    /// Route [`ferroschem_ui_egui::PlatformRequest::RunSimulation`] according to `ui.web_sim`.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_run(
        &mut self,
        ui: &mut FerroSchemUi,
        library: &WebLibraryHost,
        run_id: u64,
        tab_id: u64,
        deck: String,
        timeout_ms: u64,
        spiceinit: Option<String>,
        spiceinit_wasm: Option<String>,
    ) {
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
                        "Simulation execution is disabled in `.raw File Import Only` mode. Switch to In-Browser (ngspice-wasm) or Local Bridge (sim-bridge), or use Import .raw."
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
                            "Local Bridge requires a Bearer token. Start `ferroschem-cli sim-bridge` and paste its printed token in Setup & Log or Preferences."
                                .to_owned(),
                        ),
                    );
                    return;
                }
                let model_files = library.model_files_snapshot();
                self.active_run = Some((run_id, tab_id));
                self.emit_action(WebSimAction::RunBridge {
                    request: WebSimRunRequest {
                        run_id,
                        tab_id,
                        deck,
                        timeout_ms,
                        model_files,
                        spiceinit,
                    },
                    bridge_url: clean_url,
                    token: bridge_token.trim().to_owned(),
                });
            }
            WebSimBackendMode::InBrowserWasm => {
                let model_files = library.model_files_snapshot();
                self.active_run = Some((run_id, tab_id));
                self.emit_action(WebSimAction::RunWasmWorker(WebSimRunRequest {
                    run_id,
                    tab_id,
                    deck,
                    timeout_ms,
                    model_files,
                    spiceinit: spiceinit_wasm,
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

    /// Probe `GET <url>/health` on `ferroschem-cli sim-bridge`.
    pub fn dispatch_health_check(&self, url: String) {
        match validate_sim_bridge_url(&url) {
            Ok(clean_url) => {
                self.emit_action(WebSimAction::CheckBridgeHealth {
                    bridge_url: clean_url,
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
                WebSimAction::CancelRun { .. } => return,
            };
            self.channel.push_event(event);
        }
    }

    /// Drain completed simulation and health-check events into `ui`.
    pub fn pump_events(&mut self, ui: &mut FerroSchemUi) -> usize {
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
            }
        }
        applied
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_ui_egui::{SimRunStatus, WebBridgeHealth};

    use super::*;
    use crate::file_io::WebPickedFile;

    fn sample_tran_raw() -> Vec<u8> {
        b"Title: rc\nDate: today\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(out)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t2.5\n"
            .to_vec()
    }

    #[test]
    fn validates_sim_bridge_urls_safely() -> Result<(), String> {
        assert_eq!(
            validate_sim_bridge_url(" http://127.0.0.1:17410/ ")?,
            "http://127.0.0.1:17410"
        );
        assert_eq!(
            validate_sim_bridge_url("http://localhost:8080")?,
            "http://localhost:8080"
        );
        assert_eq!(
            validate_sim_bridge_url("http://[::1]:17410")?,
            "http://[::1]:17410"
        );
        assert_eq!(
            validate_sim_bridge_url("https://sim.example.org")?,
            "https://sim.example.org"
        );

        assert!(validate_sim_bridge_url("").is_err());
        assert!(validate_sim_bridge_url("http://evil.example.com:17410").is_err());
        assert!(validate_sim_bridge_url("http://127.0.0.1:17410/v1/sim").is_err());
        assert!(validate_sim_bridge_url("ftp://127.0.0.1").is_err());
        Ok(())
    }

    #[test]
    fn wasm_worker_dispatch_includes_memfs_models_and_delivers_results() -> Result<(), String> {
        let recorded: Arc<Mutex<Vec<WebSimAction>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded_cb = Arc::clone(&recorded);
        let mut host = WebSimHost::with_dispatcher(move |action, channel| {
            if let Ok(mut guard) = recorded_cb.lock() {
                guard.push(action.clone());
            }
            if let WebSimAction::RunWasmWorker(req) = action {
                channel.push_event(WebSimEvent::RunFinished {
                    run_id: req.run_id,
                    tab_id: req.tab_id,
                    outcome: Ok(SimDelivery {
                        raw_bytes: sample_tran_raw(),
                        log: "ngspice-47 done".to_owned(),
                        simulator_version: Some("ngspice-47".to_owned()),
                        duration_ms: Some(12),
                    }),
                });
            }
        });

        let mut ui = FerroSchemUi::new();
        ui.enable_web_sim();
        let mut lib = WebLibraryHost::new();
        lib.ingest_library_files(
            &mut ui,
            "my_pdk".to_owned(),
            vec![
                WebPickedFile::from_bytes("nfet.sym", b"v {}\n".to_vec(), None),
                WebPickedFile::from_bytes(
                    "models/nfet.lib",
                    b".model nfet nmos level=1\n".to_vec(),
                    None,
                ),
            ],
        )?;

        ui.trigger_run_sim();
        let reqs = ui.drain_platform_requests();
        let ferroschem_ui_egui::PlatformRequest::RunSimulation {
            run_id,
            tab_id,
            deck,
            timeout_ms,
            spiceinit,
            spiceinit_wasm,
            ..
        } = reqs.into_iter().next().ok_or("missing RunSimulation")?
        else {
            return Err("expected RunSimulation".to_owned());
        };
        host.dispatch_run(
            &mut ui,
            &lib,
            run_id,
            tab_id,
            deck,
            timeout_ms,
            spiceinit,
            spiceinit_wasm,
        );
        assert!(host.has_active_run());
        assert_eq!(host.pump_events(&mut ui), 1);
        assert!(!host.has_active_run());
        assert!(ui.session.sim_dataset().is_some());

        let actions = recorded.lock().map_err(|e| e.to_string())?;
        assert_eq!(actions.len(), 1);
        let WebSimAction::RunWasmWorker(req) = &actions[0] else {
            return Err("expected RunWasmWorker".to_owned());
        };
        assert_eq!(
            req.model_files,
            vec![(
                "my_pdk/models/nfet.lib".to_owned(),
                ".model nfet nmos level=1\n".to_owned()
            )]
        );
        Ok(())
    }

    #[test]
    fn local_bridge_requires_token_runs_health_and_redacts_debug() -> Result<(), String> {
        let recorded: Arc<Mutex<Vec<WebSimAction>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded_cb = Arc::clone(&recorded);
        let mut host = WebSimHost::with_dispatcher(move |action, channel| {
            if let Ok(mut guard) = recorded_cb.lock() {
                guard.push(action.clone());
            }
            match action {
                WebSimAction::CheckBridgeHealth { .. } => {
                    let mut pdk_vars = BTreeMap::new();
                    pdk_vars.insert(
                        "SKYWATER_MODELS".to_owned(),
                        "/pdk/sky130A/libs.tech/ngspice".to_owned(),
                    );
                    channel.push_event(WebSimEvent::BridgeHealth(Ok(BridgeHealthInfo {
                        version: "ngspice-47".to_owned(),
                        openvaf_version: None,
                        pdk_vars,
                    })));
                }
                WebSimAction::RunBridge { request, .. } => {
                    channel.push_event(WebSimEvent::RunFinished {
                        run_id: request.run_id,
                        tab_id: request.tab_id,
                        outcome: Ok(SimDelivery {
                            raw_bytes: sample_tran_raw(),
                            log: "bridge ok".to_owned(),
                            simulator_version: Some("ngspice-47".to_owned()),
                            duration_ms: Some(5),
                        }),
                    });
                }
                _ => {}
            }
        });

        let mut ui = FerroSchemUi::new();
        ui.enable_web_sim();
        let lib = WebLibraryHost::new();

        if let Some(cfg) = ui.web_sim.as_mut() {
            cfg.mode = WebSimBackendMode::LocalBridge;
        }
        // Missing token fails gracefully without dispatching.
        ui.trigger_run_sim();
        let _ = ui.drain_platform_requests();
        host.dispatch_run(
            &mut ui,
            &lib,
            1,
            1,
            "* d\n.end\n".to_owned(),
            5_000,
            None,
            None,
        );
        assert!(matches!(ui.sim_ui.status, SimRunStatus::Failed { .. }));

        // With token + health check:
        if let Some(cfg) = ui.web_sim.as_mut() {
            cfg.bridge_token = "tok-secret-value".to_owned();
        }
        host.dispatch_health_check("http://127.0.0.1:17410".to_owned());
        assert_eq!(host.pump_events(&mut ui), 1);
        assert_eq!(
            ui.web_sim.as_ref().map(|c| &c.bridge_health),
            Some(&WebBridgeHealth::Connected {
                version: "ngspice-47".to_owned()
            })
        );
        assert_eq!(
            ui.session
                .project_config()
                .pdk
                .vars
                .get("SKYWATER_MODELS")
                .map(String::as_str),
            Some("/pdk/sky130A/libs.tech/ngspice")
        );

        ui.trigger_run_sim();
        let _ = ui.drain_platform_requests();
        let run_id = ui.sim_ui.active_run_id.ok_or("missing active_run_id")?;
        host.dispatch_run(
            &mut ui,
            &lib,
            run_id,
            1,
            "* d\n.end\n".to_owned(),
            5_000,
            None,
            None,
        );
        assert_eq!(host.pump_events(&mut ui), 1);
        assert!(matches!(ui.sim_ui.status, SimRunStatus::Completed { .. }));

        let actions = recorded.lock().map_err(|e| e.to_string())?;
        let dbg = format!("{:?}", actions);
        assert!(!dbg.contains("tok-secret-value"));
        assert!(dbg.contains("[REDACTED]"));
        Ok(())
    }

    #[test]
    fn cancel_drops_late_worker_results_and_raw_only_fails_cleanly() {
        let mut host = WebSimHost::with_dispatcher(|action, channel| {
            if let WebSimAction::RunWasmWorker(req) = action {
                channel.push_event(WebSimEvent::RunFinished {
                    run_id: req.run_id,
                    tab_id: req.tab_id,
                    outcome: Ok(SimDelivery {
                        raw_bytes: sample_tran_raw(),
                        log: "late".to_owned(),
                        simulator_version: None,
                        duration_ms: None,
                    }),
                });
            }
        });
        let mut ui = FerroSchemUi::new();
        ui.enable_web_sim();
        let lib = WebLibraryHost::new();

        host.dispatch_run(
            &mut ui,
            &lib,
            99,
            1,
            "* d\n.end\n".to_owned(),
            1_000,
            None,
            None,
        );
        host.dispatch_cancel(99);
        assert!(!host.has_active_run());
        assert_eq!(host.pump_events(&mut ui), 0);
        assert!(ui.session.sim_dataset().is_none());

        if let Some(cfg) = ui.web_sim.as_mut() {
            cfg.mode = WebSimBackendMode::RawOnly;
        }
        ui.trigger_run_sim();
        let _ = ui.drain_platform_requests();
        if let Some(rid) = ui.sim_ui.active_run_id {
            host.dispatch_run(
                &mut ui,
                &lib,
                rid,
                1,
                "* d\n.end\n".to_owned(),
                1_000,
                None,
                None,
            );
        }
        assert!(matches!(ui.sim_ui.status, SimRunStatus::Failed { .. }));
    }
}
