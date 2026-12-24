// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools that ship with FerroSchem, found from where the running program is.

use std::collections::BTreeMap;
use std::path::Path;

use crate::Tool;

/// Register the tools beside this program, such as `ngspice`, as lowest-priority fallbacks: a clean
/// install simulates at once, and a tool the user installed or named still comes first. The desktop
/// app and the command line call this once at start.
pub fn register_bundled_tools() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let bundled = exe.parent().map(bundled_beside).unwrap_or_default();
    if !bundled.is_empty() {
        crate::set_bundled(bundled);
    }
}

/// The bundled tools of a program in `exe_dir`.
#[must_use]
pub fn bundled_beside(exe_dir: &Path) -> BTreeMap<Tool, std::path::PathBuf> {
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
