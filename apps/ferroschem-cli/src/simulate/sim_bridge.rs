// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli sim-bridge` subcommand: opt-in loopback HTTP/1.1 bridge
//! allowing the FerroSchem Web IDE ("Local Power Mode") to invoke native
//! `ngspice` and the layout tools safely with 256-bit Bearer token auth, strict CORS origin
//! allowlisting, single-flight execution, and deck safety guards.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ferroschem_engine::base64;
use ferroschem_mcp::control::{constant_time_eq, generate_token};
use ferroschem_sim::{
    DEFAULT_TIMEOUT_MS, MAX_DECK_BYTES, MAX_EXTRA_FILE_BYTES, MAX_EXTRA_FILES, MAX_RAW_BYTES,
    NativeNgspiceBackend, OpenVafCompiler, OpenVafConfig, SimBackend, SimError, SimRequest,
};
use serde_json::{Value, json};

use crate::print_usage;

pub(crate) const DEFAULT_BRIDGE_PORT: u16 = 17410;
const MAX_HTTP_HEADER_BYTES: usize = 32 * 1024;
/// A mixed run carries its deck, model files and the blocks' sources. JSON writes line ends and
/// quotes as two bytes, so the files get a quarter more than their own limit.
const MAX_BRIDGE_BODY_BYTES: usize = MAX_DECK_BYTES
    + MAX_EXTRA_FILE_BYTES
    + MAX_EXTRA_FILE_BYTES / 4
    + crate::sim_bridge_hdl::MAX_HDL_BODY_BYTES
    + 64 * 1024;
const HTTP_IO_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub(crate) struct SimBridgeConfig {
    pub(crate) port: u16,
    pub(crate) token: String,
    pub(crate) allowed_origins: Vec<String>,
    pub(crate) sandbox_include_dirs: Vec<PathBuf>,
    pub(crate) timeout_ms: u64,
    pub(crate) ngspice_bin: Option<PathBuf>,
    pub(crate) openvaf_bin: Option<PathBuf>,
    pub(crate) osdi_cache_dir: Option<PathBuf>,
    pub(crate) json_startup: bool,
    /// Let Verilog and VHDL that runs commands through (`--trust-hdl`).
    pub(crate) trust_hdl: bool,
}

fn next_flag(args: &[String], idx: &mut usize, flag: &str) -> Result<String, String> {
    *idx += 1;
    args.get(*idx)
        .cloned()
        .ok_or_else(|| format!("missing value after `{flag}`"))
}

pub(crate) fn parse_sim_bridge_args(args: &[String]) -> Result<SimBridgeConfig, String> {
    let mut port = DEFAULT_BRIDGE_PORT;
    let mut token: Option<String> = None;
    let mut allowed_origins = Vec::new();
    let mut sandbox_include_dirs = Vec::new();
    let mut timeout_ms = DEFAULT_TIMEOUT_MS;
    let mut ngspice_bin: Option<PathBuf> = None;
    let mut openvaf_bin: Option<PathBuf> = None;
    let mut osdi_cache_dir: Option<PathBuf> = None;
    let mut json_startup = false;
    let mut trust_hdl = false;

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "--port" => {
                let p = next_flag(args, &mut i, "--port")?;
                port = p
                    .parse::<u16>()
                    .map_err(|_| format!("invalid `--port` `{p}`"))?;
            }
            "--token" => {
                let tok = next_flag(args, &mut i, "--token")?;
                if tok.trim().is_empty() {
                    return Err("`--token` cannot be empty".to_owned());
                }
                token = Some(tok);
            }
            "--allow-origin" => {
                allowed_origins.push(next_flag(args, &mut i, "--allow-origin")?);
            }
            "--sandbox-includes" => {
                sandbox_include_dirs.push(PathBuf::from(next_flag(
                    args,
                    &mut i,
                    "--sandbox-includes",
                )?));
            }
            "--timeout" => {
                let secs = next_flag(args, &mut i, "--timeout")?
                    .parse::<u64>()
                    .map_err(|_| "invalid `--timeout` seconds".to_owned())?;
                timeout_ms = secs.saturating_mul(1_000);
            }
            "--ngspice" => {
                ngspice_bin = Some(PathBuf::from(next_flag(args, &mut i, "--ngspice")?));
            }
            "--openvaf" => {
                openvaf_bin = Some(PathBuf::from(next_flag(args, &mut i, "--openvaf")?));
            }
            "--osdi-cache" => {
                osdi_cache_dir = Some(PathBuf::from(next_flag(args, &mut i, "--osdi-cache")?));
            }
            "--json" => {
                json_startup = true;
            }
            "--trust-hdl" => {
                trust_hdl = true;
            }
            "--help" | "-h" => {
                print_usage();
                return Err("help requested".to_owned());
            }
            flag => return Err(format!("unknown flag `{flag}`")),
        }
        i += 1;
    }

    let resolved_token = match token {
        Some(t) => t,
        None => generate_token()?,
    };

    Ok(SimBridgeConfig {
        port,
        token: resolved_token,
        allowed_origins,
        sandbox_include_dirs,
        timeout_ms,
        ngspice_bin,
        openvaf_bin,
        osdi_cache_dir,
        json_startup,
        trust_hdl,
    })
}

pub(crate) fn run_sim_bridge(args: &[String]) -> Result<(), String> {
    let cfg = parse_sim_bridge_args(args)?;
    let mut backend = match &cfg.ngspice_bin {
        Some(bin) => NativeNgspiceBackend::with_binary(bin),
        None => NativeNgspiceBackend::default(),
    };
    backend.default_timeout_ms = cfg.timeout_ms;

    let mut opv_cfg = OpenVafConfig {
        timeout_ms: cfg.timeout_ms,
        allowed_source_dirs: None,
        ..OpenVafConfig::default()
    };
    if let Some(bin) = &cfg.openvaf_bin {
        opv_cfg.binary = bin.clone();
    }
    if let Some(cache) = &cfg.osdi_cache_dir {
        opv_cfg.cache_dir = cache.clone();
    }
    let openvaf = OpenVafCompiler::with_config(opv_cfg);
    let openvaf_version = openvaf.probe_version().ok();

    if !cfg.sandbox_include_dirs.is_empty() {
        let mut dirs = cfg.sandbox_include_dirs.clone();
        let _ = std::fs::create_dir_all(&openvaf.config.cache_dir);
        dirs.push(openvaf.config.cache_dir.clone());
        backend.sandbox_include_dirs = Some(dirs);
    }
    let ngspice_version = backend.probe_version().map_err(|e| e.to_string())?;

    let bind_addr = SocketAddr::from(([127, 0, 0, 1], cfg.port));
    let listener = TcpListener::bind(bind_addr)
        .map_err(|e| format!("failed to bind sim-bridge on {bind_addr}: {e}"))?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| format!("failed to inspect local_addr: {e}"))?;

    let (pdk_vars, pdk_model_dirs) = derive_pdk_env_from_sandbox_dirs(&cfg.sandbox_include_dirs);
    let hdl = crate::sim_bridge_hdl::HdlBridge {
        backends: ferroschem_hdl::native::native_backends(),
        trust_hdl: cfg.trust_hdl,
        timeout_ms: cfg.timeout_ms,
    };
    let hdl_health = hdl.health();
    let layout = crate::sim_bridge_layout::LayoutBridge::new(pdk_vars.get("PDK_ROOT"));

    if cfg.json_startup {
        let info = json!({
            "addr": local_addr.to_string(),
            "token": cfg.token,
            "ngspice_version": ngspice_version,
            "openvaf_version": openvaf_version,
            "allowed_origins": cfg.allowed_origins,
            "pdk_vars": pdk_vars,
            "hdl": hdl_health,
            "layout": layout.health(),
        });
        println!("{info}");
        let _ = io::stdout().flush();
    } else {
        println!(
            "ferroschem sim-bridge listening on http://{local_addr} ({ngspice_version})\n  token: {}",
            cfg.token
        );
        let _ = io::stdout().flush();
    }

    let state = Arc::new(BridgeState {
        backend,
        openvaf,
        ngspice_version,
        openvaf_version,
        token: cfg.token,
        allowed_origins: cfg.allowed_origins,
        pdk_vars,
        pdk_model_dirs,
        hdl,
        hdl_health,
        layout,
        run_lock: Mutex::new(()),
        check_lock: Mutex::new(()),
    });

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let state_ref = Arc::clone(&state);
                std::thread::spawn(move || {
                    let _ = handle_http_connection(stream, &state_ref);
                });
            }
            Err(err) => {
                eprintln!("sim-bridge accept error: {err}");
            }
        }
    }
    Ok(())
}

struct BridgeState {
    backend: NativeNgspiceBackend,
    openvaf: OpenVafCompiler,
    ngspice_version: String,
    openvaf_version: Option<String>,
    token: String,
    allowed_origins: Vec<String>,
    pdk_vars: BTreeMap<String, String>,
    pdk_model_dirs: Vec<String>,
    hdl: crate::sim_bridge_hdl::HdlBridge,
    /// What the digital simulators can do, read once at start.
    hdl_health: Value,
    layout: crate::sim_bridge_layout::LayoutBridge,
    run_lock: Mutex<()>,
    /// A layout check can take many minutes; simulations go on meanwhile.
    check_lock: Mutex<()>,
}

fn record_pdk_dir(
    pdk_dir: &Path,
    vars: &mut BTreeMap<String, String>,
    model_dirs: &mut Vec<String>,
) {
    let Some(pdk_name) = pdk_dir.file_name().and_then(|s| s.to_str()) else {
        return;
    };
    let ngspice_dir = pdk_dir.join("libs.tech").join("ngspice");
    if !ngspice_dir.is_dir() {
        return;
    }
    let ng_str = ngspice_dir.to_string_lossy().into_owned();
    if !model_dirs.contains(&ng_str) {
        model_dirs.push(ng_str.clone());
    }
    if let Some(parent) = pdk_dir.parent() {
        vars.entry("PDK_ROOT".to_owned())
            .or_insert_with(|| parent.to_string_lossy().into_owned());
    }
    let lower = pdk_name.to_ascii_lowercase();
    if lower.starts_with("sky130") {
        vars.entry("SKYWATER_MODELS".to_owned())
            .or_insert_with(|| ng_str.clone());
        let stdcells = pdk_dir
            .join("libs.ref")
            .join("sky130_fd_sc_hd")
            .join("spice");
        if stdcells.is_dir() {
            vars.entry("SKYWATER_STDCELLS".to_owned())
                .or_insert_with(|| stdcells.to_string_lossy().into_owned());
        }
    } else if lower.starts_with("gf180mcu") {
        vars.entry("GF180MCU_MODELS".to_owned())
            .or_insert_with(|| ng_str.clone());
        vars.entry("180MCU_MODELS".to_owned()).or_insert(ng_str);
    } else if lower.contains("sg13g2") {
        let models_sub = ngspice_dir.join("models");
        let chosen = if models_sub.is_dir() {
            models_sub.to_string_lossy().into_owned()
        } else {
            ng_str
        };
        vars.entry("IHP_MODELS".to_owned())
            .or_insert_with(|| chosen.clone());
        vars.entry("SG13G2_MODELS".to_owned())
            .or_insert_with(|| chosen.clone());
        vars.entry("MODELS_NGSPICE".to_owned()).or_insert(chosen);
    }
}

pub(crate) fn derive_pdk_env_from_sandbox_dirs(
    dirs: &[PathBuf],
) -> (BTreeMap<String, String>, Vec<String>) {
    let mut vars = BTreeMap::new();
    let mut model_dirs = Vec::new();
    for dir in dirs {
        if dir.join("libs.tech").join("ngspice").is_dir() {
            record_pdk_dir(dir, &mut vars, &mut model_dirs);
            continue;
        }
        if dir.file_name().and_then(|s| s.to_str()) == Some("xschem")
            && let Some(tech) = dir.parent()
            && tech.file_name().and_then(|s| s.to_str()) == Some("libs.tech")
            && let Some(pdk_dir) = tech.parent()
        {
            record_pdk_dir(pdk_dir, &mut vars, &mut model_dirs);
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut subdirs: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            subdirs.sort();
            for sub in subdirs {
                if sub.join("libs.tech").join("ngspice").is_dir() {
                    record_pdk_dir(&sub, &mut vars, &mut model_dirs);
                }
            }
        }
    }
    (vars, model_dirs)
}

fn auto_stage_bridge_spiceinit(
    deck: &str,
    pdk_model_dirs: &[String],
    pdk_vars: &BTreeMap<String, String>,
) -> Option<String> {
    if pdk_model_dirs.is_empty() {
        return None;
    }
    let matched: Vec<String> = pdk_model_dirs
        .iter()
        .filter(|dir| {
            if deck.contains(dir.as_str()) {
                return true;
            }
            Path::new(dir.as_str())
                .parent()
                .and_then(Path::parent)
                .and_then(|p| p.to_str())
                .is_some_and(|pdk_root| deck.contains(pdk_root))
        })
        .cloned()
        .collect();
    if matched.is_empty() {
        return None;
    }
    let (init_path, base_dir) = ferroschem_sim::discover_pdk_spiceinit_checked(&matched, None)
        .ok()
        .flatten()?;
    let file = std::fs::File::open(&init_path).ok()?;
    let mut buf = Vec::new();
    file.take((ferroschem_sim::MAX_SPICEINIT_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() > ferroschem_sim::MAX_SPICEINIT_BYTES {
        return None;
    }
    let raw = String::from_utf8(buf).ok()?;
    let sanitized =
        ferroschem_sim::sanitize_spiceinit(&raw, Some(&base_dir.to_string_lossy()), pdk_vars)
            .ok()?;
    (!sanitized.text.trim().is_empty()).then_some(sanitized.text)
}

/// Strict CORS origin check: never permits `*`, permits loopback `localhost`/`127.0.0.1`
/// (with optional port), `https://schem.ferromicro.org`, and explicit `--allow-origin` entries.
pub(crate) fn is_allowed_origin(origin: &str, extra_allowed: &[String]) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() || trimmed == "*" || trimmed.eq_ignore_ascii_case("null") {
        return false;
    }
    if trimmed == "https://schem.ferromicro.org" {
        return true;
    }
    if extra_allowed.iter().any(|allowed| allowed == trimmed) {
        return true;
    }
    is_http_loopback_origin(trimmed, "http://localhost")
        || is_http_loopback_origin(trimmed, "http://127.0.0.1")
}

fn is_http_loopback_origin(origin: &str, base: &str) -> bool {
    let Some(rest) = origin.strip_prefix(base) else {
        return false;
    };
    if rest.is_empty() {
        return true;
    }
    let Some(port_str) = rest.strip_prefix(':') else {
        return false;
    };
    !port_str.is_empty()
        && port_str.bytes().all(|b| b.is_ascii_digit())
        && port_str.parse::<u16>().is_ok()
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    origin: Option<String>,
    authorization: Option<String>,
    body: Vec<u8>,
}

fn handle_http_connection(mut stream: TcpStream, state: &BridgeState) -> io::Result<()> {
    let _ = stream.set_read_timeout(Some(HTTP_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HTTP_IO_TIMEOUT));

    let req = match read_http_request(&stream) {
        Ok(req) => req,
        Err((status, reason, msg)) => {
            return write_json_response(
                &mut stream,
                status,
                reason,
                None,
                &json!({ "error": msg }),
            );
        }
    };

    let allowed_origin = if let Some(origin) = req.origin.as_deref() {
        if !is_allowed_origin(origin, &state.allowed_origins) {
            return write_json_response(
                &mut stream,
                403,
                "Forbidden",
                None,
                &json!({ "error": "origin not in sim-bridge CORS allowlist" }),
            );
        }
        Some(origin)
    } else {
        None
    };

    if req.method == "OPTIONS" {
        return write_empty_response(&mut stream, 204, "No Content", allowed_origin);
    }

    if req.method == "GET" && req.path == "/health" {
        // The answer is open to all, but a caller that sends a token learns whether it is right.
        if req.authorization.is_some() && !verify_bearer(req.authorization.as_deref(), &state.token)
        {
            return write_json_response(
                &mut stream,
                401,
                "Unauthorized",
                allowed_origin,
                &json!({ "error": "missing or invalid Bearer token" }),
            );
        }
        return write_json_response(
            &mut stream,
            200,
            "OK",
            allowed_origin,
            &json!({
                "status": "ok",
                "backend": state.backend.name(),
                "ngspice_version": state.ngspice_version,
                "openvaf_available": state.openvaf_version.is_some(),
                "openvaf_version": state.openvaf_version,
                "max_deck_bytes": MAX_DECK_BYTES,
                "max_raw_bytes": MAX_RAW_BYTES,
                "pdk_vars": state.pdk_vars,
                "hdl": state.hdl_health,
                "layout": state.layout.health(),
            }),
        );
    }

    if req.method == "POST" && (req.path == "/v1/hdl/lint" || req.path == "/v1/hdl/run") {
        if !verify_bearer(req.authorization.as_deref(), &state.token) {
            return write_json_response(
                &mut stream,
                401,
                "Unauthorized",
                allowed_origin,
                &json!({ "error": "missing or invalid Bearer token" }),
            );
        }
        let Ok(_guard) = state.run_lock.try_lock() else {
            return write_json_response(
                &mut stream,
                429,
                "Too Many Requests",
                allowed_origin,
                &json!({ "error": "another job is already running on sim-bridge" }),
            );
        };
        let (status, reason, body) = state.hdl.handle(&req.body, req.path == "/v1/hdl/lint");
        return write_json_response(&mut stream, status, reason, allowed_origin, &body);
    }

    if req.method == "POST" && req.path == "/v1/verify/run" {
        if !verify_bearer(req.authorization.as_deref(), &state.token) {
            return write_json_response(
                &mut stream,
                401,
                "Unauthorized",
                allowed_origin,
                &json!({ "error": "missing or invalid Bearer token" }),
            );
        }
        // A check that was just stopped needs a moment to end its tool.
        let mut guard = state.check_lock.try_lock();
        for _ in 0..30 {
            if guard.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            guard = state.check_lock.try_lock();
        }
        let Ok(_guard) = guard else {
            return write_json_response(
                &mut stream,
                429,
                "Too Many Requests",
                allowed_origin,
                &json!({ "error": "another layout check is already running on sim-bridge" }),
            );
        };
        // The length is not known yet: the answer ends when the connection does.
        let mut head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
             Cache-Control: no-store\r\nConnection: close\r\n"
            .to_owned();
        write_cors_headers(&mut head, allowed_origin);
        head.push_str("\r\n");
        stream.write_all(head.as_bytes())?;
        stream.flush()?;
        return state.layout.serve(&mut stream, req.body);
    }

    if req.method == "POST" && req.path == "/v1/layout/cells" {
        if !verify_bearer(req.authorization.as_deref(), &state.token) {
            return write_json_response(
                &mut stream,
                401,
                "Unauthorized",
                allowed_origin,
                &json!({ "error": "missing or invalid Bearer token" }),
            );
        }
        return match state.layout.cells(&req.body) {
            Ok(body) => write_json_response(&mut stream, 200, "OK", allowed_origin, &body),
            Err(why) => write_json_response(
                &mut stream,
                422,
                "Unprocessable Entity",
                allowed_origin,
                &json!({ "error": why }),
            ),
        };
    }

    if req.method == "POST" && req.path == "/v1/models/fetch" {
        if !verify_bearer(req.authorization.as_deref(), &state.token) {
            return write_json_response(
                &mut stream,
                401,
                "Unauthorized",
                allowed_origin,
                &json!({ "error": "missing or invalid Bearer token" }),
            );
        }
        let (status, reason, body) = crate::sim_bridge_models::handle_model_fetch_request(
            &req.body,
            &crate::sim_bridge_models::UreqFetcher::new(),
        );
        return write_json_response(&mut stream, status, reason, allowed_origin, &body);
    }

    if req.method == "POST" && req.path == "/v1/veriloga/compile" {
        if !verify_bearer(req.authorization.as_deref(), &state.token) {
            return write_json_response(
                &mut stream,
                401,
                "Unauthorized",
                allowed_origin,
                &json!({ "error": "missing or invalid Bearer token" }),
            );
        }
        let Ok(_guard) = state.run_lock.try_lock() else {
            return write_json_response(
                &mut stream,
                429,
                "Too Many Requests",
                allowed_origin,
                &json!({ "error": "another job is already running on sim-bridge" }),
            );
        };
        let (status, reason, body) =
            crate::sim_bridge_veriloga::handle_veriloga_compile_request(&state.openvaf, &req.body);
        return write_json_response(&mut stream, status, reason, allowed_origin, &body);
    }

    if req.method == "POST" && req.path == "/v1/sim/run" {
        if !verify_bearer(req.authorization.as_deref(), &state.token) {
            return write_json_response(
                &mut stream,
                401,
                "Unauthorized",
                allowed_origin,
                &json!({ "error": "missing or invalid Bearer token" }),
            );
        }

        let Ok(_guard) = state.run_lock.try_lock() else {
            return write_json_response(
                &mut stream,
                429,
                "Too Many Requests",
                allowed_origin,
                &json!({ "error": "another simulation is already running on sim-bridge" }),
            );
        };

        let body_json: Value = match serde_json::from_slice(&req.body) {
            Ok(v) => v,
            Err(e) => {
                return write_json_response(
                    &mut stream,
                    400,
                    "Bad Request",
                    allowed_origin,
                    &json!({ "error": format!("invalid JSON request body: {e}") }),
                );
            }
        };
        let Some(deck) = body_json.get("deck").and_then(Value::as_str) else {
            return write_json_response(
                &mut stream,
                400,
                "Bad Request",
                allowed_origin,
                &json!({ "error": "missing string field `deck`" }),
            );
        };
        let timeout_ms = body_json
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .unwrap_or(state.backend.default_timeout_ms);
        let extra_files = match parse_model_files(body_json.get("model_files")) {
            Ok(files) => files,
            Err((status, reason, msg)) => {
                return write_json_response(
                    &mut stream,
                    status,
                    reason,
                    allowed_origin,
                    &json!({ "error": msg }),
                );
            }
        };
        let spiceinit = match body_json.get("spiceinit") {
            None | Some(Value::Null) => {
                auto_stage_bridge_spiceinit(deck, &state.pdk_model_dirs, &state.pdk_vars)
            }
            Some(Value::String(s)) if s.trim().is_empty() => {
                auto_stage_bridge_spiceinit(deck, &state.pdk_model_dirs, &state.pdk_vars)
            }
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => {
                return write_json_response(
                    &mut stream,
                    400,
                    "Bad Request",
                    allowed_origin,
                    &json!({ "error": "field `spiceinit` must be a string" }),
                );
            }
        };

        let mut files = extra_files.iter();
        let safe = ferroschem_sim::validate_bridge_control_safety(deck).and_then(|()| {
            files.try_for_each(|(_, text)| ferroschem_sim::validate_bridge_file(text))
        });
        if let Err(err) = safe {
            return write_json_response(
                &mut stream,
                400,
                "Bad Request",
                allowed_origin,
                &json!({ "error": err.to_string() }),
            );
        }

        let mut sim_req = SimRequest {
            deck: deck.to_owned(),
            timeout_ms,
            working_dir: None,
            extra_files,
            cosim: Default::default(),
            spiceinit,
        };
        // Verilog and VHDL blocks are built here, with this machine's simulators.
        let build_log = match body_json.get("cosim") {
            None | Some(Value::Null) => String::new(),
            Some(plan) => match state.hdl.build_blocks(&mut sim_req, plan) {
                Ok(log) => log,
                Err((status, reason, body)) => {
                    return write_json_response(&mut stream, status, reason, allowed_origin, &body);
                }
            },
        };
        return match state.backend.run(&sim_req) {
            Ok(out) => write_json_response(
                &mut stream,
                200,
                "OK",
                allowed_origin,
                &json!({
                    "raw_base64": base64::encode(&out.raw_bytes),
                    "log": format!("{build_log}{}", out.log),
                    "exit_code": out.exit_code,
                    "duration_ms": out.duration_ms,
                    "simulator_version": out.simulator_version,
                    "digital_vcd_base64": out.digital_vcd.as_deref().map(base64::encode),
                }),
            ),
            Err(SimError::UnsafeDeck(msg) | SimError::InvalidConfig(msg)) => write_json_response(
                &mut stream,
                400,
                "Bad Request",
                allowed_origin,
                &json!({ "error": msg }),
            ),
            Err(SimError::LimitExceeded(msg)) => write_json_response(
                &mut stream,
                413,
                "Payload Too Large",
                allowed_origin,
                &json!({ "error": msg }),
            ),
            Err(SimError::Timeout { timeout_ms }) => write_json_response(
                &mut stream,
                504,
                "Gateway Timeout",
                allowed_origin,
                &json!({ "error": format!("simulation timed out after {timeout_ms} ms") }),
            ),
            Err(SimError::BackendUnavailable(msg)) => write_json_response(
                &mut stream,
                503,
                "Service Unavailable",
                allowed_origin,
                &json!({ "error": msg }),
            ),
            Err(err) => write_json_response(
                &mut stream,
                422,
                "Unprocessable Entity",
                allowed_origin,
                &json!({ "error": err.to_string() }),
            ),
        };
    }

    write_json_response(
        &mut stream,
        404,
        "Not Found",
        allowed_origin,
        &json!({ "error": format!("unknown route {} {}", req.method, req.path) }),
    )
}

type ModelFilePair = (String, String);
type BridgeHttpError = (u16, &'static str, String);

fn parse_model_files(raw: Option<&Value>) -> Result<Vec<ModelFilePair>, BridgeHttpError> {
    let Some(val) = raw else {
        return Ok(Vec::new());
    };
    let Some(arr) = val.as_array() else {
        return Err((
            400,
            "Bad Request",
            "`model_files` must be an array of [path, content] pairs".to_owned(),
        ));
    };
    if arr.len() > MAX_EXTRA_FILES {
        return Err((
            413,
            "Payload Too Large",
            format!("`model_files` count exceeds {MAX_EXTRA_FILES} limit"),
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut total_bytes = 0usize;
    for entry in arr {
        let Some(pair) = entry.as_array() else {
            return Err((
                400,
                "Bad Request",
                "each `model_files` entry must be a [path, content] pair".to_owned(),
            ));
        };
        let Some(path) = pair.first().and_then(Value::as_str) else {
            return Err((
                400,
                "Bad Request",
                "each `model_files` entry must have string path".to_owned(),
            ));
        };
        let Some(text) = pair.get(1).and_then(Value::as_str) else {
            return Err((
                400,
                "Bad Request",
                "each `model_files` entry must have string content".to_owned(),
            ));
        };
        total_bytes = total_bytes.saturating_add(text.len());
        if total_bytes > MAX_EXTRA_FILE_BYTES {
            return Err((
                413,
                "Payload Too Large",
                format!("`model_files` total size exceeds {MAX_EXTRA_FILE_BYTES} bytes"),
            ));
        }
        out.push((path.to_owned(), text.to_owned()));
    }
    Ok(out)
}

fn verify_bearer(auth_header: Option<&str>, expected_token: &str) -> bool {
    let Some(raw) = auth_header else {
        return false;
    };
    let trimmed = raw.trim();
    let Some(prefix) = trimmed.get(..7) else {
        return false;
    };
    if !prefix.eq_ignore_ascii_case("bearer ") {
        return false;
    }
    let provided = trimmed.get(7..).unwrap_or("").trim();
    constant_time_eq(provided.as_bytes(), expected_token.as_bytes())
}

fn read_http_request(stream: &TcpStream) -> Result<ParsedHttpRequest, (u16, &'static str, String)> {
    let mut reader = BufReader::new(stream);
    let mut header_bytes = 0_usize;
    let mut lines: Vec<String> = Vec::new();

    loop {
        let mut line = String::new();
        let mut line_reader = reader.by_ref().take((MAX_HTTP_HEADER_BYTES + 1) as u64);
        let n = line_reader
            .read_line(&mut line)
            .map_err(|e| (400, "Bad Request", format!("read failed: {e}")))?;
        if n == 0 {
            return Err((
                400,
                "Bad Request",
                "unexpected EOF in HTTP headers".to_owned(),
            ));
        }
        header_bytes = header_bytes.saturating_add(n);
        if header_bytes > MAX_HTTP_HEADER_BYTES {
            return Err((
                431,
                "Request Header Fields Too Large",
                "HTTP headers exceed 32 KiB limit".to_owned(),
            ));
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        lines.push(trimmed.to_owned());
    }

    let request_line = lines
        .first()
        .ok_or_else(|| (400, "Bad Request", "missing HTTP request line".to_owned()))?;
    let mut req_parts = request_line.split_ascii_whitespace();
    let method = req_parts
        .next()
        .ok_or_else(|| (400, "Bad Request", "missing HTTP method".to_owned()))?
        .to_ascii_uppercase();
    let raw_target = req_parts
        .next()
        .ok_or_else(|| (400, "Bad Request", "missing HTTP path".to_owned()))?;
    let path = raw_target
        .split('?')
        .next()
        .unwrap_or(raw_target)
        .to_owned();

    let mut origin: Option<String> = None;
    let mut authorization: Option<String> = None;
    let mut content_length: usize = 0;

    for hdr in lines.iter().skip(1) {
        let Some((name, val)) = hdr.split_once(':') else {
            continue;
        };
        let key = name.trim().to_ascii_lowercase();
        let val = val.trim();
        if key == "origin" {
            origin = Some(val.to_owned());
        } else if key == "authorization" {
            authorization = Some(val.to_owned());
        } else if key == "content-length" {
            content_length = val.parse::<usize>().map_err(|_| {
                (
                    400,
                    "Bad Request",
                    "invalid Content-Length header".to_owned(),
                )
            })?;
        } else if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
            return Err((
                411,
                "Length Required",
                "chunked transfer-encoding is not supported".to_owned(),
            ));
        }
    }

    if content_length > MAX_BRIDGE_BODY_BYTES {
        return Err((
            413,
            "Payload Too Large",
            format!("request body exceeds {MAX_BRIDGE_BODY_BYTES} bytes"),
        ));
    }

    // Grows with what arrives: a header alone reserves no memory.
    let mut body = Vec::new();
    reader
        .take(content_length as u64)
        .read_to_end(&mut body)
        .map_err(|e| (400, "Bad Request", format!("incomplete request body: {e}")))?;
    if body.len() < content_length {
        return Err((
            400,
            "Bad Request",
            "incomplete request body: the connection closed early".to_owned(),
        ));
    }

    Ok(ParsedHttpRequest {
        method,
        path,
        origin,
        authorization,
        body,
    })
}

fn write_cors_headers(out: &mut String, allowed_origin: Option<&str>) {
    if let Some(origin) = allowed_origin {
        out.push_str(&format!(
            "Access-Control-Allow-Origin: {origin}\r\n\
             Vary: Origin\r\n\
             Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
             Access-Control-Allow-Headers: Authorization, Content-Type\r\n\
             Access-Control-Max-Age: 600\r\n"
        ));
    }
}

fn write_empty_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    allowed_origin: Option<&str>,
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Length: 0\r\n\
         Connection: close\r\n"
    );
    write_cors_headers(&mut head, allowed_origin);
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.flush()
}

fn write_json_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    allowed_origin: Option<&str>,
    body: &Value,
) -> io::Result<()> {
    let json_bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n",
        json_bytes.len()
    );
    write_cors_headers(&mut head, allowed_origin);
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&json_bytes)?;
    stream.flush()
}

#[cfg(test)]
mod tests;
