// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli config get|set|unset|list` reads and writes single settings by their
//! dotted name; `pdk use` and `lib add` are shortcuts for the two most common changes.
//! `--local` writes the local file (this machine only) in place of the shared one.

use std::path::{Path, PathBuf};

use lunarschem_script::edit::{parse_value, set_in_text};
use lunarschem_script::validate::unknown_settings;
use lunarschem_script::{LoadedWorkspace, WorkspaceFormat};
use serde_json::Value;

use super::{find_root, open_at, print_json};
use crate::flags::Flags;

pub(crate) fn run_config(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(args, &[], &["local", "json"])?;
    let root = find_root()?;
    match flags.positional.as_slice() {
        [cmd] if cmd == "list" => list(&root, flags.has("json")),
        [cmd, key] if cmd == "get" => get(&root, key, flags.has("json")),
        [cmd, key, value] if cmd == "set" => {
            write_setting(&root, key, Some(&parse_value(value)), flags.has("local"))
        }
        [cmd, key] if cmd == "unset" => write_setting(&root, key, None, flags.has("local")),
        _ => Err("usage: lunarschem-cli config <list | get <key> | set <key> <value> | unset <key>> [--local] [--json]".into()),
    }
}

fn list(root: &Path, json: bool) -> Result<(), String> {
    let (_, ws) = open_at(root)?;
    let rows = ws.settings();
    if json {
        let out: Vec<Value> = rows
            .iter()
            .map(
                |r| serde_json::json!({ "key": r.key, "value": r.value, "layer": r.layer.label() }),
            )
            .collect();
        return print_json(&Value::Array(out));
    }
    let width = rows.iter().map(|r| r.key.len()).max().unwrap_or(0);
    for row in rows {
        println!(
            "{:<width$}  {}  ({})",
            row.key,
            show(&row.value),
            row.layer.label()
        );
    }
    Ok(())
}

fn get(root: &Path, key: &str, json: bool) -> Result<(), String> {
    let (_, ws) = open_at(root)?;
    let value = ws.get(key).ok_or_else(|| format!("`{key}` is not set"))?;
    if json {
        return print_json(&value);
    }
    println!("{}", show(&value));
    Ok(())
}

fn show(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Set or remove `key` in the shared file, or with `local` in the local file, keeping the
/// rest of the file (and in TOML its comments) as it is.
pub(crate) fn write_setting(
    root: &Path,
    key: &str,
    value: Option<&Value>,
    local: bool,
) -> Result<(), String> {
    let ws =
        lunarschem_script::load_workspace(&root.to_string_lossy(), &lunarschem_script::NativeVfs)
            .map_err(|e| e.to_string())?;
    let (path, format) = target_file(&ws, root, local)?;
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let file = path.to_string_lossy().into_owned();
    let out = set_in_text(&text, format, &file, key, value).map_err(|e| e.to_string())?;
    if value.is_some() {
        let old = unknown_settings(&text, format);
        let mut new = unknown_settings(&out, format).into_iter();
        if let Some(name) = new.find(|name| !old.contains(name)) {
            return Err(format!("LunarSchem does not know the setting `{name}`"));
        }
    }
    std::fs::write(&path, out).map_err(|e| format!("{file}: {e}"))?;
    match value {
        Some(v) => println!("{key} = {} in {file}", show(v)),
        None => println!("removed {key} from {file}"),
    }
    Ok(())
}

fn target_file(
    ws: &LoadedWorkspace,
    _root: &Path,
    local: bool,
) -> Result<(PathBuf, WorkspaceFormat), String> {
    match ws.settings_file(local) {
        (_, _, false) if !local => {
            Err("this workspace has no shared file yet; run `lunarschem-cli init`".to_owned())
        }
        (path, format, _) => Ok((PathBuf::from(path), format)),
    }
}

pub(crate) fn run_pdk(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(args, &["corner", "root"], &["local"])?;
    let [cmd, name] = flags.positional.as_slice() else {
        return Err(
            "usage: lunarschem-cli pdk use <name> [--corner <corner>] [--root <dir>] [--local]"
                .into(),
        );
    };
    if cmd != "use" {
        return Err(format!("unknown `pdk {cmd}`; try `pdk use <name>`"));
    }
    let root = find_root()?;
    let local = flags.has("local");
    write_setting(&root, "pdk.name", Some(&Value::String(name.clone())), local)?;
    if let Some(corner) = flags.one("corner") {
        write_setting(
            &root,
            "pdk.corner",
            Some(&Value::String(corner.to_owned())),
            local,
        )?;
    }
    if let Some(dir) = flags.one("root") {
        // Where the PDK is installed differs per machine, so it goes in the local file.
        write_setting(
            &root,
            "pdk.root",
            Some(&Value::String(dir.to_owned())),
            true,
        )?;
    }
    Ok(())
}

pub(crate) fn run_lib_add(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(args, &[], &["local"])?;
    let [dir] = flags.positional.as_slice() else {
        return Err("usage: lunarschem-cli lib add <dir> [--local]".into());
    };
    let root = find_root()?;
    let (_, ws) = open_at(&root)?;
    let mut paths = ws.merged.libraries.search_paths.clone();
    let entry = relative_to(&root, Path::new(dir));
    if paths.contains(&entry) {
        println!("{entry} is already a library folder");
        return Ok(());
    }
    if !root.join(&entry).is_dir() && !Path::new(&entry).is_dir() {
        eprintln!("note: {entry} does not exist yet");
    }
    let layer_paths = if flags.has("local") {
        &ws.local.libraries.search_paths
    } else {
        &ws.shared.libraries.search_paths
    };
    paths.clone_from(layer_paths);
    paths.push(entry);
    let value = Value::Array(paths.into_iter().map(Value::String).collect());
    write_setting(
        &root,
        "libraries.search_paths",
        Some(&value),
        flags.has("local"),
    )
}

/// `dir` written relative to the workspace when it is inside it, so the file stays portable.
fn relative_to(root: &Path, dir: &Path) -> String {
    let absolute = lunarschem_files::real_path(dir).unwrap_or_else(|_| dir.to_path_buf());
    absolute.strip_prefix(root).map_or_else(
        |_| dir.to_string_lossy().into_owned(),
        |p| p.to_string_lossy().into_owned(),
    )
}
