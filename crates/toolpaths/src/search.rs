// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding programs on `PATH` and in the usual install folders, reading the login shell's
//! `PATH`, and expanding `~` and `$VAR` in paths written in settings files.
//!
//! An app opened from a file manager (double-click on macOS, a desktop launcher on Linux)
//! gets a short `PATH` that lacks folders a terminal adds, such as a package manager's.
//! [`login_shell_env`] asks the user's login shell once, with a time limit, and
//! [`init_search_dirs`] passes its `PATH` to [`crate::set_extra_dirs`] and its tool variables
//! (such as `PDK_ROOT`) to [`crate::set_login_env`].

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

/// The environment the user's interactive login shell sets up, read once with a time limit.
/// `None` on Windows, when there is no shell, or when it is too slow.
///
/// The shell runs as both a login and an interactive shell (`-l -i`), so it reads the same
/// start-up files as a terminal window (on macOS `zsh` that includes `~/.zshrc`, where people
/// usually export `PATH` additions and `PDK_ROOT`).
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn login_shell_env() -> Option<std::collections::BTreeMap<String, String>> {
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
        .args([
            "-l",
            "-i",
            "-c",
            "printf '<<FSENV>>'; env -0; printf '<<END>>'",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    // Read on a helper thread so a chatty shell cannot fill the pipe and stall.
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = (&mut stdout).take(1024 * 1024).read_to_end(&mut bytes);
        bytes
    });
    let deadline = Instant::now() + Duration::from_secs(5);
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
    let bytes = reader.join().ok()?;
    parse_marked_env(&String::from_utf8_lossy(&bytes))
}

/// The variables between the markers that [`login_shell_env`] prints (`NAME=value`, each
/// ended by a NUL byte).
#[must_use]
pub fn parse_marked_env(text: &str) -> Option<std::collections::BTreeMap<String, String>> {
    let start = text.find("<<FSENV>>")? + "<<FSENV>>".len();
    let rest = text.get(start..)?;
    let end = rest.rfind("<<END>>")?;
    let body = rest.get(..end)?;
    let vars: std::collections::BTreeMap<String, String> = body
        .split('\0')
        .filter_map(|entry| entry.split_once('='))
        .filter(|(name, _)| !name.is_empty() && !name.contains(char::is_whitespace))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    (!vars.is_empty()).then_some(vars)
}

/// Fill the extra search folders and the login shell's tool variables: the login shell's
/// `PATH` (folders not already on this process's `PATH`), then the usual install folders, and
/// each tool's environment variable that the login shell sets. Hosts call this once at start,
/// off the interface thread, since the login shell can take a moment.
#[cfg(not(target_arch = "wasm32"))]
pub fn init_search_dirs() {
    let on_path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let login = login_shell_env().unwrap_or_default();
    let login_path: Vec<PathBuf> = login
        .get("PATH")
        .map(|p| {
            std::env::split_paths(p)
                .filter(|d| !d.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default();
    let mut extra: Vec<PathBuf> = Vec::new();
    for dir in login_path
        .into_iter()
        .chain(usual_install_dirs(home.as_deref()))
    {
        if !on_path.contains(&dir) && !extra.contains(&dir) {
            extra.push(dir);
        }
    }
    crate::set_extra_dirs(extra);
    let tool_vars: std::collections::BTreeMap<String, String> = crate::Tool::ALL
        .iter()
        .filter_map(|t| {
            let name = t.env_var();
            login.get(name).map(|v| (name.to_owned(), v.clone()))
        })
        .collect();
    crate::set_login_env(tool_vars);
}
