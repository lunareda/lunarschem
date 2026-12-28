// SPDX-License-Identifier: GPL-3.0-or-later
//! Puts the icon and the version details into the Windows program: Explorer and shortcuts take the
//! icon from there, and the task manager the name. Other systems have them in their packages.

use std::process::ExitCode;

/// Drawn by `cargo xtask icons`.
const ICON: &str = "assets/icon.ico";

fn main() -> ExitCode {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return ExitCode::SUCCESS;
    }
    // The version comes from the package.
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(ICON)
        .set("ProductName", "LunarSchem")
        .set("FileDescription", "LunarSchem")
        .set("CompanyName", "LunarEDA")
        .set("OriginalFilename", "lunarschem-desktop.exe")
        .set(
            "LegalCopyright",
            "Copyright (C) 2026 LunarEDA Contributors, GPL-3.0-or-later",
        );
    match resource.compile() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("the icon and version details of the Windows program: {err}");
            ExitCode::FAILURE
        }
    }
}
