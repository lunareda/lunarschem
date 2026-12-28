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
        // Where ngspice's own archive unpacks to, and the two installers that need no
        // administrator: KLayout's and Python's.
        out.push(PathBuf::from("C:\\Spice64\\bin"));
        if let Some(base) = std::env::var_os("APPDATA") {
            out.push(PathBuf::from(base).join("KLayout"));
        }
        if let Some(base) = std::env::var_os("LOCALAPPDATA") {
            out.extend(python_dirs(&PathBuf::from(base).join("Programs\\Python")));
        }
        // The compilers of MSYS2, which the Verilog-A and code model steps use.
        out.push(PathBuf::from("C:\\msys64\\ucrt64\\bin"));
        if let Some(home) = home {
            out.push(home.join("scoop").join("shims"));
        }
        out.extend(guide_dirs(Path::new("C:\\Tools")));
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
    if cfg!(target_os = "macos") {
        // KLayout's own disk image, and the folder that Homebrew's package makes.
        for app in ["klayout.app", "KLayout/klayout.app"] {
            out.push(Path::new("/Applications").join(app).join("Contents/MacOS"));
        }
    }
    if let Some(home) = home {
        out.push(home.join(".local").join("bin"));
        out.push(home.join("bin"));
        out.push(home.join(".cargo").join("bin"));
        out.push(home.join(".nix-profile").join("bin"));
    }
    out
}

/// Where the Windows guide in the docs puts the tools that have no installer, under its `C:\Tools`:
/// the folders of their builds, and those of the small `.cmd` starters that it makes for others.
#[must_use]
pub fn guide_dirs(tools: &Path) -> Vec<PathBuf> {
    let under = |sub: &[&str]| {
        sub.iter()
            .fold(tools.to_path_buf(), |dir, part| dir.join(part))
    };
    vec![
        under(&["iverilog", "bin"]),
        under(&["verilator", "bin"]),
        under(&["OpenVAF"]),
        // `magic.cmd` and `netgen.cmd`, then `yosys.cmd`.
        under(&["layout"]),
        under(&[]),
    ]
}

/// The file names that a program called `name` can have, in the order they are tried. Windows starts
/// only what has an ending, and some tools have a script without one beside them. A `.cmd` file starts
/// a program that needs settings of its own first.
#[must_use]
pub fn file_names(name: &str, windows: bool) -> Vec<String> {
    let exe = format!("{name}.exe");
    if windows {
        vec![exe, format!("{name}.cmd"), name.to_owned()]
    } else {
        vec![name.to_owned(), exe]
    }
}

/// The `Python3*` folders in `base`, the newest version first.
fn python_dirs(base: &Path) -> Vec<PathBuf> {
    let mut found: Vec<(u32, PathBuf)> = std::fs::read_dir(base)
        .into_iter()
        .flatten()
        .flatten()
        .take(256)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let digits: String = name
                .strip_prefix("Python3")?
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            Some((digits.parse().ok()?, entry.path()))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, dir)| dir).collect()
}

/// On Windows, `ngspice_con.exe` for an `ngspice.exe` that has it beside it. `ngspice.exe` opens
/// a window and waits there for the user, so a run started with it never ends.
pub(crate) fn console_twin(program: PathBuf) -> PathBuf {
    let plain = program
        .file_stem()
        .is_some_and(|stem| stem.eq_ignore_ascii_case("ngspice"));
    if cfg!(windows) && plain {
        let twin = program.with_file_name("ngspice_con.exe");
        if twin.is_file() {
            return twin;
        }
    }
    program
}

/// The first `name` ([`file_names`]) on `PATH`, then in `extra`. A name with a folder in it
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
    if cfg!(windows) {
        // Windows puts placeholders here that only offer to install a program (Python), so
        // a program installed anywhere else comes first.
        dirs.sort_by_key(|dir| dir.ends_with("WindowsApps"));
    }
    let names = file_names(name, cfg!(windows));
    dirs.iter().find_map(|dir| {
        let mut found = names.iter().map(|name| dir.join(name));
        found.find(|p| is_program(p) && !is_developer_placeholder(p))
    })
}

/// The first executable from `names` ([`file_names`] of each) inside `dir`.
#[must_use]
pub fn find_program_in_dir(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    names.iter().find_map(|name| {
        file_names(name, cfg!(windows))
            .into_iter()
            .map(|c| dir.join(c))
            .find(|p| is_program(p) && !is_developer_placeholder(p))
    })
}

/// Whether `path` is one of the `/usr/bin` programs that every Mac has and that, without Apple's
/// developer tools, only open a window offering to install them.
fn is_developer_placeholder(path: &Path) -> bool {
    const NAMES: &[&str] = &["cc", "c++", "clang", "clang++", "gcc", "g++", "python3"];
    cfg!(target_os = "macos")
        && path.parent() == Some(Path::new("/usr/bin"))
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| NAMES.contains(&n))
        && std::env::var_os("DEVELOPER_DIR").is_none()
        && ![
            // The folder chosen with `xcode-select`, then the two that it looks for itself.
            "/var/db/xcode_select_link",
            "/Library/Developer/CommandLineTools",
            "/Applications/Xcode.app",
        ]
        .iter()
        .any(|dir| Path::new(dir).is_dir())
}

fn is_program(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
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
