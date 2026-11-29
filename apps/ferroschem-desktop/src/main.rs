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

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use eframe::egui::{self, Align2, Area, Id, Order, RichText, Vec2};
use ferroschem_mcp::{ControlServer, default_session_file};
use ferroschem_ui_egui::{AppView, FerroSchemUi, UiTheme};
use serde_json::Value;

const MAX_AUTOLOAD_FILES: usize = 256;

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

fn find_asset_file(search_dirs: &[PathBuf], reference: &str) -> Option<PathBuf> {
    let rel = Path::new(reference);
    let file_name = rel.file_name();
    let stem = rel.file_stem();

    for dir in search_dirs {
        let direct = dir.join(rel);
        if direct.is_file() {
            return Some(direct);
        }
        if let Some(name) = file_name {
            let flat = dir.join(name);
            if flat.is_file() {
                return Some(flat);
            }
        }
        if let Some(stem) = stem {
            for ext in ["sym", "fsym"] {
                let mut candidate = dir.join(stem);
                candidate.set_extension(ext);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn autoload_referenced_symbols(
    ui: &mut FerroSchemUi,
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let refs_val = ui
        .session
        .execute("doc.referenced_symbols", &Value::Null)
        .map_err(|e| e.to_string())?;
    let Some(refs) = refs_val.as_array() else {
        return Ok(());
    };

    for item in refs {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        let Some(sym_ref) = item.as_str() else {
            continue;
        };
        if !loaded_files.insert(format!("sym:{sym_ref}")) {
            continue;
        }
        let Some(path) = find_asset_file(search_dirs, sym_ref) else {
            continue;
        };
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        ui.register_symbol_text(sym_ref, &text)
            .map_err(|e| format!("failed to register symbol `{}`: {e}", path.display()))?;
    }
    Ok(())
}

fn load_file_into_ui(
    ui: &mut FerroSchemUi,
    path: &Path,
    lib_dirs: &[PathBuf],
) -> Result<(), String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let doc_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("design.sch");

    ui.load_document_text(doc_name, &text)?;

    let mut search_dirs = Vec::new();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        search_dirs.push(parent.to_path_buf());
    }
    search_dirs.extend(lib_dirs.iter().cloned());

    let mut loaded = BTreeSet::new();
    autoload_referenced_symbols(ui, &search_dirs, &mut loaded)?;
    ui.view = AppView::Workspace;
    ui.fit_to_view();
    Ok(())
}

struct DesktopApp {
    ui: FerroSchemUi,
    lib_dirs: Vec<PathBuf>,
    control_server: Option<ControlServer>,
    last_error: Option<String>,
}

impl DesktopApp {
    fn from_cli(args: &DesktopCliArgs) -> Self {
        let mut ui = if args.start_home && args.file.is_none() {
            FerroSchemUi::new_on_home()
        } else {
            FerroSchemUi::new()
        };
        let mut last_error = None;
        if let Some(path) = args.file.as_deref()
            && let Err(err) = load_file_into_ui(&mut ui, path, &args.lib_dirs)
        {
            last_error = Some(err);
        }
        Self {
            ui,
            lib_dirs: args.lib_dirs.clone(),
            control_server: None,
            last_error,
        }
    }

    fn start_control_server(&mut self, ctx: egui::Context, discovery_path: Option<PathBuf>) {
        let wake_ctx = ctx;
        match ControlServer::start(discovery_path, move || wake_ctx.request_repaint()) {
            Ok(server) => self.control_server = Some(server),
            Err(err) => self.last_error = Some(format!("control channel failed: {err}")),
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
                    "doc.load" | "sch.instance.place" | "edit.batch" | "hier.descend"
                ) {
                    let mut loaded = BTreeSet::new();
                    let _ = autoload_referenced_symbols(&mut self.ui, &self.lib_dirs, &mut loaded);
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

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let Some(first) = dropped.into_iter().next() else {
            return;
        };

        if let Some(path) = first.path {
            self.last_error = load_file_into_ui(&mut self.ui, &path, &self.lib_dirs).err();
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
                    self.last_error = self.ui.load_document_text(&name, text).err();
                    if self.last_error.is_none() {
                        self.ui.view = AppView::Workspace;
                        self.ui.fit_to_view();
                    }
                }
                Err(err) => {
                    self.last_error = Some(format!("dropped file is not UTF-8: {err}"));
                }
            }
        }
    }

    fn show_error_toast(&mut self, ctx: &egui::Context) {
        let Some(msg) = self.last_error.clone() else {
            return;
        };
        let theme = UiTheme::from_id(self.ui.theme_id);
        let mut dismiss = false;
        Area::new(Id::new("desktop_error_toast"))
            .order(Order::Tooltip)
            .anchor(Align2::RIGHT_TOP, Vec2::new(-16.0, 44.0))
            .show(ctx, |ui| {
                theme.card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(msg).color(theme.danger).small());
                        if ui.small_button("x").clicked() {
                            dismiss = true;
                        }
                    });
                });
            });
        if dismiss {
            self.last_error = None;
        }
    }
}

impl eframe::App for DesktopApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump_control_requests(ctx);
        self.handle_dropped_files(ctx);
        self.ui.ui(ctx);
        self.show_error_toast(ctx);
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
    let mut app = DesktopApp::from_cli(&parsed);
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
            if enable_control {
                app.start_control_server(cc.egui_ctx.clone(), control_session);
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
    use std::time::{SystemTime, UNIX_EPOCH};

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
        let res = load_file_into_ui(&mut ui, &sch_path, &[]);
        let _ = fs::remove_dir_all(&dir);
        res?;

        assert_eq!(ui.session.document_name.as_deref(), Some("top.sch"));
        assert_eq!(ui.view, AppView::Workspace);
        assert!(!ui.current_scene().items.is_empty());
        Ok(())
    }

    #[test]
    fn control_client_drives_live_desktop_app_session_via_pump()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::thread;
        use std::time::{Duration, Instant};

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
}
