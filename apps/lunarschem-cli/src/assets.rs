// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared filesystem, symbol/subcircuit autoloading, and bounded I/O helpers
//! for `lunarschem-cli`.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lunarschem_engine::{NativeLibraryProvider, Session};
use lunarschem_files::AssetSearch;
use serde_json::{Value, json};

pub(crate) const MAX_AUTOLOAD_FILES: usize = 4_096;
pub(crate) const MAX_BATCH_INPUT_BYTES: u64 = 4 * 1024 * 1024;
pub(crate) const MAX_ASSET_FILE_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) fn read_bounded_asset_file(path: &Path) -> Result<String, String> {
    let file = fs::File::open(path)
        .map_err(|e| format!("failed to open asset {}: {e}", path.display()))?;
    read_bounded_utf8(file, MAX_ASSET_FILE_BYTES)
}

/// Where to find the files the design at `input` names: the library folders,
/// then the design's own folder, in xschem's order (see [`AssetSearch`]).
pub(crate) fn build_search_dirs(input: Option<&Path>, lib_dirs: &[PathBuf]) -> AssetSearch {
    AssetSearch::new(input.and_then(Path::parent), lib_dirs)
}

pub(crate) fn autoload_symbol_ref(
    session: &mut Session,
    sym_ref: &str,
    search_dirs: &AssetSearch,
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    if sym_ref.is_empty() || loaded_files.len() >= MAX_AUTOLOAD_FILES {
        return Ok(());
    }
    if let Some((script_path, _)) = lunarschem_engine::parse_generator_ref(sym_ref) {
        if !loaded_files.insert(format!("gen:{script_path}")) {
            return Ok(());
        }
        let Some(path) = search_dirs.find(&script_path) else {
            return Ok(());
        };
        let Ok(text) = read_bounded_asset_file(&path) else {
            return Ok(());
        };
        session
            .execute(
                "lib.register_generator",
                &json!({ "name": script_path, "text": text }),
            )
            .map_err(|e| format!("failed to register generator `{}`: {e}", path.display()))?;
        return Ok(());
    }
    if !loaded_files.insert(format!("sym:{sym_ref}")) {
        return Ok(());
    }
    // A sheet placed as a symbol takes its pin order from the symbol next to it.
    if let Some(stem) = sym_ref.strip_suffix(".sch") {
        autoload_symbol_ref(session, &format!("{stem}.sym"), search_dirs, loaded_files)?;
    }
    let Some(path) = search_dirs.find_unless_builtin(sym_ref, lunarschem_engine::is_builtin_path)
    else {
        return Ok(());
    };
    let Ok(text) = read_bounded_asset_file(&path) else {
        return Ok(());
    };
    session
        .execute(
            "lib.register_symbol",
            &json!({ "name": sym_ref, "text": text }),
        )
        .map_err(|e| format!("failed to register symbol `{}`: {e}", path.display()))?;
    Ok(())
}

pub(crate) fn autoload_referenced_symbols(
    session: &mut Session,
    search_dirs: &AssetSearch,
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let refs_val = session
        .execute("doc.referenced_symbols", &Value::Null)
        .map_err(|e| e.to_string())?;
    let Some(list) = refs_val.as_array() else {
        return Ok(());
    };

    for item in list {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        let Some(sym_ref) = item.as_str().map(lunarschem_engine::static_symbol_ref) else {
            continue;
        };
        autoload_symbol_ref(session, sym_ref, search_dirs, loaded_files)?;
    }
    Ok(())
}

pub(crate) fn preload_symbols_from_commands(
    session: &mut Session,
    commands: &[(String, Value)],
    search_dirs: &AssetSearch,
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    for (cmd_id, params) in commands {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        if cmd_id == "sch.instance.place"
            && let Some(sym_ref) = params.get("symbol").and_then(Value::as_str)
        {
            autoload_symbol_ref(session, sym_ref, search_dirs, loaded_files)?;
        } else if cmd_id == "edit.batch"
            && let Some(steps) = params.get("commands").and_then(Value::as_array)
        {
            for step in steps {
                if loaded_files.len() >= MAX_AUTOLOAD_FILES {
                    break;
                }
                if step.get("id").and_then(Value::as_str) == Some("sch.instance.place")
                    && let Some(sym_ref) = step
                        .get("params")
                        .and_then(|p| p.get("symbol"))
                        .and_then(Value::as_str)
                {
                    autoload_symbol_ref(session, sym_ref, search_dirs, loaded_files)?;
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn autoload_subcircuit_for_instance(
    session: &mut Session,
    search_dirs: &AssetSearch,
    inst_name: &str,
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let insts_val = session
        .execute("doc.instances", &Value::Null)
        .map_err(|e| e.to_string())?;
    let Some(insts) = insts_val.as_array() else {
        return Ok(());
    };
    let Some(entry) = insts
        .iter()
        .find(|e| e.get("name").and_then(Value::as_str) == Some(inst_name))
    else {
        return Err(format!("instance `{inst_name}` not found in active sheet"));
    };

    let mut candidates = Vec::new();
    if let Some(explicit) = entry.get("schematic").and_then(Value::as_str) {
        candidates.push(explicit.to_owned());
    }
    if let Some(sym) = entry
        .get("symbol")
        .and_then(Value::as_str)
        .map(lunarschem_engine::static_symbol_ref)
    {
        let stem = sym
            .strip_suffix(".sym")
            .or_else(|| sym.strip_suffix(".lsym"))
            .or_else(|| sym.strip_suffix(".fsym"))
            .unwrap_or(sym);
        candidates.push(format!("{stem}.sch"));
        candidates.push(format!("{stem}.lsch"));
        candidates.push(format!("{stem}.fsch"));
    }

    for candidate in candidates {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        if let Some(path) =
            search_dirs.find_unless_builtin(&candidate, lunarschem_engine::is_builtin_path)
            && loaded_files.insert(format!("sch:{candidate}"))
            && let Ok(text) = read_bounded_asset_file(&path)
        {
            session
                .execute(
                    "lib.register_schematic",
                    &json!({ "name": candidate, "text": text }),
                )
                .map_err(|e| format!("failed to register subcircuit `{}`: {e}", path.display()))?;
            break;
        }
    }
    Ok(())
}

fn autoload_symbols_for_sheet(
    target: &mut Session,
    probe: &Session,
    search_dirs: &AssetSearch,
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let refs_val = probe
        .document
        .as_schematic()
        .map(|sch| {
            sch.instances
                .iter()
                .map(|i| lunarschem_engine::static_symbol_ref(&i.symbol))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    for sym_ref in refs_val {
        autoload_symbol_ref(target, sym_ref, search_dirs, loaded_files)?;
    }
    Ok(())
}

/// Load the sheets below the open one before a command that works with the whole circuit.
pub(crate) fn autoload_for_command(
    session: &mut Session,
    command_id: &str,
    params: &Value,
    search_dirs: &AssetSearch,
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let flat = params.get("hierarchical").and_then(Value::as_bool) == Some(false);
    if flat
        || search_dirs.is_empty()
        || !lunarschem_engine::needs_sheets_below(command_id)
        || session.document.as_schematic().is_none()
    {
        return Ok(());
    }
    let loaded = autoload_hierarchy_for_netlist(session, search_dirs, loaded_files);
    // A script may have nothing to do with a sheet that cannot be read.
    if command_id == "script.eval" {
        return Ok(());
    }
    loaded
}

pub(crate) fn autoload_hierarchy_for_netlist(
    session: &mut Session,
    search_dirs: &AssetSearch,
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let mut pending_sheets: Vec<(String, String)> = Vec::new();
    let initial_insts = session
        .execute("doc.instances", &Value::Null)
        .map_err(|e| e.to_string())?;
    queue_subcircuit_candidates(
        &initial_insts,
        search_dirs,
        loaded_files,
        &mut pending_sheets,
    );

    let mut cursor = 0;
    while let Some((sch_ref, sch_text)) = pending_sheets.get(cursor).cloned() {
        cursor += 1;
        session
            .execute(
                "lib.register_schematic",
                &json!({ "name": sch_ref, "text": sch_text }),
            )
            .map_err(|e| format!("failed to register subcircuit `{sch_ref}`: {e}"))?;

        let mut probe = Session::new();
        if probe
            .execute("doc.load", &json!({ "name": sch_ref, "text": sch_text }))
            .is_ok()
        {
            autoload_symbols_for_sheet(session, &probe, search_dirs, loaded_files)?;
            if let Ok(sub_insts) = probe.execute("doc.instances", &Value::Null) {
                queue_subcircuit_candidates(
                    &sub_insts,
                    search_dirs,
                    loaded_files,
                    &mut pending_sheets,
                );
            }
        }
    }
    Ok(())
}

fn queue_subcircuit_candidates(
    insts_val: &Value,
    search_dirs: &AssetSearch,
    loaded_files: &mut BTreeSet<String>,
    pending: &mut Vec<(String, String)>,
) {
    let Some(insts) = insts_val.as_array() else {
        return;
    };
    for entry in insts {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        let mut candidates = Vec::new();
        if let Some(explicit) = entry.get("schematic").and_then(Value::as_str) {
            candidates.push(explicit.to_owned());
        }
        if let Some(sym) = entry
            .get("symbol")
            .and_then(Value::as_str)
            .map(lunarschem_engine::static_symbol_ref)
        {
            let stem = sym
                .strip_suffix(".sym")
                .or_else(|| sym.strip_suffix(".lsym"))
                .or_else(|| sym.strip_suffix(".fsym"))
                .or_else(|| sym.strip_suffix(".sch"))
                .or_else(|| sym.strip_suffix(".lsch"))
                .or_else(|| sym.strip_suffix(".fsch"))
                .unwrap_or(sym);
            candidates.push(format!("{stem}.sch"));
            candidates.push(format!("{stem}.lsch"));
            candidates.push(format!("{stem}.fsch"));
        }
        for candidate in candidates {
            if let Some(path) =
                search_dirs.find_unless_builtin(&candidate, lunarschem_engine::is_builtin_path)
                && loaded_files.insert(format!("sch:{candidate}"))
                && let Ok(text) = read_bounded_asset_file(&path)
            {
                pending.push((candidate, text));
                break;
            }
        }
    }
}

/// Give `session` the libraries in `dirs` and the PDKs of this computer, that of its project first and the
/// packs that the desktop app downloaded last.
pub(crate) fn use_libraries(session: &mut Session, dirs: &[PathBuf]) {
    // Without its symbols a netlist has holes in it, and a typing mistake would be all it takes.
    for dir in dirs.iter().filter(|dir| !dir.is_dir()) {
        eprintln!("warning: library folder {} does not exist", dir.display());
    }
    let pdk = session.project_config().pdk.name.clone();
    let mut all = dirs.to_vec();
    all.extend(lunarschem_engine::downloaded_pdk_packs());
    let mut found = NativeLibraryProvider::discover_for(&all, pdk.as_deref());
    if let Some(workspace) = session.workspace() {
        found = found.with_project(Path::new(&workspace.root));
    }
    session.set_library_provider(Some(Arc::new(found)));
}

/// Load the start-up files of a project. A file that the user named must load. One that was only
/// found next to the design must not keep the design from opening.
pub(crate) fn load_project_files(
    session: &mut Session,
    start_dir: &Path,
    rc_override: Option<&Path>,
    toml_override: Option<&Path>,
    no_rcfile: bool,
) -> Result<(), String> {
    // `--workspace` names the workspace to use, whatever folder the input is in.
    if let Some(dir) = crate::workspace::globals::workspace_dir()
        && rc_override.is_none()
        && toml_override.is_none()
    {
        session.open_workspace(dir).map_err(|e| e.to_string())?;
        session.trust_workspace_tools(true);
        return Ok(());
    }
    let result = match session.discover_and_load_project_files(
        start_dir,
        rc_override,
        toml_override,
        no_rcfile,
    ) {
        Err(error) if rc_override.is_none() && toml_override.is_none() => {
            eprintln!("warning: the project's start-up file was not used: {error}");
            Ok(())
        }
        other => other.map_err(|e| e.to_string()),
    };
    // The command line runs in the user's own folder, so the workspace's tool paths are
    // trusted, as a build tool trusts its build file.
    session.trust_workspace_tools(true);
    result
}

pub(crate) fn open_session_from_file(
    input: &Path,
    lib_dirs: &[PathBuf],
    descend_path: &[String],
) -> Result<(Session, AssetSearch, BTreeSet<String>), String> {
    open_session_from_file_with_project(input, lib_dirs, descend_path, None, None, false)
}

pub(crate) fn open_session_from_file_with_project(
    input: &Path,
    lib_dirs: &[PathBuf],
    descend_path: &[String],
    rc_override: Option<&Path>,
    toml_override: Option<&Path>,
    no_rcfile: bool,
) -> Result<(Session, AssetSearch, BTreeSet<String>), String> {
    let text = read_bounded_asset_file(input)
        .map_err(|e| format!("failed to read {}: {e}", input.display()))?;
    let doc_name = input
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("design");

    let mut session = Session::new();
    session
        .execute("doc.load", &json!({ "text": text, "name": doc_name }))
        .map_err(|e| e.to_string())?;

    let start_dir = input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    load_project_files(
        &mut session,
        start_dir,
        rc_override,
        toml_override,
        no_rcfile,
    )?;

    let mut effective_lib_dirs = lib_dirs.to_vec();
    for dir in session.resolve_project_lib_dirs(start_dir) {
        if !effective_lib_dirs.iter().any(|existing| existing == &dir) {
            effective_lib_dirs.push(dir);
        }
    }

    use_libraries(&mut session, &effective_lib_dirs);

    let search_dirs = build_search_dirs(Some(input), &effective_lib_dirs);
    session.set_include_dirs(
        search_dirs
            .dirs()
            .into_iter()
            .map(Path::to_path_buf)
            .collect(),
    );
    let mut loaded_files = BTreeSet::new();
    autoload_referenced_symbols(&mut session, &search_dirs, &mut loaded_files)?;

    for inst_name in descend_path {
        autoload_subcircuit_for_instance(&mut session, &search_dirs, inst_name, &mut loaded_files)?;
        session
            .execute("hier.descend", &json!({ "instance": inst_name }))
            .map_err(|e| e.to_string())?;
        autoload_referenced_symbols(&mut session, &search_dirs, &mut loaded_files)?;
    }

    Ok((session, search_dirs, loaded_files))
}

pub(crate) fn write_file_with_dirs(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
    }
    // Through a temporary file, so that a failed write never leaves half a design.
    lunarschem_files::write_file(path, bytes)
        .map_err(|e| format!("failed to write {}: {e}", path.display()))
}

pub(crate) fn infer_doc_format(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if ext.eq_ignore_ascii_case("sch") || ext.eq_ignore_ascii_case("sym") {
        "xschem"
    } else {
        "native"
    }
}

pub(crate) fn infer_render_format(path: &Path) -> &'static str {
    let is_png = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    if is_png { "png" } else { "svg" }
}

pub(crate) fn read_bounded_utf8<R: Read>(reader: R, max_bytes: u64) -> Result<String, String> {
    let mut buf = Vec::new();
    let limit = max_bytes.saturating_add(1);
    reader
        .take(limit)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read input: {e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "input exceeds maximum allowed size ({max_bytes} bytes)"
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("input is not valid UTF-8: {e}"))
}
