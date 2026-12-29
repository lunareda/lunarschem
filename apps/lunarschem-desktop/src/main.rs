// SPDX-License-Identifier: GPL-3.0-or-later
//! Thin native desktop runner (`eframe`) hosting [`lunarschem_ui_egui::LunarSchemUi`].
// A released app on Windows has no console window beside its own; a debug build keeps one.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

// Every module keeps its short `crate::` path through the `use` lines below.
mod hosts;
#[cfg(target_os = "macos")]
mod mac_menu;
mod platform_io;
mod quitting;
mod settings;

use hosts::{assistant_host, env_probe, python_host, recent_host, sim_host, update_host};
use settings::{prefs, prefs_saver};

use std::collections::BTreeSet;
use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use assistant_host::DesktopAssistantHost;
use eframe::egui;
use env_probe::{DesktopEnvProbeHost, DesktopProbeConfig};
use lunarschem_mcp::{ControlServer, default_session_file};
use lunarschem_sim::NativeNgspiceBackend;
use lunarschem_ui_egui::app::quitting::{QuitAnswer, QuitReason};
use lunarschem_ui_egui::workspace::WorkspaceFileKind;
use lunarschem_ui_egui::{AppView, LunarSchemUi, NativeLibraryProvider, RecoveryAnswer};
use platform_io::deferred_dialogs::DeferredDialogs;
use platform_io::recovery::RecoveryJournal;
use platform_io::{
    FolderSymbols, NativeFileDialogs, PartsLoaded, autoload_referenced_symbols, load_file_into_ui,
    open_any_file, open_files, process_platform_requests_with_env,
};
use prefs::{DesktopPreferences, default_prefs_path};
use prefs_saver::PrefsSaver;
use python_host::DesktopPythonHost;
use recent_host::{RecentHost, unix_now};
use sim_host::DesktopSimHost;
use update_host::DesktopUpdateHost;

#[derive(Debug, Clone, PartialEq, Eq)]
struct DesktopCliArgs {
    file: Option<PathBuf>,
    lib_dirs: Vec<PathBuf>,
    start_home: bool,
    enable_control: bool,
    control_session: Option<PathBuf>,
    /// A folder to open as the workspace (`--workspace <dir>`, or a folder given as the file).
    workspace: Option<PathBuf>,
    show_help: bool,
}

fn parse_cli_args(args: &[String]) -> Result<DesktopCliArgs, String> {
    let mut parsed = DesktopCliArgs {
        file: None,
        lib_dirs: Vec::new(),
        start_home: false,
        enable_control: true,
        control_session: None,
        workspace: None,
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
            "--workspace" => {
                i += 1;
                let dir = args
                    .get(i)
                    .ok_or_else(|| "missing folder after `--workspace`".to_owned())?;
                parsed.workspace = Some(PathBuf::from(dir));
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
    // A folder given in place of a file is opened as a workspace.
    if parsed.workspace.is_none() && parsed.file.as_deref().is_some_and(Path::is_dir) {
        parsed.workspace = parsed.file.take();
    }

    Ok(parsed)
}

fn print_usage() {
    println!(
        "usage:\n  lunarschem-desktop [<file.sch|.sym|.lsch|.lsym|.gds|.mag|.def|.lef|.raw|.vcd|.fst> | <folder>] [--workspace <dir>] [--lib <dir>]... [--home] [--no-control] [--control-session <path>]"
    );
}

struct DesktopApp {
    ui: LunarSchemUi,
    /// This app's recovery file for unsaved work (ADR 0035); `None` without a
    /// preferences folder.
    recovery: Option<RecoveryJournal>,
    /// The user agreed to quit; the window closes next.
    quit: Option<QuitAnswer>,
    lib_dirs: Vec<PathBuf>,
    parts_loaded: PartsLoaded,
    folder_symbols: FolderSymbols,
    prefs_path: Option<PathBuf>,
    prefs_saver: PrefsSaver,
    control_server: Option<ControlServer>,
    assistant_host: DesktopAssistantHost,
    env_probe: DesktopEnvProbeHost,
    sim_host: DesktopSimHost,
    python_host: DesktopPythonHost,
    recent_host: RecentHost,
    /// Update checks and installs (ADR 0036).
    update_host: DesktopUpdateHost,
    /// The window title last sent, so it is only sent when it changes.
    title: String,
    /// Reads the workspace's settings again when they change on disk.
    workspace_watch: platform_io::workspace_watch::WorkspaceWatch,
    /// Native file dialogs, answered on a later frame (issue #22).
    dialogs: DeferredDialogs<NativeFileDialogs>,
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
        lunarschem_toolpaths::register_bundled_tools();
        let mut ui = LunarSchemUi::new_on_home();
        ui.clock = unix_now;
        if let Some(path) = prefs_path.as_deref()
            && let Some(loaded) = DesktopPreferences::load_from_path(path)
        {
            loaded.apply_to_ui(&mut ui);
        }
        ui.apply_startup_layout();
        if !args.start_home {
            ui.apply_startup_view();
        }
        platform_io::workspace_files::apply_tool_overrides(&ui);
        let prefs_saver = PrefsSaver::new(DesktopPreferences::from_ui(&ui));
        let update_host = DesktopUpdateHost::new(&ui, prefs_path.as_deref());
        let mut combined_lib_dirs = args.lib_dirs.clone();
        combined_lib_dirs.extend(hosts::pdk_pack_host::detect_installed_packs(
            &mut ui,
            prefs_path.as_deref(),
        ));
        let library_provider = Arc::new(NativeLibraryProvider::discover(&combined_lib_dirs));
        ui.set_library_provider(Some(library_provider));
        ui.set_sim_backend(|| Box::new(NativeNgspiceBackend::default()));
        ui.set_parallel_runs(lunarschem_sim::runs_at_once());
        ui.set_hdl_backends(lunarschem_hdl::native::native_backends());
        // Model files imported earlier, before any document is opened.
        if let Some(dir) = prefs_path
            .as_deref()
            .and_then(platform_io::model_files::store_dir)
        {
            ui.restore_downloaded_models(platform_io::model_files::load(&dir));
        }
        // The Digital panel's checks and runs go to the simulators on this computer.
        ui.set_digital_runs_available(true);
        // Undo histories are kept per file beside the preferences (ADR 0035).
        ui.set_history_store_available(prefs_path.is_some());
        ui.command_line = hosts::command_line::state();
        // So do layout checks, to Magic, KLayout and Netgen. Their paths arrive with the
        // background environment probe once `init_search_dirs()` has run.
        ui.set_layout_tool_host(Some(Arc::new(lunarschem_engine::native_tool_host())));
        if let Some(dir) = args.workspace.as_deref() {
            if let Err(err) =
                platform_io::workspace_files::open_workspace(&mut ui, dir, &args.lib_dirs)
            {
                ui.report_error(err);
            }
        } else if args.file.is_none()
            && ui.workspace_ui.prefs.reopen_last
            && let Some(last) = ui.workspace_ui.prefs.recent.first().cloned()
            && let Err(err) =
                platform_io::workspace_files::open_recent_workspace(&mut ui, &last, &args.lib_dirs)
        {
            ui.report_error(err);
        }
        // After the workspace and the files it reopens, so that the file asked for is in front.
        if let Some(path) = args.file.as_deref() {
            let opened = if WorkspaceFileKind::classify(&path.to_string_lossy()).is_design() {
                load_file_into_ui(&mut ui, path, &args.lib_dirs, args.workspace.is_some())
            } else {
                open_any_file(&mut ui, path, &args.lib_dirs)
            };
            match opened {
                Ok(()) => ui.view = AppView::Workspace,
                Err(err) => ui.report_error(err),
            }
        }
        // Unsaved work left by an app that stopped is offered back once the
        // files of the last session are open.
        let recovery = prefs_path
            .as_deref()
            .and_then(platform_io::recovery::recovery_dir)
            .and_then(|dir| RecoveryJournal::start(&dir));
        if let Some(journal) = &recovery {
            let names = journal.orphan_names();
            if !names.is_empty() {
                ui.offer_recovery(names);
            }
        }
        Self {
            ui,
            recovery,
            quit: None,
            lib_dirs: args.lib_dirs.clone(),
            parts_loaded: PartsLoaded::default(),
            folder_symbols: FolderSymbols::default(),
            prefs_path,
            prefs_saver,
            control_server: None,
            assistant_host: DesktopAssistantHost::new_with_keychain(|| {}),
            env_probe: DesktopEnvProbeHost::new(|| {}),
            sim_host: DesktopSimHost::new(|| {}),
            python_host: DesktopPythonHost::new(|| {}),
            recent_host: RecentHost::new(),
            update_host,
            title: "LunarSchem".to_owned(),
            workspace_watch: platform_io::workspace_watch::WorkspaceWatch::default(),
            dialogs: DeferredDialogs::new(NativeFileDialogs::default(), None),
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

    /// Keep the recovery file up to date, and act on the answer about unsaved
    /// work found at start-up.
    fn sync_recovery(&mut self, ctx: &egui::Context) {
        let Some(journal) = self.recovery.as_mut() else {
            return;
        };
        if let Some(answer) = self.ui.take_recovery_answer() {
            for err in journal.settle_orphans(answer, &mut self.ui, &self.lib_dirs) {
                self.ui.report_error(err);
            }
            ctx.request_repaint();
        } else if self.ui.recovery_offer().is_none() {
            // Files whose tabs were all empty: nothing to ask about.
            let _ = journal.settle_orphans(RecoveryAnswer::Discard, &mut self.ui, &self.lib_dirs);
        }
        let now = ctx.input(|i| i.time);
        if let Some(wait) = journal.tick(&mut self.ui, now) {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }
        if let Some(why) = journal.take_failure() {
            self.ui.report_error(format!(
                "Save your work: no copy of it can be kept for after a crash. {why}"
            ));
        }
    }

    /// Keep the history of every open file with no unsaved edits.
    fn keep_histories_on_exit(&mut self) {
        let Some(dir) = self
            .prefs_path
            .as_deref()
            .and_then(platform_io::history_store::store_dir)
        else {
            return;
        };
        for (path, history) in self.ui.kept_histories() {
            let _ = platform_io::history_store::keep(&dir, &path, history.as_ref());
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

    fn set_update_wake(&self, ctx: egui::Context) {
        self.update_host.set_wake(move || ctx.request_repaint());
    }

    /// Answer update requests; ask to quit when an update needs that to finish.
    fn pump_updates(&mut self, ctx: &egui::Context) {
        if self.update_host.poll(&self.ui, unix_now()) {
            self.ask_to_quit(ctx, QuitReason::Update);
        }
        if let Some(wait) = self.update_host.next_wake(&self.ui) {
            ctx.request_repaint_after(wait);
        }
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
        while let Some((run_id, (tab, request), done)) = self.sim_host.outside.finished() {
            request.reply(self.ui.finish_outside_run(tab, run_id, done));
            handled += 1;
        }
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
            // A simulation can take minutes, in which the window must not stand still.
            match self.ui.session.prepare_long(&cmd_id, &req.params) {
                Some(Ok(run)) => {
                    let tab = self.ui.active_tab_id();
                    let run_id = self.ui.begin_outside_run(&cmd_id);
                    let ctx = ctx.clone();
                    let wake = move || ctx.request_repaint();
                    self.sim_host.outside.start(run_id, (tab, req), run, wake);
                    continue;
                }
                Some(Err(e)) => {
                    req.reply(Err(e.to_string()));
                    continue;
                }
                None => {}
            }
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
                    let search = lunarschem_files::AssetSearch::new(None, &self.lib_dirs);
                    let _ = autoload_referenced_symbols(&mut self.ui, &search, &mut loaded);
                    self.parts_loaded.load_new(&mut self.ui, &self.lib_dirs);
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
        let count = self.sim_host.pump(&mut self.ui)
            + self.sim_host.pdk_packs.pump(&mut self.ui, &self.lib_dirs)
            + self.sim_host.command_line.pump(&mut self.ui);
        if count > 0 {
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
        if dropped.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = dropped.into_iter().filter_map(|file| file.path).collect();
        open_files(&mut self.ui, &paths, &self.lib_dirs);
    }
}

impl eframe::App for DesktopApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.hold_close(ctx);
        self.pump_control_requests(ctx);
        self.pump_assistant_responses(ctx);
        self.pump_sim_results(ctx);
        self.pump_python_results(ctx);
        self.pump_env_probes(ctx);
        self.handle_dropped_files(ctx);
        #[cfg(target_os = "macos")]
        if self
            .mac_menu
            .as_mut()
            .is_some_and(|bar| bar.sync(&mut self.ui))
        {
            self.ask_to_quit(ctx, QuitReason::User);
        }
        self.ui.assistant.agent.supported = self
            .control_server
            .as_ref()
            .and_then(ControlServer::discovery_path)
            .is_some();
        self.dialogs.inner().asker().pump(&mut self.ui);
        self.ui.ui(ctx);
        self.parts_loaded.load_new(&mut self.ui, &self.lib_dirs);
        let wake = {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        if self
            .folder_symbols
            .update(&mut self.ui, &self.lib_dirs, wake)
        {
            ctx.request_repaint();
        }
        let control_discovery = self
            .control_server
            .as_ref()
            .and_then(ControlServer::discovery_path)
            .map(PathBuf::from);
        let title = self.ui.window_title();
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        self.recent_host.poll(&mut self.ui, ctx);
        if self
            .workspace_watch
            .poll(&mut self.ui, std::time::Instant::now())
        {
            ctx.request_repaint();
        }
        if self.ui.workspace_ui.root.is_some() {
            // Wake up now and then so a change on disk is seen while the window is idle.
            ctx.request_repaint_after(std::time::Duration::from_secs(2));
        }
        if let Some(err) = process_platform_requests_with_env(
            &mut self.ui,
            &mut self.lib_dirs,
            &self.dialogs,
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
        self.pump_updates(ctx);
        self.pump_quit(ctx);
        if !self.ui.pending_platform_requests().is_empty() {
            // An answer asked for something more, such as the prompt that waited for its key.
            ctx.request_repaint();
        }
        self.sync_persisted_prefs(ctx);
        self.sync_recovery(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Closing anyway: a session that cannot be kept is not worth stopping for.
        let _ = platform_io::workspace_files::save_session_on_exit(&self.ui);
        self.keep_histories_on_exit();
        self.finish_recovery();
        self.flush_persisted_prefs();
        self.assistant_host.stop_agent();
        self.control_server = None;
    }
}

impl Drop for DesktopApp {
    fn drop(&mut self) {
        self.control_server = None;
    }
}

/// True on macOS when launched from an installed `.app` bundle (`*.app/Contents/MacOS/...`).
/// In that case macOS already shows the bundle's `icon.icns`, which has every size, and calling
/// `with_icon` would replace it with the one size built into the program (issue #37).
#[cfg(target_os = "macos")]
fn running_in_app_bundle() -> bool {
    env::current_exe().ok().is_some_and(|p| {
        p.parent()
            .and_then(|d| d.file_name())
            .is_some_and(|n| n == "MacOS")
            && p.parent()
                .and_then(|d| d.parent())
                .and_then(|d| d.file_name())
                .is_some_and(|n| n == "Contents")
    })
}

#[cfg(not(target_os = "macos"))]
fn running_in_app_bundle() -> bool {
    false
}

/// The LunarSchem mark for the window and the task bar, drawn from the brand SVG by
/// `cargo xtask icons`; on macOS the Dock's version, with the room around the tile that
/// macOS icons have. Inside a macOS `.app` bundle, returning an empty `IconData::default()`
/// tells `eframe` neither to install its built-in `"e"` fallback icon nor to call
/// `NSApp.setApplicationIconImage:`, so the Dock keeps the bundle's icon (issue #37).
fn window_icon() -> Option<egui::IconData> {
    if running_in_app_bundle() {
        return Some(egui::IconData::default());
    }
    #[cfg(target_os = "macos")]
    const PNG: &[u8] = include_bytes!("../assets/icon-macos-256.png");
    #[cfg(not(target_os = "macos"))]
    const PNG: &[u8] = include_bytes!("../assets/icon-256.png");
    eframe::icon_data::from_png_bytes(PNG).ok()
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
    let mut viewport = egui::ViewportBuilder::default()
        // The name of the installed menu entry: Wayland desktops find the window's icon by it.
        .with_app_id("lunarschem-desktop")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([640.0, 480.0]);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        "LunarSchem",
        native_options,
        Box::new(move |cc| {
            app.ui.typography.apply(&cc.egui_ctx);
            app.set_assistant_wake(cc.egui_ctx.clone());
            app.set_sim_wake(cc.egui_ctx.clone());
            app.set_python_wake(cc.egui_ctx.clone());
            app.set_env_probe_wake(cc.egui_ctx.clone());
            app.set_update_wake(cc.egui_ctx.clone());
            let dialog_ctx = cc.egui_ctx.clone();
            let wake = std::sync::Arc::new(move || dialog_ctx.request_repaint());
            app.dialogs.inner().asker().set_wake(wake.clone());
            app.dialogs.set_wake(wake);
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
mod tests;
