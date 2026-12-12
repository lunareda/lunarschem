// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading design files from disk, finding the symbols and subcircuit sheets
//! a design refers to, and writing each sheet back to its own file.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use ferroschem_ui_egui::{FerroSchemUi, SheetFile, parse_generator_ref};
use serde_json::Value;

use super::{MAX_AUTOLOAD_FILES, MAX_DOC_FILE_BYTES, write_output_file};

pub(super) fn read_bounded_bytes(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "file {} exceeds {} MiB limit",
            path.display(),
            max_bytes / (1024 * 1024)
        ));
    }
    Ok(buf)
}

/// Read a UTF-8 file with a strict byte ceiling (`MAX_DOC_FILE_BYTES`) to prevent OOM on
/// unexpectedly huge inputs.
pub(crate) fn read_bounded_utf8(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    file.take(MAX_DOC_FILE_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if (buf.len() as u64) > MAX_DOC_FILE_BYTES {
        return Err(format!(
            "file {} exceeds {} MiB limit",
            path.display(),
            MAX_DOC_FILE_BYTES / (1024 * 1024)
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("file {} is not valid UTF-8: {e}", path.display()))
}

fn sym_extension_variants(path: &str) -> Vec<String> {
    if let Some(stem) = path.strip_suffix(".sym") {
        vec![format!("{stem}.fsym")]
    } else if let Some(stem) = path.strip_suffix(".fsym") {
        vec![format!("{stem}.sym")]
    } else {
        vec![format!("{path}.sym"), format!("{path}.fsym")]
    }
}

fn find_asset_file(search_dirs: &[PathBuf], reference: &str) -> Option<PathBuf> {
    let norm = reference.trim().replace('\\', "/");
    let clean = norm.strip_prefix("./").unwrap_or(&norm);
    if clean.is_empty()
        || Path::new(clean)
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let base = clean.rsplit('/').next().unwrap_or(clean);
    if base.is_empty() || base == "." || base == ".." {
        return None;
    }

    let rel_variants = sym_extension_variants(clean);
    let base_variants = sym_extension_variants(base);

    // Pass 1: exact relative path (plus extension variants) across all search directories.
    for dir in search_dirs {
        let direct = dir.join(clean);
        if direct.is_file() {
            return Some(direct);
        }
        for variant in &rel_variants {
            let candidate = dir.join(variant);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // Pass 2: basename fallback across all search directories.
    for dir in search_dirs {
        let flat = dir.join(base);
        if flat.is_file() {
            return Some(flat);
        }
        for variant in &base_variants {
            let candidate = dir.join(variant);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Load any referenced external symbol files found alongside the schematic or in `search_dirs`.
pub(crate) fn autoload_referenced_symbols(
    ui: &mut FerroSchemUi,
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let refs_val = ui
        .session
        .execute("doc.referenced_symbols", &Value::Null)
        .map_err(|e| e.to_string())?;
    let Some(refs) = refs_val.as_array() else {
        return Ok(());
    };

    for item in refs {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        let Some(sym_ref) = item.as_str() else {
            continue;
        };
        if let Some((script_path, _)) = parse_generator_ref(sym_ref) {
            if !loaded_files.insert(format!("gen:{script_path}")) {
                continue;
            }
            let Some(path) = find_asset_file(search_dirs, &script_path) else {
                continue;
            };
            let Ok(text) = read_bounded_utf8(&path) else {
                continue;
            };
            ui.session
                .execute(
                    "lib.register_generator",
                    &serde_json::json!({ "name": script_path, "text": text }),
                )
                .map_err(|e| format!("failed to register generator `{}`: {e}", path.display()))?;
            continue;
        }
        if !loaded_files.insert(format!("sym:{sym_ref}")) {
            continue;
        }
        let Some(path) = find_asset_file(search_dirs, sym_ref) else {
            continue;
        };
        let Ok(text) = read_bounded_utf8(&path) else {
            continue;
        };
        ui.register_symbol_text(sym_ref, &text)
            .map_err(|e| format!("failed to register symbol `{}`: {e}", path.display()))?;
    }
    Ok(())
}

/// Most rounds of loading sheets that the sheets loaded before refer to.
const MAX_HIERARCHY_PASSES: usize = 16;

/// Load the subcircuit sheets the hierarchy refers to, and their symbols, from
/// files in `search_dirs`, as xschem finds a child sheet next to its parent.
/// Each round loads what the sheets of the round before refer to.
pub(crate) fn autoload_subcircuit_sheets(
    ui: &mut FerroSchemUi,
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    for _ in 0..MAX_HIERARCHY_PASSES {
        let refs = ui
            .session
            .execute("doc.subcircuit_refs", &Value::Null)
            .map_err(|e| e.to_string())?;
        let mut loaded_any = false;
        let names = |key: &str| -> Vec<Value> {
            refs.get(key)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        for candidates in names("schematics") {
            if loaded_files.len() >= MAX_AUTOLOAD_FILES {
                return Ok(());
            }
            let Some(candidates) = candidates.as_array() else {
                continue;
            };
            // The first name found is the sheet; the rest are other spellings.
            let found = candidates
                .iter()
                .filter_map(Value::as_str)
                .find_map(|name| {
                    if loaded_files.contains(&format!("sch:{name}")) {
                        return None;
                    }
                    find_asset_file(search_dirs, name).map(|path| (name.to_owned(), path))
                });
            let Some((name, path)) = found else {
                continue;
            };
            loaded_files.insert(format!("sch:{name}"));
            let Ok(text) = read_bounded_utf8(&path) else {
                continue;
            };
            ui.register_schematic_text(&name, &text)
                .map_err(|e| format!("failed to register sheet `{}`: {e}", path.display()))?;
            loaded_any = true;
        }
        for symbol in names("symbols") {
            let Some(sym_ref) = symbol.as_str() else {
                continue;
            };
            if loaded_files.len() >= MAX_AUTOLOAD_FILES {
                return Ok(());
            }
            if !loaded_files.insert(format!("sym:{sym_ref}")) {
                continue;
            }
            let Some(path) = find_asset_file(search_dirs, sym_ref) else {
                continue;
            };
            let Ok(text) = read_bounded_utf8(&path) else {
                continue;
            };
            ui.register_symbol_text(sym_ref, &text)
                .map_err(|e| format!("failed to register symbol `{}`: {e}", path.display()))?;
            loaded_any = true;
        }
        if !loaded_any {
            break;
        }
    }
    Ok(())
}

/// Folders searched for the files a design at `path` refers to: its own
/// folder, the project's library folders, then `lib_dirs`.
pub(super) fn design_search_dirs(
    ui: &FerroSchemUi,
    path: &Path,
    lib_dirs: &[PathBuf],
) -> Vec<PathBuf> {
    let start_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut search_dirs = vec![start_dir.to_path_buf()];
    search_dirs.extend(ui.session.resolve_project_lib_dirs(start_dir));
    search_dirs.extend(lib_dirs.iter().cloned());
    search_dirs
}

/// The file a subcircuit sheet called `name` is saved to: the file found for
/// that name as when loading, or else a new file of that name in the folder
/// of `top_path`, the design being saved.
fn sheet_file_path(
    ui: &FerroSchemUi,
    top_path: &Path,
    lib_dirs: &[PathBuf],
    name: &str,
) -> Result<PathBuf, String> {
    let search_dirs = design_search_dirs(ui, top_path, lib_dirs);
    if let Some(found) = find_asset_file(&search_dirs, name) {
        return Ok(found);
    }
    let norm = name.trim().replace('\\', "/");
    let clean = norm.strip_prefix("./").unwrap_or(&norm);
    let relative = Path::new(clean);
    let plain = !clean.is_empty()
        && relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    match search_dirs.first() {
        Some(dir) if plain => Ok(dir.join(relative)),
        _ => Err(format!(
            "cannot tell where to save the subcircuit sheet `{name}`"
        )),
    }
}

/// Write every subcircuit sheet of a design saved at `top_path` to its own
/// file. Stops at the first file that cannot be written.
pub(super) fn write_sheet_files(
    ui: &FerroSchemUi,
    top_path: &Path,
    lib_dirs: &[PathBuf],
    sheets: &[SheetFile],
) -> Result<(), String> {
    for sheet in sheets {
        let path = sheet_file_path(ui, top_path, lib_dirs, &sheet.name)?;
        if path == top_path {
            return Err(format!(
                "the subcircuit sheet `{}` would be saved over the design itself",
                sheet.name
            ));
        }
        write_output_file(&path, sheet.text.as_bytes())?;
    }
    Ok(())
}
