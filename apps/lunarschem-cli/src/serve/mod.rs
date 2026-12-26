// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli serve`: the web app from this computer, with this computer's workspace folder,
//! tools and libraries (ADR 0047). One address answers for the app's files, the workspace and the
//! bridge that runs the tools. Everything but the app's own files needs the key of this run.

mod design;
mod libraries;
mod options;
mod pages;
mod workspace_api;

use std::io::{self, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use lunarschem_sim::DEFAULT_TIMEOUT_MS;
use lunarschem_toolpaths::{Layer, Tool};
use serde_json::{Value, json};

use crate::simulate::http::{
    HTTP_IO_TIMEOUT, HttpRefusal, ParsedHttpRequest, read_http_request, verify_bearer,
    write_json_response,
};
use crate::simulate::sim_bridge::{BridgeState, SimBridgeConfig, answer_bridge};
use options::{ServeOptions, parse_serve_args};
use pages::Pages;

/// Requests answered at once; more are turned away.
const MAX_CONNECTIONS: usize = 64;

pub(crate) struct ServeState {
    /// The one folder this run shows and changes.
    root: PathBuf,
    lib_dirs: Vec<PathBuf>,
    pages: Pages,
    bridge: BridgeState,
    /// Held while files change, so that two windows do not save over each other.
    writing: Mutex<()>,
    open: AtomicUsize,
}

pub(crate) fn run_serve(args: &[String]) -> Result<(), String> {
    let Some(options) = parse_serve_args(args)? else {
        crate::print_usage();
        return Ok(());
    };
    let ServeOptions {
        folder,
        host,
        port,
        token,
        web_dir,
        lib_dirs,
        timeout_ms,
        trust_hdl,
        json: json_startup,
    } = options;
    let root = lunarschem_files::real_path(&folder)
        .ok()
        .filter(|dir| dir.is_dir())
        .ok_or_else(|| format!("{} is not a folder", folder.display()))?;
    let pages = Pages::find(web_dir)?;

    lunarschem_toolpaths::init_search_dirs();
    use_desktop_tool_paths();
    // The settings of the workspace name tools and libraries too.
    let mut session = lunarschem_engine::Session::new();
    session.open_workspace(&root).map_err(|e| e.to_string())?;
    session.trust_workspace_tools(true);

    let pdk_dirs = libraries::pdk_folders(&libraries::provider(&root, &lib_dirs));
    let bridge = BridgeState::new(SimBridgeConfig {
        port,
        token,
        allowed_origins: Vec::new(),
        sandbox_include_dirs: Vec::new(),
        timeout_ms: timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS),
        ngspice_bin: None,
        openvaf_bin: None,
        osdi_cache_dir: None,
        json_startup,
        pdk_dirs,
        workspace: Some(root.clone()),
        trust_hdl,
    })?;

    let listener = TcpListener::bind(SocketAddr::new(host, port)).map_err(|e| {
        format!("cannot listen on {host} port {port}: {e} (choose another with --host or --port)")
    })?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("cannot read the address in use: {e}"))?;
    let state = Arc::new(ServeState {
        root,
        lib_dirs,
        pages,
        bridge,
        writing: Mutex::new(()),
        open: AtomicUsize::new(0),
    });
    announce(&state, addr, json_startup);
    let packing = Arc::clone(&state);
    std::thread::spawn(move || packing.pages.pack_engine());

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                if state.open.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTIONS {
                    state.open.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let state = Arc::clone(&state);
                std::thread::spawn(move || {
                    let _ = answer(stream, &state);
                    state.open.fetch_sub(1, Ordering::Relaxed);
                });
            }
            Err(err) => eprintln!("serve: {err}"),
        }
    }
    Ok(())
}

/// Use the tool paths from the desktop app's Preferences > Tools, below the workspace's own.
fn use_desktop_tool_paths() {
    let Some(text) =
        lunarschem_toolpaths::desktop_prefs_path().and_then(|p| std::fs::read_to_string(p).ok())
    else {
        return;
    };
    let prefs: Value = serde_json::from_str(&text).unwrap_or_default();
    let tools = prefs["workspaces"]["tool_overrides"].as_object();
    let paths = tools
        .into_iter()
        .flatten()
        .filter_map(|(key, path)| Some((Tool::from_key(key)?, path.as_str()?.to_owned())))
        .collect();
    lunarschem_toolpaths::set_layer(Layer::Preferences, paths);
}

/// This computer's address in its network, asked from the system without sending anything.
fn network_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

fn announce(state: &ServeState, addr: SocketAddr, json_startup: bool) {
    let shown = if addr.ip().is_unspecified() {
        network_address().unwrap_or(addr.ip())
    } else {
        addr.ip()
    };
    let base = format!("http://{}", SocketAddr::new(shown, addr.port()));
    let token = &state.bridge.token;
    let link = format!("{base}/#key={token}");
    let ngspice = state.bridge.ngspice_version.as_deref();
    if json_startup {
        let info = json!({
            "url": base,
            "link": link,
            "token": token,
            "workspace": state.root.to_string_lossy(),
            "ngspice_version": ngspice.ok(),
        });
        println!("{info}");
    } else {
        println!("Serving {}", state.root.display());
        println!("  open:    {link}");
        println!("  ngspice: {}", ngspice.unwrap_or("not found"));
        println!("Whoever has this link can change the files in this folder and run its tools.");
        if !addr.ip().is_loopback() {
            println!(
                "\nwarning: this address is open to other devices, over plain HTTP. A VPN encrypts \
                 the connection by itself; on any other network, others can read what is sent, the \
                 key too. Without HTTPS the browser also cannot install the app, keep it for \
                 offline use, or save straight to files on the device you use."
            );
            if addr.ip().is_unspecified() {
                println!(
                    "It listens on every address of this computer; the link shows one of them."
                );
            }
        }
        println!("\nPress Ctrl+C to stop.");
    }
    let _ = io::stdout().flush();
}

/// Whether the request comes from the app's own page: a page of another site gets no answer.
fn own_page(req: &ParsedHttpRequest) -> bool {
    let Some(origin) = req.origin.as_deref() else {
        return true;
    };
    let authority = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"));
    authority.is_some() && authority == req.host.as_deref()
}

/// Refuse what is not from the app's own page or lacks the key, before its body is read.
fn admit(req: &ParsedHttpRequest, token: &str) -> Result<(), HttpRefusal> {
    if !own_page(req) {
        return Err((
            403,
            "Forbidden",
            "asked by a page of another site".to_owned(),
        ));
    }
    if Pages::is_page(req) || verify_bearer(req.authorization.as_deref(), token) {
        return Ok(());
    }
    Err((
        401,
        "Unauthorized",
        "the key is missing or not the one of this run".to_owned(),
    ))
}

fn answer(mut stream: TcpStream, state: &ServeState) -> io::Result<()> {
    let _ = stream.set_read_timeout(Some(HTTP_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HTTP_IO_TIMEOUT));
    let req = match read_http_request(&stream, |req| admit(req, &state.bridge.token)) {
        Ok(req) => req,
        Err((status, reason, message)) => {
            let body = json!({ "error": message });
            return write_json_response(&mut stream, status, reason, None, &body);
        }
    };
    if Pages::is_page(&req) {
        return state.pages.answer(&mut stream, &req);
    }
    if let Some(op) = req.path.strip_prefix("/v1/workspace/") {
        let answer = workspace_api::answer(state, op, &req.body);
        let (status, reason, body) = match answer {
            Ok(body) => (200, "OK", body),
            Err(error) => (422, "Unprocessable Entity", json!({ "error": error })),
        };
        let bytes = serde_json::to_vec(&body)?;
        let head = [
            ("Content-Type", "application/json"),
            ("Cache-Control", "no-store"),
        ];
        return pages::write_bytes(&mut stream, &req, (status, reason), &head, &bytes);
    }
    answer_bridge(stream, &req, None, &state.bridge)
}

#[cfg(test)]
mod tests;
