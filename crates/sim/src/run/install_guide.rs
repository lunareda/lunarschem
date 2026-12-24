// SPDX-License-Identifier: GPL-3.0-or-later
//! What to tell a user whose computer has no ngspice.
//!
//! The desktop app runs the ngspice installed on the computer. When it is
//! missing, a run fails with [`SimError::BackendUnavailable`](crate::SimError),
//! and the app shows these steps for the user's operating system instead of the
//! bare error. Plain text only, so it builds for `wasm32` like the rest of the
//! crate (the web app has its own simulator and never needs it).

use serde::Serialize;

/// The ngspice project's download page.
pub const NGSPICE_DOWNLOAD_PAGE: &str = "https://ngspice.sourceforge.io/download.html";

/// One step of the install guide, with the command to type when there is one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstallStep {
    pub text: &'static str,
    pub command: Option<&'static str>,
}

const fn step(text: &'static str) -> InstallStep {
    InstallStep {
        text,
        command: None,
    }
}

const fn run(text: &'static str, command: &'static str) -> InstallStep {
    InstallStep {
        text,
        command: Some(command),
    }
}

const MACOS: &[InstallStep] = &[
    step("Install Homebrew from brew.sh, if it is not on this Mac yet."),
    run("In Terminal, run:", "brew install ngspice"),
    step("Quit and reopen FerroSchem."),
];

const LINUX: &[InstallStep] = &[
    run("Debian or Ubuntu:", "sudo apt install ngspice"),
    run("Fedora:", "sudo dnf install ngspice"),
    run("Arch:", "sudo pacman -S ngspice"),
    step("Quit and reopen FerroSchem."),
];

const WINDOWS: &[InstallStep] = &[
    step("Download the 64-bit Windows archive (.7z) from the ngspice download page."),
    run(
        "In PowerShell, in the folder with the download, run:",
        "tar -xf (Get-Item ngspice-*_64.7z) -C C:\\",
    ),
    step("Quit and reopen FerroSchem."),
];

const OTHER: &[InstallStep] = &[
    step("Install ngspice with your system's package manager, or build it from the download page."),
    step("Quit and reopen FerroSchem."),
];

/// The install steps for `os`, as `std::env::consts::OS` names it.
#[must_use]
pub fn ngspice_install_steps(os: &str) -> &'static [InstallStep] {
    match os {
        "macos" => MACOS,
        "linux" => LINUX,
        "windows" => WINDOWS,
        _ => OTHER,
    }
}

/// The last step for every system: ngspice somewhere off the `PATH`.
pub const NGSPICE_PATH_HINT: &str =
    "If ngspice is installed somewhere else, set NGSPICE_BIN to its full path.";

/// True when a run's error says the ngspice program could not be found, as
/// opposed to ngspice running and failing.
#[must_use]
pub fn is_ngspice_missing(error: &str) -> bool {
    error.contains("ngspice executable") && error.contains("not found")
}
