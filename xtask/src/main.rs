// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace maintenance tasks (`cargo xtask layers`, `cargo xtask brand-check`,
//! `cargo xtask ui-components`,
//! `cargo xtask web`, `cargo xtask ngspice-wasm`, `cargo xtask update-manifest`).
use std::{fs, process::ExitCode};

mod brand;
mod brand_git;
mod icons;
mod ngspice_wasm;
mod third_party;
mod ui_guard;
mod update_release;
mod verify;
mod web;

/// (crate dir, layer). A crate may only depend on lunarschem crates of a lower layer.
/// The LunarWave and LunarLayout crates come from their own repositories and keep their own rules
/// there.
const LAYERS: &[(&str, u8)] = &[
    ("core", 0),
    ("files", 0),
    ("https", 0),
    ("toolpaths", 0),
    ("format", 1),
    ("netlist", 1),
    ("render", 1),
    ("sim", 1),
    ("hdl", 1),
    ("script", 1),
    ("update", 1),
    ("engine", 2),
    ("mcp", 3),
    ("assistant", 3),
    ("ui-egui", 4),
];
/// UI crates only the app layer may use. The LunarWave and LunarLayout widgets draw with egui, so
/// they count as ones; the LunarWave dataset and reader crates and `lunarlayout` may be used
/// anywhere.
const UI_DEPS: &[&str] = &[
    "egui",
    "eframe",
    "winit",
    "wgpu",
    "rfd",
    "lunarwave-egui",
    "lunarlayout-egui",
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("layers") => layers(),
        Some("verify") => verify::run_verify(args.get(2..).unwrap_or(&[])),
        Some("brand-check") => brand::run_brand_check(args.get(2..).unwrap_or(&[])),
        Some("ui-components") => ui_guard::run_ui_guard(),
        Some("web") => web::run_web(args.get(2..).unwrap_or(&[])),
        Some("ngspice-wasm") => ngspice_wasm::run_ngspice_wasm(args.get(2..).unwrap_or(&[])),
        Some("icons") => icons::run_icons(args.get(2..).unwrap_or(&[])),
        Some("update-keygen") => update_release::run_keygen(args.get(2..).unwrap_or(&[])),
        Some("update-manifest") => update_release::run_manifest(args.get(2..).unwrap_or(&[])),
        Some("third-party") => third_party::run_third_party(args.get(2..).unwrap_or(&[])),
        _ => {
            eprintln!(
                "usage: cargo xtask <verify|layers|brand-check|ui-components|web|ngspice-wasm|icons|update-keygen|update-manifest|third-party> [options]"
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
            if let Some(dep) = name.strip_prefix("lunarschem-") {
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
    if bad {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
