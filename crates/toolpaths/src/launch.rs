// SPDX-License-Identifier: GPL-3.0-or-later
//! What an outside program needs before it is started on Windows and macOS; nothing on Linux.
//!
//! On a Mac, Apple's compiler does not look in Homebrew's folders, where a build finds the libraries
//! that a tool needs, as Verilator does for its waveforms.
//!
//! Windows looks for the libraries of a program, and compilers look for their own parts, on `PATH`.
//! The folders of the tools FerroSchem found come first in it for the started program. A tool set in
//! Preferences then works without a change to the user's `PATH`, and does not load an older copy of
//! a library that another program put there.

use std::process::Command;

/// Set up a simulator or compiler. Call it after the command's own variables are set.
pub fn prepare(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    windows::prepare(command);
    #[cfg(target_os = "macos")]
    macos::prepare(command);
    command
}

/// Start another program, such as a script, without a console window of its own. It gets the user's
/// `PATH` as it is.
pub fn without_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    windows::without_window(command);
    command
}

#[cfg(target_os = "macos")]
mod macos {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// Homebrew on Apple silicon. On an Intel Mac it uses `/usr/local`, where the compiler looks.
    const HOMEBREW: &str = "/opt/homebrew";

    pub(super) fn prepare(command: &mut Command) {
        for (name, folder) in [("CPATH", "include"), ("LIBRARY_PATH", "lib")] {
            let folder = Path::new(HOMEBREW).join(folder);
            let set_already = command.get_envs().any(|(n, _)| n == name);
            if set_already || !folder.is_dir() {
                continue;
            }
            // What the user has set comes first.
            let own = std::env::var_os(name).filter(|v| !v.is_empty());
            let mut all: Vec<PathBuf> = own.iter().flat_map(std::env::split_paths).collect();
            all.push(folder);
            if let Ok(joined) = std::env::join_paths(all) {
                command.env(name, joined);
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::io::IsTerminal as _;
    use std::os::windows::process::CommandExt as _;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use crate::Tool;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub(super) fn without_window(command: &mut Command) {
        // A console program started by a windowed one, as the desktop app, opens a window of its
        // own. In a terminal it shares that one, and Ctrl+C must still reach it.
        if !has_terminal() {
            command.creation_flags(CREATE_NO_WINDOW);
        }
    }

    pub(super) fn prepare(command: &mut Command) {
        without_window(command);
        let folders = tool_folders();
        let own = command
            .get_envs()
            .find(|(name, _)| name.eq_ignore_ascii_case("PATH"))
            .and_then(|(_, value)| value.map(OsString::from));
        let path = own.or_else(|| std::env::var_os("PATH")).unwrap_or_default();
        // The shell of MSYS2 goes last: it has programs with the names of Windows' own, as `find`.
        let (last, first): (Vec<_>, Vec<_>) = folders
            .iter()
            .cloned()
            .partition(|f| f.ends_with("usr\\bin"));
        let mut all = first;
        all.extend(std::env::split_paths(&path));
        all.extend(last);
        // Placeholders that only offer to install a program, such as `python3`.
        all.sort_by_key(|folder| folder.ends_with("WindowsApps"));
        if let Ok(joined) = std::env::join_paths(all) {
            command.env("PATH", joined);
        }
        // OpenVAF asks this variable which MSYS2 compiler to link with.
        if std::env::var_os("MSYSTEM").is_none()
            && folders.iter().any(|f| f.ends_with("ucrt64\\bin"))
        {
            command.env("MSYSTEM", "UCRT64");
        }
    }

    fn has_terminal() -> bool {
        std::io::stdin().is_terminal()
            || std::io::stdout().is_terminal()
            || std::io::stderr().is_terminal()
    }

    /// The folders with the libraries and helper programs of the compilers in use.
    fn tool_folders() -> Vec<PathBuf> {
        let mut out = Vec::new();
        for tool in [Tool::Vvp, Tool::Cc, Tool::Ghdl] {
            let Some(bin) = crate::resolve(tool)
                .map(|r| r.path)
                .filter(|p| p.is_absolute() && p.is_file())
                .and_then(|p| p.parent().map(Path::to_path_buf))
            else {
                continue;
            };
            // GHDL's own library sits beside `bin` in some builds.
            let lib = (tool == Tool::Ghdl).then(|| bin.with_file_name("lib"));
            // `make` and the shell of MSYS2, beside its compilers.
            let shell = bin
                .ends_with("ucrt64\\bin")
                .then(|| bin.ancestors().nth(2).map(|root| root.join("usr\\bin")))
                .flatten();
            for folder in [Some(bin), lib, shell].into_iter().flatten() {
                if folder.is_dir() && !out.contains(&folder) {
                    out.push(folder);
                }
            }
        }
        out
    }
}
