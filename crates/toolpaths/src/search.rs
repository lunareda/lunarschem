// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding programs on `PATH` and in the usual install folders, reading the login shell's
//! `PATH`, and expanding `~` and `$VAR` in paths written in settings files.
//!
//! An app opened from a file manager (double-click on macOS, a desktop launcher on Linux)
//! gets a short `PATH` that lacks folders a terminal adds, such as a package manager's.
//! [`login_shell_path`] asks the user's login shell once, with a time limit, and the hosts
//! pass the result to [`crate::set_extra_dirs`].

use std::path::{Path, PathBuf};

/// Folders where package managers usually install programs, searched after `PATH`.
#[must_use]
pub fn usual_install_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(var) {
                let base = PathBuf::from(base);
                for sub in ["ngspice\\bin", "iverilog\\bin", "GHDL\\bin", "KLayout"] {
                    out.push(base.join(sub));
                }
            }
        }
        if let Some(home) = home {
            out.push(home.join("scoop").join("shims"));
        }
        return out;
    }
    for fixed in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/opt/local/bin",
        "/usr/bin",
        "/bin",
        "/snap/bin",
        "/opt/oss-cad-suite/bin",
    ] {
        out.push(PathBuf::from(fixed));
    }
    if let Some(home) = home {
        out.push(home.join(".local").join("bin"));
        out.push(home.join("bin"));
        out.push(home.join(".cargo").join("bin"));
        out.push(home.join(".nix-profile").join("bin"));
    }
    out
}

/// The first `name` (or `name.exe`) on `PATH`, then in `extra`. A name with a folder in it
/// is checked as it is.
#[must_use]
pub fn find_program(name: &str, extra: &[PathBuf]) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let given = Path::new(name);
    if given.components().count() > 1 {
        return is_program(given).then(|| given.to_path_buf());
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(extra.iter().cloned());
    dirs.iter().find_map(|dir| {
        [dir.join(name), dir.join(format!("{name}.exe"))]
            .into_iter()
            .find(|p| is_program(p))
    })
}

fn is_program(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Expand `~`, `$VAR` and `${VAR}` in `raw`, then make a relative result relative to `base`.
///
/// An unknown variable is an error naming it, so a typo shows up instead of a silent miss.
/// `$$` writes a single `$`.
pub fn expand_path(
    raw: &str,
    base: Option<&Path>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, String> {
    let raw = raw.trim();
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    if let Some(after) = rest.strip_prefix('~')
        && (after.is_empty() || after.starts_with('/') || after.starts_with('\\'))
    {
        let home = env("HOME")
            .or_else(|| env("USERPROFILE"))
            .ok_or_else(|| "`~` used but no home folder is known".to_owned())?;
        out.push_str(&home);
        rest = after;
    }
    let mut chars = rest.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some((_, '$')) => {
                chars.next();
                out.push('$');
            }
            Some((start, '{')) => {
                let tail = rest.get(start + 1..).unwrap_or_default();
                let Some(end) = tail.find('}') else {
                    return Err(format!("`${{` without a closing `}}` in `{raw}`"));
                };
                let name = tail.get(..end).unwrap_or_default();
                out.push_str(&lookup(name, env)?);
                // Skip the name and the closing brace.
                for _ in 0..=name.chars().count() + 1 {
                    chars.next();
                }
            }
            Some((_, n)) if n == '_' || n.is_ascii_alphabetic() => {
                let tail = rest.get(i + 1..).unwrap_or_default();
                let name: String = tail
                    .chars()
                    .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
                    .collect();
                out.push_str(&lookup(&name, env)?);
                for _ in 0..name.chars().count() {
                    chars.next();
                }
            }
            _ => out.push('$'),
        }
    }
    let path = PathBuf::from(out);
    Ok(match base {
        Some(base) if path.is_relative() && !path.as_os_str().is_empty() => base.join(path),
        _ => path,
    })
}

fn lookup(name: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    if name.is_empty() {
        return Err("empty variable name after `$`".to_owned());
    }
    env(name).ok_or_else(|| format!("environment variable `{name}` is not set"))
}

/// The `PATH` the user's login shell sets up, as a list of folders, read once with a
/// two-second limit. `None` on Windows, when there is no shell, or when it is too slow.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn login_shell_path() -> Option<Vec<PathBuf>> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    if cfg!(windows) {
        return None;
    }
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "/bin/sh".to_owned());
    // Markers keep start-up messages printed by the shell's own files out of the result.
    let mut child = Command::new(&shell)
        .args(["-l", "-c", "printf '<<FSPATH>>%s<<END>>' \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut text = String::new();
    child
        .stdout
        .take()?
        .take(64 * 1024)
        .read_to_string(&mut text)
        .ok()?;
    parse_marked_path(&text)
}

/// The folders between the markers that [`login_shell_path`] prints.
#[must_use]
pub fn parse_marked_path(text: &str) -> Option<Vec<PathBuf>> {
    let start = text.find("<<FSPATH>>")? + "<<FSPATH>>".len();
    let rest = text.get(start..)?;
    let end = rest.find("<<END>>")?;
    let value = rest.get(..end)?;
    let dirs: Vec<PathBuf> = std::env::split_paths(value)
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    (!dirs.is_empty()).then_some(dirs)
}

/// Fill the extra search folders: the login shell's `PATH` (folders not already on this
/// process's `PATH`), then the usual install folders. Hosts call this once at start, off the
/// interface thread, since the login shell can take a moment.
#[cfg(not(target_arch = "wasm32"))]
pub fn init_search_dirs() {
    let on_path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let mut extra: Vec<PathBuf> = Vec::new();
    let candidates = login_shell_path()
        .unwrap_or_default()
        .into_iter()
        .chain(usual_install_dirs(home.as_deref()));
    for dir in candidates {
        if !on_path.contains(&dir) && !extra.contains(&dir) {
            extra.push(dir);
        }
    }
    crate::set_extra_dirs(extra);
}
