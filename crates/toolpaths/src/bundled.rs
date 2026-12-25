// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools that ship with FerroSchem, found from where the running program is.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::Tool;

/// Register the tools beside this program, such as `ngspice`, as lowest-priority fallbacks: a clean
/// install simulates at once, and a tool the user installed or named still comes first. The desktop
/// app and the command line call this once at start.
pub fn register_bundled_tools() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let bundled = bundled_with(&exe);
    if !bundled.is_empty() {
        crate::set_bundled(bundled);
    }
}

/// The bundled tools of the program `exe`, or of the program it links to: macOS names the link that
/// was started, such as `~/.local/bin/ferroschem-cli`, not the program inside the app.
#[must_use]
pub fn bundled_with(exe: &Path) -> BTreeMap<Tool, PathBuf> {
    let beside = |exe: &Path| exe.parent().map(bundled_beside).unwrap_or_default();
    let found = beside(exe);
    // Links are for macOS and Linux; Windows writes a real path in a form other programs refuse.
    if !found.is_empty() || cfg!(windows) {
        return found;
    }
    exe.canonicalize()
        .map(|real| beside(&real))
        .unwrap_or_default()
}

/// The bundled tools of a program in `exe_dir`.
#[must_use]
pub fn bundled_beside(exe_dir: &Path) -> BTreeMap<Tool, PathBuf> {
    // The .app bundle, the .deb and AppImage (`usr/lib/<binary>/`), and the .msi and the
    // portable archives (next to the program).
    let candidates = [
        exe_dir.join("../Resources/ngspice"),
        exe_dir.join("../lib/ferroschem-desktop/ngspice"),
        exe_dir.join("../share/ferroschem/ngspice"),
        exe_dir.join("ngspice"),
    ];
    let mut bundled = BTreeMap::new();
    for root in candidates {
        let bin = if cfg!(windows) {
            let con = root.join("bin/ngspice_con.exe");
            if con.is_file() {
                con
            } else {
                root.join("bin/ngspice.exe")
            }
        } else {
            root.join("bin/ngspice")
        };
        if bin.is_file() {
            bundled.insert(Tool::Ngspice, bin);
            let scripts = root.join("share/ngspice/scripts");
            if scripts.is_dir() {
                bundled.insert(Tool::NgspiceScripts, scripts);
            }
            break;
        }
    }
    bundled
}

/// Where an ngspice that was moved after its build (the copy bundled with FerroSchem) finds its
/// start-up scripts and code models: `<root>/bin/ngspice` with `<root>/share/ngspice/scripts`
/// and `<root>/lib/ngspice`. The bundled `spinit` names `$FERROSCHEM_NGSPICE_LIB`
/// (`scripts/build-ngspice-native.sh`); for any other ngspice these name its own folders.
/// Everything that starts ngspice sets these.
#[must_use]
pub fn ngspice_env(program: &Path) -> Vec<(&'static str, PathBuf)> {
    let Some(root) = program.parent().and_then(Path::parent) else {
        return Vec::new();
    };
    let scripts = root.join("share").join("ngspice").join("scripts");
    if !scripts.join("spinit").is_file() {
        return Vec::new();
    }
    vec![
        ("SPICE_SCRIPTS", scripts),
        ("FERROSCHEM_NGSPICE_LIB", root.join("lib").join("ngspice")),
    ]
}
