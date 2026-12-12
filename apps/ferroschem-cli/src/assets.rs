// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared filesystem, symbol/subcircuit autoloading, and bounded I/O helpers
//! for `ferroschem-cli`.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferroschem_engine::{NativeLibraryProvider, Session};
use serde_json::{Value, json};

pub(crate) const MAX_AUTOLOAD_FILES: usize = 4_096;
pub(crate) const MAX_BATCH_INPUT_BYTES: u64 = 4 * 1024 * 1024;
pub(crate) const MAX_ASSET_FILE_BYTES: u64 = 16 * 1024 * 1024;

fn read_bounded_asset_file(path: &Path) -> Result<String, String> {
    let file = fs::File::open(path)
        .map_err(|e| format!("failed to open asset {}: {e}", path.display()))?;
    read_bounded_utf8(file, MAX_ASSET_FILE_BYTES)
}

pub(crate) fn build_search_dirs(input: Option<&Path>, lib_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut search_dirs = Vec::new();
    if let Some(path) = input
        && let Some(parent) = path.parent()
    {
        // `tb.sch` without a folder is in the current one.
        search_dirs.push(if parent.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            parent.to_path_buf()
        });
    }
    search_dirs.extend(lib_dirs.iter().cloned());
    // A PDK may keep the sheets of its cells apart: `<cells>/sym/xschem` and `<cells>/sch/xschem`.
    for dir in lib_dirs {
        if let (Some(tool), Some(sym)) = (dir.file_name(), dir.parent())
            && sym.file_name().is_some_and(|name| name == "sym")
        {
            let sheets = sym.with_file_name("sch").join(tool);
            if sheets.is_dir() {
                search_dirs.push(sheets);
            }
        }
    }
    search_dirs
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

pub(crate) fn find_asset_file(search_dirs: &[PathBuf], rel_ref: &str) -> Option<PathBuf> {
    let norm = rel_ref.trim().replace('\\', "/");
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

    // Pass 1: exact relative path (plus extension variants) across all search directories
    // so `mips_cpu/top.sch` never collides with an unrelated `top.sch` in an earlier dir.
    for dir in search_dirs {
        let exact = dir.join(clean);
        if exact.is_file() {
            return Some(exact);
        }
        for variant in &rel_variants {
            let candidate = dir.join(variant);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // Pass 2: basename fallback across all search directories when no relative path matched.
    for dir in search_dirs {
        let by_base = dir.join(base);
        if by_base.is_file() {
            return Some(by_base);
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

pub(crate) fn autoload_symbol_ref(
    session: &mut Session,
    sym_ref: &str,
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    if sym_ref.is_empty() || loaded_files.len() >= MAX_AUTOLOAD_FILES {
        return Ok(());
    }
    if let Some((script_path, _)) = ferroschem_engine::parse_generator_ref(sym_ref) {
        if !loaded_files.insert(format!("gen:{script_path}")) {
            return Ok(());
        }
        let Some(path) = find_asset_file(search_dirs, &script_path) else {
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
    let Some(path) = find_asset_file(search_dirs, sym_ref) else {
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
    search_dirs: &[PathBuf],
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
        let Some(sym_ref) = item.as_str().map(ferroschem_engine::static_symbol_ref) else {
            continue;
        };
        autoload_symbol_ref(session, sym_ref, search_dirs, loaded_files)?;
    }
    Ok(())
}

pub(crate) fn preload_symbols_from_commands(
    session: &mut Session,
    commands: &[(String, Value)],
    search_dirs: &[PathBuf],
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
    search_dirs: &[PathBuf],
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
        .map(ferroschem_engine::static_symbol_ref)
    {
        let stem = sym
            .strip_suffix(".sym")
            .or_else(|| sym.strip_suffix(".fsym"))
            .unwrap_or(sym);
        candidates.push(format!("{stem}.sch"));
        candidates.push(format!("{stem}.fsch"));
    }

    for candidate in candidates {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        if let Some(path) = find_asset_file(search_dirs, &candidate)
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
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let refs_val = probe
        .document
        .as_schematic()
        .map(|sch| {
            sch.instances
                .iter()
                .map(|i| ferroschem_engine::static_symbol_ref(&i.symbol))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    for sym_ref in refs_val {
        autoload_symbol_ref(target, sym_ref, search_dirs, loaded_files)?;
    }
    Ok(())
}

pub(crate) fn autoload_hierarchy_for_netlist(
    session: &mut Session,
    search_dirs: &[PathBuf],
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
    search_dirs: &[PathBuf],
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
            .map(ferroschem_engine::static_symbol_ref)
        {
            let stem = sym
                .strip_suffix(".sym")
                .or_else(|| sym.strip_suffix(".fsym"))
                .or_else(|| sym.strip_suffix(".sch"))
                .or_else(|| sym.strip_suffix(".fsch"))
                .unwrap_or(sym);
            candidates.push(format!("{stem}.sch"));
            candidates.push(format!("{stem}.fsch"));
        }
        for candidate in candidates {
            if let Some(path) = find_asset_file(search_dirs, &candidate)
                && loaded_files.insert(format!("sch:{candidate}"))
                && let Ok(text) = read_bounded_asset_file(&path)
            {
                pending.push((candidate, text));
                break;
            }
        }
    }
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
    match session.discover_and_load_project_files(start_dir, rc_override, toml_override, no_rcfile)
    {
        Err(error) if rc_override.is_none() && toml_override.is_none() => {
            eprintln!("warning: the project's start-up file was not used: {error}");
            Ok(())
        }
        other => other.map_err(|e| e.to_string()),
    }
}

pub(crate) fn open_session_from_file(
    input: &Path,
    lib_dirs: &[PathBuf],
    descend_path: &[String],
) -> Result<(Session, Vec<PathBuf>, BTreeSet<String>), String> {
    open_session_from_file_with_project(input, lib_dirs, descend_path, None, None, false)
}

pub(crate) fn open_session_from_file_with_project(
    input: &Path,
    lib_dirs: &[PathBuf],
    descend_path: &[String],
    rc_override: Option<&Path>,
    toml_override: Option<&Path>,
    no_rcfile: bool,
) -> Result<(Session, Vec<PathBuf>, BTreeSet<String>), String> {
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

    session.set_library_provider(Some(Arc::new(NativeLibraryProvider::discover(
        &effective_lib_dirs,
    ))));

    let search_dirs = build_search_dirs(Some(input), &effective_lib_dirs);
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
    ferroschem_files::write_file(path, bytes)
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
