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
/// The FerroWave crates come from their own repository and keep their own rules there.
const LAYERS: &[(&str, u8)] = &[
    ("core", 0),
    ("files", 0),
    ("layout-view", 0),
    ("toolpaths", 0),
    ("format", 1),
    ("netlist", 1),
    ("render", 1),
    ("sim", 1),
    ("hdl", 1),
    ("script", 1),
    ("verify", 1),
    ("engine", 2),
    ("mcp", 3),
    ("assistant", 3),
    ("ui-egui", 4),
];
/// UI crates only the app layer may use. The FerroWave and layout viewer widgets draw with
/// egui, so they count as ones; the FerroWave dataset and reader crates may be used anywhere.
const UI_DEPS: &[&str] = &[
    "egui",
    "eframe",
    "winit",
    "wgpu",
    "rfd",
    "ferrowave-egui",
    "ferroschem-layout-view-egui",
];
/// Widget crates meant to move to a repository of their own, with the only `ferroschem-*`
/// crates each may use.
const STANDALONE: &[(&str, &[&str])] = &[("layout-view-egui", &["layout-view"])];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("layers") => layers(),
        Some("brand-check") => brand::run_brand_check(args.get(2..).unwrap_or(&[])),
        Some("ui-components") => ui_guard::run_ui_guard(),
        Some("web") => web::run_web(args.get(2..).unwrap_or(&[])),
        Some("ngspice-wasm") => ngspice_wasm::run_ngspice_wasm(args.get(2..).unwrap_or(&[])),
        Some("icons") => icons::run_icons(args.get(2..).unwrap_or(&[])),
        _ => {
            eprintln!(
                "usage: cargo xtask <layers|brand-check|ui-components|web|ngspice-wasm|icons> [options]"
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
                if dep_layer.is_some_and(|l| l >= *layer) {
                    eprintln!("layer violation: {dir} (L{layer}) depends on {dep}");
                    bad = true;
                }
            }
            if *layer < 4 && UI_DEPS.contains(&name) {
                eprintln!("layer violation: {dir} depends on UI crate {name}");
                bad = true;
            }
        }
    }
    for (dir, allowed) in STANDALONE {
        let Ok(text) = fs::read_to_string(format!("crates/{dir}/Cargo.toml")) else {
            eprintln!("cannot read crates/{dir}/Cargo.toml");
            bad = true;
            continue;
        };
        for line in text.lines() {
            let name = line.split(['=', '.']).next().unwrap_or("").trim();
            if let Some(dep) = name.strip_prefix("ferroschem-")
                && !allowed.contains(&dep)
            {
                eprintln!("layer violation: {dir} must stay standalone but depends on {dep}");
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
