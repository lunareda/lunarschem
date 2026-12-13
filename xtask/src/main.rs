// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace maintenance tasks (`cargo xtask layers`, `cargo xtask brand-check`,
//! `cargo xtask ui-components`,
//! `cargo xtask web`, `cargo xtask ngspice-wasm`).
use std::{fs, process::ExitCode};

mod brand;
mod brand_git;
mod icons;
mod ngspice_wasm;
mod ui_guard;
mod web;

/// (crate dir, layer). A crate may only depend on ferroschem crates of a lower layer.
const LAYERS: &[(&str, u8)] = &[
    ("core", 0),
    ("waveform", 0),
    ("waveform-raw", 0),
    ("files", 0),
    ("layout-view", 0),
    ("format", 1),
    ("netlist", 1),
    ("render", 1),
    ("sim", 1),
    ("script", 1),
    ("verify", 1),
    ("engine", 2),
    ("mcp", 3),
    ("assistant", 3),
    // The waveform widget draws with egui, so only the app layer may use it.
    ("waveform-egui", 3),
    ("ui-egui", 4),
];
const UI_DEPS: &[&str] = &["egui", "eframe", "winit", "wgpu", "rfd"];
/// The FerroWave crates, which move to their own repository: they may depend only on
/// each other, never on the rest of FerroSchem, and only on one listed before them.
const FERROWAVE: &[&str] = &["waveform", "waveform-raw", "waveform-egui"];
/// Library crates allowed to use egui (and only egui) below the app layer.
const EGUI_WIDGETS: &[&str] = &["waveform-egui"];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("layers") => layers(),
        Some("brand-check") => brand::run_brand_check(args.get(2..).unwrap_or(&[])),
        Some("ui-components") => ui_guard::run_ui_guard(),
        Some("web") => web::run_web(args.get(2..).unwrap_or(&[])),
        Some("ngspice-wasm") => ngspice_wasm::run_ngspice_wasm(args.get(2..).unwrap_or(&[])),
        _ => {
            eprintln!(
                "usage: cargo xtask <layers|brand-check|ui-components|web|ngspice-wasm> [options]"
            );
            ExitCode::FAILURE
        }
    }
}

fn layers() -> ExitCode {
    let mut bad = false;
    for (dir, layer) in LAYERS {
        let Ok(text) = fs::read_to_string(format!("crates/{dir}/Cargo.toml")) else {
            eprintln!("cannot read crates/{dir}/Cargo.toml");
            bad = true;
            continue;
        };
        for line in text.lines() {
            let name = line.split(['=', '.']).next().unwrap_or("").trim();
            if let Some(dep) = name.strip_prefix("ferroschem-") {
                let dep_layer = LAYERS.iter().find(|(d, _)| *d == dep).map(|(_, l)| *l);
                let wave_pos = |c: &str| FERROWAVE.iter().position(|w| *w == c);
                match (wave_pos(dir), wave_pos(dep)) {
                    (Some(own), Some(other)) => {
                        if other >= own {
                            eprintln!("layer violation: FerroWave crate {dir} depends on {dep}");
                            bad = true;
                        }
                    }
                    (Some(_), None) => {
                        eprintln!("layer violation: FerroWave crate {dir} depends on {dep}");
                        bad = true;
                    }
                    _ => {
                        if dep_layer.is_some_and(|l| l >= *layer) {
                            eprintln!("layer violation: {dir} (L{layer}) depends on {dep}");
                            bad = true;
                        }
                    }
                }
            }
            let egui_widget = EGUI_WIDGETS.contains(dir) && name == "egui";
            if *layer < 4 && UI_DEPS.contains(&name) && !egui_widget {
                eprintln!("layer violation: {dir} depends on UI crate {name}");
                bad = true;
            }
        }
    }
    if bad {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
