// SPDX-License-Identifier: GPL-3.0-or-later
//! Flags that work with every subcommand: `--workspace <dir>` opens that workspace in place
//! of the one found from the input file, and `--tool <name>=<path>` sets a tool path for
//! this run only, above every settings file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use lunarschem_toolpaths::{Layer, Tool};

static WORKSPACE: OnceLock<PathBuf> = OnceLock::new();
static TOOL_VALUES: OnceLock<Vec<String>> = OnceLock::new();

/// The folder given with `--workspace`, if any.
pub(crate) fn workspace_dir() -> Option<&'static Path> {
    WORKSPACE.get().map(PathBuf::as_path)
}

/// The `--tool` values given, for a command that starts this program again.
pub(crate) fn tool_values() -> &'static [String] {
    TOOL_VALUES.get().map_or(&[], Vec::as_slice)
}

/// Take the global flags out of `args` and apply them. `--tool` is only taken when its value
/// is `name=path` with a known tool name, since `drc` and `lvs` have a `--tool` of their own.
pub(crate) fn take(args: &mut Vec<String>) -> Result<(), String> {
    let mut tools: BTreeMap<Tool, String> = BTreeMap::new();
    let mut values = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args.get(i).cloned().unwrap_or_default();
        if let Some(dir) = arg.strip_prefix("--workspace=") {
            set_workspace(dir)?;
            args.remove(i);
            continue;
        }
        if arg == "--workspace" {
            let dir = args
                .get(i + 1)
                .cloned()
                .ok_or("missing folder after `--workspace`")?;
            set_workspace(&dir)?;
            args.drain(i..=i + 1);
            continue;
        }
        let tool_value = if let Some(v) = arg.strip_prefix("--tool=") {
            Some((v.to_owned(), 1))
        } else if arg == "--tool" {
            args.get(i + 1).map(|v| (v.clone(), 2))
        } else {
            None
        };
        if let Some((value, width)) = tool_value
            && let Some((name, path)) = value.split_once('=')
            && let Some(tool) = Tool::from_key(name.trim())
        {
            if path.trim().is_empty() {
                return Err(format!("`--tool {name}=` needs a path"));
            }
            tools.insert(tool, path.trim().to_owned());
            values.push(value.clone());
            args.drain(i..i + width);
            continue;
        }
        i += 1;
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    lunarschem_toolpaths::set_extra_dirs(lunarschem_toolpaths::usual_install_dirs(home.as_deref()));
    if !tools.is_empty() {
        lunarschem_toolpaths::set_layer(Layer::CommandLine, tools);
        let _ = TOOL_VALUES.set(values);
    }
    Ok(())
}

fn set_workspace(dir: &str) -> Result<(), String> {
    let path = PathBuf::from(dir);
    if !path.is_dir() {
        return Err(format!("`--workspace {dir}`: no such folder"));
    }
    WORKSPACE
        .set(path)
        .map_err(|_| "`--workspace` given twice".to_owned())
}
