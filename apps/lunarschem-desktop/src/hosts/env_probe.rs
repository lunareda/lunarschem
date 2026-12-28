// SPDX-License-Identifier: GPL-3.0-or-later
//! Non-blocking native host toolchain & runtime probe for `apps/lunarschem-desktop`.
//!
//! Queries `ngspice`, `OpenVAF`, the configured XSPICE C compiler, `python3`,
//! and `tclsh` on a background worker thread (startup + user-triggered Refresh),
//! waking `egui::Context` when complete so frames never block on subprocess I/O.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, Once, mpsc};
use std::thread;

use lunarschem_sim::{NativeNgspiceBackend, OpenVafCompiler, XspiceCmConfig};
use lunarschem_toolpaths::Tool;
use lunarschem_ui_egui::{
    HostEnvironmentStatus, HostRuntimeKind, LunarSchemUi, ToolPathRow, ToolProbeStatus,
};

#[derive(Debug, Clone)]
pub(crate) struct DesktopProbeConfig {
    pub(crate) control_active: bool,
    pub(crate) control_detail: String,
    pub(crate) storage_detail: String,
    pub(crate) reason_label: String,
}

impl DesktopProbeConfig {
    pub(crate) fn from_paths(
        control_discovery: Option<&Path>,
        prefs_path: Option<&Path>,
        reason_label: impl Into<String>,
    ) -> Self {
        let (control_active, control_detail) = match control_discovery {
            Some(path) => (true, format!("Loopback socket ({})", path.display())),
            None => (false, "Control channel disabled (--no-control)".to_owned()),
        };
        let storage_detail = match prefs_path {
            Some(path) => format!("Local filesystem · prefs at {}", path.display()),
            None => "Local filesystem".to_owned(),
        };
        Self {
            control_active,
            control_detail,
            storage_detail,
            reason_label: reason_label.into(),
        }
    }
}

/// The probe to run next. One asked for while another runs waits here: the running one may have
/// looked for a tool before its path was changed.
#[derive(Default)]
struct Asked {
    running: bool,
    next: Option<DesktopProbeConfig>,
}

/// Asynchronous desktop environment & toolchain probe host.
pub(crate) struct DesktopEnvProbeHost {
    tx: mpsc::Sender<HostEnvironmentStatus>,
    rx: mpsc::Receiver<HostEnvironmentStatus>,
    asked: Arc<Mutex<Asked>>,
    wake: Arc<Mutex<Box<dyn Fn() + Send + Sync>>>,
}

impl DesktopEnvProbeHost {
    #[must_use]
    pub(crate) fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            asked: Arc::default(),
            wake: Arc::new(Mutex::new(Box::new(wake))),
        }
    }

    pub(crate) fn set_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut guard) = self.wake.lock() {
            *guard = Box::new(wake);
        }
    }

    /// Probe in the background, or once more after the probe that is running.
    pub(crate) fn trigger_probe(&self, cfg: DesktopProbeConfig) {
        {
            let Ok(mut asked) = self.asked.lock() else {
                return;
            };
            asked.next = Some(cfg);
            if std::mem::replace(&mut asked.running, true) {
                return;
            }
        }
        let tx = self.tx.clone();
        let asked = Arc::clone(&self.asked);
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            let next = || {
                let mut asked = asked.lock().ok()?;
                let next = asked.next.take();
                asked.running = next.is_some();
                next
            };
            while let Some(cfg) = next() {
                let status = collect_desktop_environment(&cfg);
                if asked.lock().is_ok_and(|asked| asked.next.is_some()) {
                    continue;
                }
                let _ = tx.send(status);
                if let Ok(cb) = wake.lock() {
                    cb();
                }
            }
        });
    }

    /// Drain completed probe snapshots into `ui`, returning how many arrived.
    pub(crate) fn pump(&self, ui: &mut LunarSchemUi) -> usize {
        let mut count = 0usize;
        while let Ok(status) = self.rx.try_recv() {
            ui.set_environment_status(status);
            count = count.saturating_add(1);
        }
        count
    }
}

pub(crate) fn collect_desktop_environment(cfg: &DesktopProbeConfig) -> HostEnvironmentStatus {
    // The login shell's PATH, once, here off the interface thread: an app started from the
    // Dock or a desktop menu does not get the PATH a terminal has.
    static SEARCH_DIRS: Once = Once::new();
    SEARCH_DIRS.call_once(lunarschem_toolpaths::init_search_dirs);
    let ngspice = match NativeNgspiceBackend::default().probe_version() {
        Ok(ver) => ToolProbeStatus::Ready { detail: ver },
        Err(_) => ToolProbeStatus::Unavailable {
            detail: "ngspice not found on PATH".to_owned(),
        },
    };

    let openvaf = match OpenVafCompiler::default().probe_version() {
        Ok(ver) => ToolProbeStatus::Available { detail: ver },
        Err(_) => ToolProbeStatus::Unavailable {
            detail: "openvaf not found on PATH (optional Verilog-A)".to_owned(),
        },
    };

    let cc_bin = XspiceCmConfig::default().compiler;
    let xspice_cc = probe_first_line(&cc_bin, &["--version"]).map_or_else(
        || ToolProbeStatus::Unavailable {
            detail: format!("C compiler `{}` not found (XSPICE .cm)", cc_bin.display()),
        },
        |line| ToolProbeStatus::Available {
            detail: format!("{}: {line}", cc_bin.display()),
        },
    );

    let digital_sims = digital_simulators();

    let tcl_runtime = match lunarschem_toolpaths::resolve(Tool::Tclsh).filter(|r| r.path.is_file())
    {
        Some(found) => ToolProbeStatus::Ready {
            detail: format!("Built-in sandbox + native {}", found.path.display()),
        },
        None => ToolProbeStatus::Ready {
            detail: "Built-in Tcl sandbox (xschemrc / tcleval)".to_owned(),
        },
    };

    let python_bin = lunarschem_toolpaths::program(Tool::Python);
    let python_runtime = probe_first_line(&python_bin, &["--version"]).map_or_else(
        || ToolProbeStatus::Unavailable {
            detail: format!("`{}` not found on PATH", python_bin.display()),
        },
        |ver| ToolProbeStatus::Available {
            detail: format!("{ver} (opt-in .py runner & SDK)"),
        },
    );

    let control_channel = if cfg.control_active {
        ToolProbeStatus::Ready {
            detail: cfg.control_detail.clone(),
        }
    } else {
        ToolProbeStatus::Disabled {
            detail: cfg.control_detail.clone(),
        }
    };

    HostEnvironmentStatus {
        runtime: HostRuntimeKind::Desktop,
        ngspice,
        openvaf,
        xspice_cc,
        digital_sims,
        lua_sandbox: ToolProbeStatus::Ready {
            detail: "Built-in piccolo Lua 5.4 sandbox".to_owned(),
        },
        tcl_runtime,
        python_runtime,
        control_channel,
        storage_sync: ToolProbeStatus::Ready {
            detail: cfg.storage_detail.clone(),
        },
        tools: tool_rows(),
        probing: false,
        last_checked_label: Some(cfg.reason_label.clone()),
    }
}

/// Whether the simulator cannot use the Verilator that is there: one build for Windows prints only
/// "rev v5.054" as its version.
fn verilator_refused() -> bool {
    lunarschem_hdl::HdlBackend::version(&lunarschem_hdl::native::VerilatorBackend::default())
        .is_err()
}

/// Every tool in the lookup, for Preferences > Tools.
fn tool_rows() -> Vec<ToolPathRow> {
    Tool::ALL
        .iter()
        .map(|&tool| {
            let mut status = lunarschem_toolpaths::status(tool, true);
            if tool == Tool::Verilator && status.found && verilator_refused() {
                // The page then says that the program may not start.
                status.version = None;
            }
            ToolPathRow {
                key: tool.key().to_owned(),
                label: tool.label().to_owned(),
                found: status.found,
                path: status.path().to_string_lossy().into_owned(),
                source: status.source().map(|s| s.label().to_owned()),
                version: status.version.map(|v| truncate_detail(&v)),
            }
        })
        .collect()
}

/// The digital simulators found, with their versions; ready when one is.
fn digital_simulators() -> ToolProbeStatus {
    let mut found = Vec::new();
    let mut missing = Vec::new();
    let mut broken = Vec::new();
    let mut blocks = Vec::new();
    for backend in lunarschem_hdl::native::native_backends() {
        let name = match backend.simulator() {
            lunarschem_hdl::Simulator::Icarus => "Icarus Verilog",
            lunarschem_hdl::Simulator::Verilator => "Verilator",
            lunarschem_hdl::Simulator::Ghdl => "GHDL",
        };
        match backend.version() {
            Ok(version) => found.push(truncate_detail(&format!("{name} {version}"))),
            Err(e) if lunarschem_hdl::missing_tool(&e.to_string()).is_some() => missing.push(name),
            Err(_) => broken.push(name),
        }
        if backend.cosim_support().is_ok() {
            blocks.push(name);
        }
    }
    if found.is_empty() {
        let mut detail = Vec::new();
        if !missing.is_empty() {
            detail.push(format!("not found: {}", missing.join(", ")));
        }
        if !broken.is_empty() {
            detail.push(format!("does not start: {}", broken.join(", ")));
        }
        return ToolProbeStatus::Unavailable {
            detail: format!(
                "{}. Set the path in Preferences > Tools",
                detail.join(" · ")
            ),
        };
    }
    let mut detail = found.join(" · ");
    if !missing.is_empty() {
        detail.push_str(&format!(" · not found: {}", missing.join(", ")));
    }
    if !broken.is_empty() {
        detail.push_str(&format!(" · does not start: {}", broken.join(", ")));
    }
    if blocks.is_empty() {
        detail.push_str(" · blocks in analog runs: not set up");
    } else {
        detail.push_str(&format!(" · blocks in analog runs: {}", blocks.join(", ")));
    }
    ToolProbeStatus::Available { detail }
}

fn probe_first_line(bin: &Path, args: &[&str]) -> Option<String> {
    let out = lunarschem_toolpaths::launch::without_window(&mut Command::new(bin))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let first_stdout = stdout.lines().find(|l| !l.trim().is_empty()).map(str::trim);
    if let Some(line) = first_stdout {
        return Some(truncate_detail(line));
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    stderr
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(|s| truncate_detail(s.trim()))
}

fn truncate_detail(s: &str) -> String {
    const MAX_CHARS: usize = 72;
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if idx >= MAX_CHARS {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

/// `name` on `PATH`, then in the login shell's PATH and the usual install folders.
pub(crate) fn find_executable(name: &str) -> Option<PathBuf> {
    lunarschem_toolpaths::find_program(name, &lunarschem_toolpaths::extra_dirs())
}

#[cfg(test)]
mod tests;
