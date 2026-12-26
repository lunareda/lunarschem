// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding the folder tools when nothing names them: ngspice's scripts and code models next
//! to the ngspice in use, and a PDK root in the places PDK installers use.
//!
//! A folder only counts when it holds what LunarSchem reads from it (`spinit`, a `.cm` code
//! model, a known PDK), so an empty or unrelated folder is never reported as found.

use std::path::{Path, PathBuf};

use crate::Tool;

/// PDK folder names that mark a PDK root.
pub const KNOWN_PDKS: &[&str] = &[
    "sky130A",
    "sky130B",
    "gf180mcuA",
    "gf180mcuB",
    "gf180mcuC",
    "gf180mcuD",
    "ihp-sg13g2",
];

/// Most links followed from a program to its real file.
const MAX_LINKS: usize = 16;

/// The folder `tool` points at when nothing names it, given the ngspice program in use (for
/// the two ngspice folders) and the environment (for the home folder). `None` for programs.
#[must_use]
pub fn auto_folder(
    tool: Tool,
    ngspice: Option<&Path>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    match tool {
        Tool::NgspiceScripts => ngspice_prefixes(ngspice)
            .iter()
            .map(|p| p.join("share").join("ngspice").join("scripts"))
            .find(|d| d.join("spinit").is_file()),
        Tool::NgspiceLibs => ngspice_prefixes(ngspice)
            .iter()
            .flat_map(|p| {
                [
                    p.join("lib").join("ngspice"),
                    p.join("lib64").join("ngspice"),
                    p.join("lib").join("x86_64-linux-gnu").join("ngspice"),
                    p.join("lib").join("aarch64-linux-gnu").join("ngspice"),
                ]
            })
            .find(|d| has_code_model(d)),
        Tool::PdkRoot => pdk_root_candidates(env)
            .into_iter()
            .find(|d| is_pdk_root(d)),
        _ => None,
    }
}

/// Whether `dir` holds at least one known PDK.
#[must_use]
pub fn is_pdk_root(dir: &Path) -> bool {
    KNOWN_PDKS.iter().any(|pdk| dir.join(pdk).is_dir())
}

/// Install folders (`bin/..`) of `program` as given and of the file its links lead to, then
/// the usual system prefixes.
fn ngspice_prefixes(program: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if !out.contains(&p) {
            out.push(p);
        }
    };
    if let Some(program) = program.filter(|p| p.is_absolute()) {
        for place in link_chain(program) {
            if let Some(prefix) = place.parent().and_then(Path::parent) {
                push(prefix.to_path_buf());
            }
        }
    }
    if cfg!(windows) {
        for base in ["C:\\Spice64", "C:\\Spice"] {
            push(PathBuf::from(base));
        }
    } else {
        for fixed in ["/opt/homebrew", "/usr/local", "/usr", "/opt/local"] {
            push(PathBuf::from(fixed));
        }
    }
    out
}

/// `path`, each link it leads through, and the real file, in that order.
fn link_chain(path: &Path) -> Vec<PathBuf> {
    let mut out = vec![path.to_path_buf()];
    let mut current = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        let Ok(target) = std::fs::read_link(&current) else {
            break;
        };
        let next = match current.parent() {
            Some(dir) if target.is_relative() => dir.join(target),
            _ => target,
        };
        if out.contains(&next) {
            break;
        }
        out.push(next.clone());
        current = next;
    }
    // Windows writes the real path as `\\?\C:\...`, which ngspice cannot use, and the links above
    // have led there already.
    if cfg!(not(windows))
        && let Ok(real) = std::fs::canonicalize(path)
        && !out.contains(&real)
    {
        out.push(real);
    }
    out
}

fn has_code_model(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .flatten()
            .take(4096)
            .any(|e| e.path().extension().is_some_and(|x| x == "cm"))
    })
}

/// Where PDK installers put PDKs, most specific first.
fn pdk_root_candidates(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(home) = env("HOME")
        .or_else(|| env("USERPROFILE"))
        .filter(|h| !h.trim().is_empty())
    {
        let home = PathBuf::from(home);
        for sub in [".ciel", ".volare", "pdks", "pdk"] {
            out.push(home.join(sub));
        }
    }
    if !cfg!(windows) {
        for fixed in [
            "/usr/local/share/pdk",
            "/opt/pdk",
            "/opt/pdks",
            "/foss/pdks",
        ] {
            out.push(PathBuf::from(fixed));
        }
    }
    out
}

/// Where compiled things named `name` are kept: the folder in the environment variable `var`, else
/// the user's own cache folder.
#[must_use]
pub fn cache_dir(var: &str, name: &str) -> PathBuf {
    let env = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = env(var) {
        return dir;
    }
    let base = env("XDG_CACHE_HOME")
        .or_else(|| env("LOCALAPPDATA").filter(|_| cfg!(windows)))
        .or_else(|| {
            let home = env("HOME")?;
            Some(if cfg!(target_os = "macos") {
                home.join("Library").join("Caches")
            } else {
                home.join(".cache")
            })
        });
    match base {
        Some(base) => base.join("lunarschem").join(name),
        None => std::env::temp_dir().join(format!("lunarschem-{name}-cache")),
    }
}

/// Where the desktop app keeps its preferences (`$XDG_CONFIG_HOME/lunarschem/prefs.json` or `~/.config/lunarschem/prefs.json`).
#[must_use]
pub fn desktop_prefs_path() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join("lunarschem").join("prefs.json"))
    } else if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(PathBuf::from(xdg).join("lunarschem").join("prefs.json"))
    } else {
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(|home| {
                PathBuf::from(home)
                    .join(".config")
                    .join("lunarschem")
                    .join("prefs.json")
            })
    }
}
