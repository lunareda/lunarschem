// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading design files from disk, finding the symbols and subcircuit sheets
//! a design refers to, and writing each sheet back to its own file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use lunarschem_engine::{FileStamp, text_to_write};
use lunarschem_files::AssetSearch;
use lunarschem_ui_egui::{LunarSchemUi, SheetFile, parse_generator_ref};
use serde_json::Value;

use super::workspace_files::refresh_if_inside_workspace;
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

/// Load any referenced external symbol files found alongside the schematic or in `search_dirs`.
pub(crate) fn autoload_referenced_symbols(
    ui: &mut LunarSchemUi,
    search_dirs: &AssetSearch,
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
            let Some(path) = search_dirs.find(&script_path) else {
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
        let Some(path) =
            search_dirs.find_unless_builtin(sym_ref, lunarschem_engine::is_builtin_path)
        else {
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
    ui: &mut LunarSchemUi,
    search_dirs: &AssetSearch,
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
                    search_dirs
                        .find_unless_builtin(name, lunarschem_engine::is_builtin_path)
                        .map(|path| (name.to_owned(), path))
                });
            let Some((name, path)) = found else {
                continue;
            };
            loaded_files.insert(format!("sch:{name}"));
            // Looked at first, as for the design itself.
            let on_disk = FileStamp::of(&path);
            let Ok(text) = read_bounded_utf8(&path) else {
                continue;
            };
            ui.register_schematic_text(&name, &text)
                .map_err(|e| format!("failed to register sheet `{}`: {e}", path.display()))?;
            // Saved back to this file, never to one a later search finds.
            let source = path.to_string_lossy().into_owned();
            ui.note_file(ui.active_tab_id(), &source, on_disk);
            ui.session.sheet_sources.insert(name.clone(), source);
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
            let Some(path) =
                search_dirs.find_unless_builtin(sym_ref, lunarschem_engine::is_builtin_path)
            else {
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

/// The parts of each open design whose files were looked for.
#[derive(Debug, Default)]
pub(crate) struct PartsLoaded {
    revision: Option<(u64, u64)>,
    by_tab: BTreeMap<u64, BTreeSet<String>>,
}

impl PartsLoaded {
    /// Load the subcircuit sheets of parts placed since the design was opened, however they
    /// got there: without them a new testbench could not be simulated until it was opened
    /// again. Looks at the design in front, and only when it has a part it did not have.
    pub(crate) fn load_new(&mut self, ui: &mut LunarSchemUi, lib_dirs: &[PathBuf]) {
        let tab = ui.active_tab_id();
        let now = Some((tab, ui.session.revision()));
        if self.revision == now {
            return;
        }
        self.revision = now;
        let Some(sheet) = ui.session.document.as_schematic() else {
            return;
        };
        let known = self.by_tab.entry(tab).or_default();
        let before = known.len();
        for part in &sheet.instances {
            if !known.contains(&part.symbol) {
                known.insert(part.symbol.clone());
            }
        }
        if known.len() == before {
            return;
        }
        let Some(folder) = ui
            .source_path
            .clone()
            .map(PathBuf::from)
            .or_else(|| Some(Path::new(ui.workspace_ui.root.as_deref()?).join("unsaved")))
        else {
            return;
        };
        let search = design_search_dirs(ui, &folder, lib_dirs);
        if let Err(err) = autoload_subcircuit_sheets(ui, &search, &mut BTreeSet::new()) {
            ui.report_error(err);
        }
    }
}

/// Where to find the files a design at `path` refers to: the project's
/// library folders, then `lib_dirs`, then the design's own folder, in xschem's
/// order (see [`AssetSearch`]).
pub(super) fn design_search_dirs(
    ui: &LunarSchemUi,
    path: &Path,
    lib_dirs: &[PathBuf],
) -> AssetSearch {
    let start_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut library = ui.session.resolve_project_lib_dirs(start_dir);
    for dir in lib_dirs {
        if !library.contains(dir) {
            library.push(dir.clone());
        }
    }
    for ws_root in ui.session.workspace_folders() {
        let dir = PathBuf::from(ws_root);
        if dir.is_dir() && !library.contains(&dir) {
            library.push(dir);
        }
    }
    AssetSearch::new(Some(start_dir), &library)
}

/// The file a subcircuit sheet called `name` is saved to: the file it was
/// loaded from, or else a new file of that name in the folder of `top_path`,
/// the design being saved. It is never searched for again, because a search
/// that now finds a library's file of that name would save over the library.
pub(super) fn sheet_file_path(
    ui: &LunarSchemUi,
    tab_id: u64,
    top_path: &Path,
    name: &str,
) -> Result<PathBuf, String> {
    if let Some(loaded) = ui.sheet_source(tab_id, name) {
        return Ok(PathBuf::from(loaded));
    }
    let norm = name.trim().replace('\\', "/");
    let clean = norm.trim_start_matches("./");
    let relative = Path::new(clean);
    let plain = !clean.is_empty()
        && relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    let folder = top_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if plain {
        Ok(folder.join(relative))
    } else {
        Err(format!(
            "cannot tell where to save the subcircuit sheet `{name}`"
        ))
    }
}

/// Where a design is saved, and what may be replaced there.
pub(super) struct DesignSave<'a> {
    pub(super) tab_id: u64,
    pub(super) save_id: u64,
    /// The file of the top sheet.
    pub(super) path: &'a Path,
    /// The user just chose `path` in a file dialog, which asks about a file that is there.
    pub(super) picked: bool,
    /// The user agreed to replace files that another program changed.
    pub(super) replace: bool,
}

/// Write a design, each subcircuit sheet to its own file and then the top sheet, and tell `ui`.
/// Nothing is written while another program's changes would be lost: `ui` asks about them first.
/// Stops at the first file that cannot be written.
pub(super) fn save_design(
    ui: &mut LunarSchemUi,
    save: &DesignSave<'_>,
    text: &str,
    sheets: &[SheetFile],
) -> Result<(), String> {
    let &DesignSave {
        tab_id,
        save_id,
        path,
        picked,
        replace,
    } = save;
    let saved = sheet_file_paths(ui, tab_id, path, sheets).and_then(|sheet_paths| {
        let mut changed: Vec<String> = Vec::new();
        let own = !picked && changed_by_another(ui, tab_id, path);
        if own {
            changed.push(shown_name(path));
        }
        let others = sheet_paths.iter();
        changed.extend(
            others
                .filter(|sheet| changed_by_another(ui, tab_id, sheet))
                .map(|sheet| shown_name(sheet)),
        );
        if !changed.is_empty() && !replace {
            let to = picked.then(|| path.to_string_lossy().into_owned());
            ui.ask_to_replace(tab_id, save_id, changed, own, to);
            return Ok(false);
        }
        for (sheet, sheet_path) in sheets.iter().zip(&sheet_paths) {
            write_design_file(ui, tab_id, sheet_path, &sheet.text)?;
        }
        write_design_file(ui, tab_id, path, text)?;
        Ok(true)
    });
    match saved {
        Ok(true) => {
            let chosen = picked.then(|| path.to_string_lossy().into_owned());
            ui.finish_save(tab_id, save_id, chosen);
            refresh_if_inside_workspace(ui, path);
            Ok(())
        }
        Ok(false) => Ok(()),
        Err(err) => {
            ui.abandon_save(tab_id, save_id);
            Err(err)
        }
    }
}

/// Whether the file at `path` is not as `tab_id` last read or wrote it. A file that is gone holds
/// nothing to lose; one that was never read here does.
fn changed_by_another(ui: &LunarSchemUi, tab_id: u64, path: &Path) -> bool {
    let now = FileStamp::of(path);
    now.is_some() && now != ui.known_file(tab_id, &path.to_string_lossy())
}

fn shown_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn write_design_file(
    ui: &mut LunarSchemUi,
    tab_id: u64,
    path: &Path,
    text: &str,
) -> Result<(), String> {
    let before = FileStamp::of(path);
    let now = std::fs::read_to_string(path).ok();
    let text = text_to_write(&shown_name(path), now.as_deref(), text);
    write_output_file(path, text.as_bytes())?;
    let real = lunarschem_files::real_path(path).ok();
    let is_path = |name: &str| {
        Path::new(name) == path
            || (real.is_some() && lunarschem_files::real_path(Path::new(name)).ok() == real)
    };
    let stamps = (before, FileStamp::of(path));
    ui.note_sheet_written(tab_id, &path.to_string_lossy(), text, stamps, is_path);
    Ok(())
}

/// The file of each subcircuit sheet of `tab_id`, a design saved at `top_path`.
fn sheet_file_paths(
    ui: &LunarSchemUi,
    tab_id: u64,
    top_path: &Path,
    sheets: &[SheetFile],
) -> Result<Vec<PathBuf>, String> {
    sheets
        .iter()
        .map(|sheet| {
            let path = sheet_file_path(ui, tab_id, top_path, &sheet.name)?;
            if path == top_path {
                return Err(format!(
                    "the subcircuit sheet `{}` would be saved over the design itself",
                    sheet.name
                ));
            }
            Ok(path)
        })
        .collect()
}
