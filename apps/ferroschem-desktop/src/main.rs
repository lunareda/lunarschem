// SPDX-License-Identifier: GPL-3.0-or-later
//! Thin native desktop runner (`eframe`) hosting [`ferroschem_ui_egui::FerroSchemUi`].
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod assistant_host;
mod env_probe;
#[cfg(target_os = "macos")]
mod mac_menu;
mod platform_io;
mod prefs;
mod prefs_saver;
mod python_host;
mod recent_host;
mod sim_host;

use std::collections::BTreeSet;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use assistant_host::DesktopAssistantHost;
use eframe::egui;
use env_probe::{DesktopEnvProbeHost, DesktopProbeConfig};
use ferroschem_mcp::{ControlServer, default_session_file};
use ferroschem_sim::NativeNgspiceBackend;
use ferroschem_ui_egui::{AppView, FerroSchemUi, NativeLibraryProvider};
use platform_io::{
    NativeFileDialogs, autoload_referenced_symbols, load_file_into_ui,
    process_platform_requests_with_env,
};
use prefs::{DesktopPreferences, default_prefs_path};
use prefs_saver::PrefsSaver;
use python_host::DesktopPythonHost;
use recent_host::{RecentHost, unix_now};
use sim_host::DesktopSimHost;

#[derive(Debug, Clone, PartialEq, Eq)]
struct DesktopCliArgs {
    file: Option<PathBuf>,
    lib_dirs: Vec<PathBuf>,
    start_home: bool,
    enable_control: bool,
    control_session: Option<PathBuf>,
    show_help: bool,
}

fn parse_cli_args(args: &[String]) -> Result<DesktopCliArgs, String> {
    let mut parsed = DesktopCliArgs {
        file: None,
        lib_dirs: Vec::new(),
        start_home: false,
        enable_control: true,
        control_session: None,
        show_help: false,
    };

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "-h" | "--help" => {
                parsed.show_help = true;
            }
            "--home" => {
                parsed.start_home = true;
            }
            "--no-control" => {
                parsed.enable_control = false;
            }
            "--control-session" => {
                i += 1;
                let path = args
                    .get(i)
                    .ok_or_else(|| "missing path after `--control-session`".to_owned())?;
                parsed.control_session = Some(PathBuf::from(path));
            }
            "--lib" => {
                i += 1;
                let dir = args
                    .get(i)
                    .ok_or_else(|| "missing directory after `--lib`".to_owned())?;
                parsed.lib_dirs.push(PathBuf::from(dir));
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag `{flag}`"));
            }
            path if parsed.file.is_none() => {
                parsed.file = Some(PathBuf::from(path));
            }
            extra => {
                return Err(format!("unexpected extra positional argument `{extra}`"));
            }
        }
        i += 1;
    }

    Ok(parsed)
}

fn print_usage() {
    println!(
        "usage:\n  ferroschem-desktop [<file.sch|.sym|.fsch|.fsym>] [--lib <dir>]... [--home] [--no-control] [--control-session <path>]"
    );
}

struct DesktopApp {
    ui: FerroSchemUi,
    lib_dirs: Vec<PathBuf>,
    prefs_path: Option<PathBuf>,
    prefs_saver: PrefsSaver,
    control_server: Option<ControlServer>,
    assistant_host: DesktopAssistantHost,
    env_probe: DesktopEnvProbeHost,
    sim_host: DesktopSimHost,
    python_host: DesktopPythonHost,
    recent_host: RecentHost,
    /// The Mac system menu bar, once installed.
    #[cfg(target_os = "macos")]
    mac_menu: Option<mac_menu::MacMenuBar>,
}

impl DesktopApp {
    #[cfg(test)]
    fn from_cli(args: &DesktopCliArgs) -> Self {
        Self::from_cli_with_prefs(args, None)
    }

    fn from_cli_with_prefs(args: &DesktopCliArgs, prefs_path: Option<PathBuf>) -> Self {
        let mut ui = if args.start_home && args.file.is_none() {
            FerroSchemUi::new_on_home()
        } else {
            FerroSchemUi::new()
        };
        ui.clock = unix_now;
        if let Some(path) = prefs_path.as_deref()
            && let Some(loaded) = DesktopPreferences::load_from_path(path)
        {
            loaded.apply_to_ui(&mut ui);
        }
        ui.apply_startup_layout();
        let prefs_saver = PrefsSaver::new(DesktopPreferences::from_ui(&ui));
        let library_provider = Arc::new(NativeLibraryProvider::discover(&args.lib_dirs));
        ui.set_library_provider(Some(library_provider));
        ui.session
            .set_sim_backend(Some(Box::new(NativeNgspiceBackend::default())));
        if let Some(path) = args.file.as_deref()
            && let Err(err) = load_file_into_ui(&mut ui, path, &args.lib_dirs, false)
        {
            ui.report_error(err);
        }
        Self {
            ui,
            lib_dirs: args.lib_dirs.clone(),
            prefs_path,
            prefs_saver,
            control_server: None,
            assistant_host: DesktopAssistantHost::new_with_keychain(|| {}),
            env_probe: DesktopEnvProbeHost::new(|| {}),
            sim_host: DesktopSimHost::new(|| {}),
            python_host: DesktopPythonHost::new(|| {}),
            recent_host: RecentHost::new(),
            #[cfg(target_os = "macos")]
            mac_menu: None,
        }
    }

    /// Save changed preferences once they have settled.
    fn sync_persisted_prefs(&mut self, ctx: &egui::Context) {
        let Some(path) = self.prefs_path.as_deref() else {
            return;
        };
        let now = ctx.input(|i| i.time);
        let current = DesktopPreferences::from_ui(&self.ui);
        if let Some(wait) = self
            .prefs_saver
            .tick(path, current, now, self.ui.pointer_held())
        {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }
    }

    fn flush_persisted_prefs(&mut self) {
        if let Some(path) = self.prefs_path.as_deref() {
            self.prefs_saver
                .flush(path, DesktopPreferences::from_ui(&self.ui));
        }
    }

    fn set_assistant_wake(&mut self, ctx: egui::Context) {
        self.assistant_host.set_wake(move || ctx.request_repaint());
    }

    fn set_sim_wake(&self, ctx: egui::Context) {
        self.sim_host.set_wake(move || ctx.request_repaint());
    }

    fn set_python_wake(&self, ctx: egui::Context) {
        self.python_host.set_wake(move || ctx.request_repaint());
    }

    fn set_env_probe_wake(&self, ctx: egui::Context) {
        self.env_probe.set_wake(move || ctx.request_repaint());
    }

    fn trigger_env_probe(&mut self, reason: &str) {
        self.ui.env_status.probing = true;
        let control_discovery = self
            .control_server
            .as_ref()
            .and_then(ControlServer::discovery_path)
            .map(PathBuf::from);
        let cfg = DesktopProbeConfig::from_paths(
            control_discovery.as_deref(),
            self.prefs_path.as_deref(),
            reason,
        );
        self.env_probe.trigger_probe(cfg);
    }

    fn start_control_server(&mut self, ctx: egui::Context, discovery_path: Option<PathBuf>) {
        let wake_ctx = ctx;
        match ControlServer::start(discovery_path, move || wake_ctx.request_repaint()) {
            Ok(server) => self.control_server = Some(server),
            Err(err) => self
                .ui
                .report_error(format!("control channel failed: {err}")),
        }
    }

    fn pump_control_requests(&mut self, ctx: &egui::Context) {
        let mut handled = 0_usize;
        for _ in 0..16 {
            let Some(req) = self
                .control_server
                .as_ref()
                .and_then(ControlServer::try_recv)
            else {
                break;
            };
            handled += 1;
            let cmd_id = req.command_id.clone();
            let outcome = self
                .ui
                .session
                .execute(&req.command_id, &req.params)
                .map_err(|e| e.to_string());
            if outcome.is_ok() {
                if matches!(
                    cmd_id.as_str(),
                    "doc.load"
                        | "sch.instance.place"
                        | "edit.batch"
                        | "script.eval"
                        | "ai.proposal.approve"
                        | "hier.descend"
                ) {
                    let mut loaded = BTreeSet::new();
                    let search = ferroschem_files::AssetSearch::new(None, &self.lib_dirs);
                    let _ = autoload_referenced_symbols(&mut self.ui, &search, &mut loaded);
                }
                if cmd_id == "doc.load" {
                    self.ui.view = AppView::Workspace;
                    self.ui.fit_to_view();
                }
            }
            req.reply(outcome);
        }
        if handled > 0 {
            ctx.request_repaint();
        }
    }

    fn pump_assistant_responses(&mut self, ctx: &egui::Context) {
        if self.assistant_host.pump_responses(&mut self.ui) > 0 {
            ctx.request_repaint();
        }
    }

    fn pump_sim_results(&mut self, ctx: &egui::Context) {
        if self.sim_host.pump(&mut self.ui) > 0 {
            ctx.request_repaint();
        }
    }

    fn pump_python_results(&mut self, ctx: &egui::Context) {
        if self.python_host.pump(&mut self.ui) > 0 {
            ctx.request_repaint();
        }
    }

    fn pump_env_probes(&mut self, ctx: &egui::Context) {
        if self.env_probe.pump(&mut self.ui) > 0 {
            ctx.request_repaint();
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let Some(first) = dropped.into_iter().next() else {
            return;
        };

        if let Some(path) = first.path {
            if let Err(err) = load_file_into_ui(&mut self.ui, &path, &self.lib_dirs, true) {
                self.ui.report_error(err);
            }
            return;
        }
        if let Some(bytes) = first.bytes {
            match std::str::from_utf8(&bytes) {
                Ok(text) => {
                    let name = if first.name.is_empty() {
                        "dropped.sch".to_owned()
                    } else {
                        first.name
                    };
                    match self.ui.open_document(&name, text, None) {
                        Ok(_) => {
                            self.ui.view = AppView::Workspace;
                            self.ui.fit_to_view();
                        }
                        Err(err) => self.ui.report_error(err),
                    }
                }
                Err(err) => {
                    self.ui
                        .report_error(format!("dropped file is not UTF-8: {err}"));
                }
            }
        }
    }
}

impl eframe::App for DesktopApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump_control_requests(ctx);
        self.pump_assistant_responses(ctx);
        self.pump_sim_results(ctx);
        self.pump_python_results(ctx);
        self.pump_env_probes(ctx);
        self.handle_dropped_files(ctx);
        #[cfg(target_os = "macos")]
        if let Some(bar) = self.mac_menu.as_mut() {
            bar.sync(&mut self.ui);
        }
        self.ui.ui(ctx);
        let control_discovery = self
            .control_server
            .as_ref()
            .and_then(ControlServer::discovery_path)
            .map(PathBuf::from);
        self.recent_host.poll(&mut self.ui, ctx);
        if let Some(err) = process_platform_requests_with_env(
            &mut self.ui,
            &mut self.lib_dirs,
            &NativeFileDialogs,
            &mut self.assistant_host,
            &self.sim_host,
            &self.python_host,
            Some(&self.env_probe),
            self.prefs_path.as_deref(),
            control_discovery.as_deref(),
        ) {
            // Shown by the UI, in the panel window that asked if it has focus.
            self.ui.report_error(err);
            ctx.request_repaint();
        }
        self.sync_persisted_prefs(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_persisted_prefs();
        self.control_server = None;
    }
}

impl Drop for DesktopApp {
    fn drop(&mut self) {
        self.control_server = None;
    }
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let parsed = match parse_cli_args(&raw_args) {
        Ok(parsed) => parsed,
        Err(err) => {
            eprintln!("error: {err}");
            print_usage();
            return ExitCode::FAILURE;
        }
    };
    if parsed.show_help {
        print_usage();
        return ExitCode::SUCCESS;
    }

    let enable_control = parsed.enable_control;
    let control_session = parsed
        .control_session
        .clone()
        .or_else(|| Some(default_session_file()));
    let mut app = DesktopApp::from_cli_with_prefs(&parsed, default_prefs_path());
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 480.0]),
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        "FerroSchem",
        native_options,
        Box::new(move |cc| {
            app.ui.typography.apply(&cc.egui_ctx);
            app.set_assistant_wake(cc.egui_ctx.clone());
            app.set_sim_wake(cc.egui_ctx.clone());
            app.set_python_wake(cc.egui_ctx.clone());
            app.set_env_probe_wake(cc.egui_ctx.clone());
            if enable_control {
                app.start_control_server(cc.egui_ctx.clone(), control_session);
            }
            app.trigger_env_probe("At startup");
            #[cfg(target_os = "macos")]
            match mac_menu::MacMenuBar::install(&mut app.ui, &cc.egui_ctx) {
                Ok(bar) => app.mac_menu = Some(bar),
                // The in-window File menu stays, so nothing is lost.
                Err(err) => eprintln!("menu bar: {err}"),
            }
            Ok(Box::new(app))
        }),
    ) {
        eprintln!("failed to launch native window: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use serde_json::Value;

    #[test]
    fn parses_cli_args_for_file_libs_and_home() -> Result<(), String> {
        let args = vec![
            "rc.sch".to_owned(),
            "--lib".to_owned(),
            "libs/basic".to_owned(),
            "--home".to_owned(),
        ];
        let parsed = parse_cli_args(&args)?;
        assert_eq!(parsed.file, Some(PathBuf::from("rc.sch")));
        assert_eq!(parsed.lib_dirs, vec![PathBuf::from("libs/basic")]);
        assert!(parsed.start_home);
        assert!(!parsed.show_help);

        let err = parse_cli_args(&["--bogus".to_owned()]);
        assert!(err.is_err());
        Ok(())
    }

    #[test]
    fn loads_schematic_and_autoloads_sibling_symbol_from_disk() -> Result<(), String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = env::temp_dir().join(format!("ferroschem_desktop_test_{nanos}"));
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let sym_path = dir.join("res.sym");
        fs::write(
            &sym_path,
            "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=resistor}\nV {}\nS {}\nE {}\nL 4 0 -10 0 10 {}\n",
        )
        .map_err(|e| e.to_string())?;

        let sch_path = dir.join("top.sch");
        fs::write(
            &sch_path,
            "v {xschem version=3.4.8 file_version=1.2}\nG {}\nV {}\nS {}\nE {}\nC {res.sym} 0 0 0 0 {name=R1}\n",
        )
        .map_err(|e| e.to_string())?;

        let mut ui = FerroSchemUi::new();
        let res = load_file_into_ui(&mut ui, &sch_path, &[], false);
        let _ = fs::remove_dir_all(&dir);
        res?;

        assert_eq!(ui.session.document_name.as_deref(), Some("top.sch"));
        assert!(ui.source_path.is_some());
        assert_eq!(ui.view, AppView::Workspace);
        assert!(!ui.current_scene().items.is_empty());
        Ok(())
    }

    #[test]
    fn control_client_drives_live_desktop_app_session_via_pump()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::thread;
        use std::time::Instant;

        use ferroschem_mcp::ControlClient;
        use serde_json::json;

        let args = parse_cli_args(&["--no-control".to_owned()])?;
        assert!(!args.enable_control);

        let mut app = DesktopApp::from_cli(&args);
        app.ui.new_schematic();
        let ctx = egui::Context::default();
        app.start_control_server(ctx.clone(), None);
        let server = app
            .control_server
            .as_ref()
            .ok_or("missing control server")?;
        let client = ControlClient::new(server.addr().to_string(), server.token());

        let worker = thread::spawn(move || -> Result<(Value, Value), String> {
            let add = client.execute(
                "sch.wire.add",
                &json!({ "a": [0, 0], "b": [40, 0], "lab": "VIN" }),
            )?;
            let count = client.execute("sch.wire.count", &Value::Null)?;
            Ok((add, count))
        });

        let deadline = Instant::now() + Duration::from_secs(10);
        while !worker.is_finished() && Instant::now() < deadline {
            app.pump_control_requests(&ctx);
            thread::sleep(Duration::from_millis(1));
        }
        app.pump_control_requests(&ctx);
        if !worker.is_finished() {
            return Err("timed out waiting for desktop control client worker".into());
        }

        let (_add, count) = worker.join().map_err(|_| "client thread panicked")??;
        assert_eq!(count, json!(1));
        Ok(())
    }

    #[test]
    fn on_exit_cleans_up_control_session_discovery_file() -> Result<(), Box<dyn std::error::Error>>
    {
        let args = parse_cli_args(&[])?;
        let mut app = DesktopApp::from_cli(&args);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let disc_path = std::env::temp_dir().join(format!(
            "ferroschem_desktop_exit_{}_{nonce}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&disc_path);

        let ctx = egui::Context::default();
        app.start_control_server(ctx, Some(disc_path.clone()));
        assert!(disc_path.exists(), "discovery file should exist on start");

        eframe::App::on_exit(&mut app, None);
        assert!(
            !disc_path.exists(),
            "discovery file should be removed on clean exit"
        );
        Ok(())
    }
}
