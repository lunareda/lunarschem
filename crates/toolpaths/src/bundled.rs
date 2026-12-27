// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools that ship with LunarSchem, found from where the running program is.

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
/// was started, such as `~/.local/bin/lunarschem-cli`, not the program inside the app.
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

/// The folder `name` that is installed with this program, such as `web`, the web app.
#[must_use]
pub fn bundled_dir(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // As for the tools: a link beside other programs leads to the one that is installed.
    let real = (!cfg!(windows)).then(|| exe.canonicalize().ok()).flatten();
    [Some(exe), real]
        .into_iter()
        .flatten()
        .filter_map(|exe| exe.parent().map(|dir| places(dir, name)))
        .flatten()
        .find(|dir| dir.is_dir())
}

/// Where the installers put the folder `name`: the .app bundle, the .deb and AppImage
/// (`usr/lib/<binary>/`), and the .msi and the portable archives (next to the program).
fn places(exe_dir: &Path, name: &str) -> [PathBuf; 4] {
    [
        exe_dir.join("../Resources").join(name),
        exe_dir.join("../lib/lunarschem-desktop").join(name),
        exe_dir.join("../share/lunarschem").join(name),
        exe_dir.join(name),
    ]
}

/// The bundled tools of a program in `exe_dir`.
#[must_use]
pub fn bundled_beside(exe_dir: &Path) -> BTreeMap<Tool, PathBuf> {
    let mut bundled = BTreeMap::new();
    for root in places(exe_dir, "ngspice") {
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

/// Where an ngspice that was moved after its build (the copy bundled with LunarSchem) finds its
/// start-up scripts and code models: `<root>/bin/ngspice` with `<root>/share/ngspice/scripts`
/// and `<root>/lib/ngspice`. The bundled `spinit` names `$LUNARSCHEM_NGSPICE_LIB`
/// (`scripts/build-ngspice-native.sh`); for any other ngspice these name its own folders.
/// Everything that starts ngspice sets these.
#[must_use]
pub fn ngspice_env(program: &Path) -> Vec<(&'static str, PathBuf)> {
    let found = ngspice_env_beside(program);
    // A link, such as `~/.local/bin/ngspice`, leads to the folder that has them. Links are for macOS
    // and Linux; Windows writes a real path in a form other programs refuse.
    if !found.is_empty() || cfg!(windows) {
        return found;
    }
    program
        .canonicalize()
        .map(|real| ngspice_env_beside(&real))
        .unwrap_or_default()
}

fn ngspice_env_beside(program: &Path) -> Vec<(&'static str, PathBuf)> {
    let Some(root) = program.parent().and_then(Path::parent) else {
        return Vec::new();
    };
    let scripts = root.join("share").join("ngspice").join("scripts");
    if !scripts.join("spinit").is_file() {
        return Vec::new();
    }
    vec![
        ("SPICE_SCRIPTS", scripts),
        ("LUNARSCHEM_NGSPICE_LIB", root.join("lib").join("ngspice")),
    ]
}
