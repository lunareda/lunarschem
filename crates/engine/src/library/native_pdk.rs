// SPDX-License-Identifier: GPL-3.0-or-later
//! Native filesystem open-source PDK and `xschem_library` discovery with lazy
//! metadata indexing (`#[cfg(not(target_arch = "wasm32"))]`).

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use lunarschem_core::{Document, Symbol};
use lunarschem_format::parse_document;

use super::catalog::{
    CatalogEntry, LibraryInfo, LibraryKind, LibraryProvider, PdkEnvironment, symbol_display_name,
};

const MAX_SCAN_DEPTH: usize = 6;
const MAX_INDEXED_SYMBOLS: usize = 10_000;
const MAX_SYM_BYTES: u64 = 2 * 1024 * 1024;
const MAX_HEADER_PROBE_BYTES: u64 = 16 * 1024;

/// Filesystem-backed [`LibraryProvider`] scanning `$PDK_ROOT`, `$XSCHEM_LIBRARY_PATH`,
/// and explicit `--lib` directories lazily without eagerly parsing symbol graphics.
#[derive(Debug, Default)]
pub struct NativeLibraryProvider {
    libraries: Vec<LibraryInfo>,
    entries: Vec<CatalogEntry>,
    entry_paths: BTreeMap<String, PathBuf>,
    script_paths: BTreeMap<String, PathBuf>,
    pdk_env: PdkEnvironment,
}

impl NativeLibraryProvider {
    /// Discover open-source PDKs (`$PDK_ROOT`), `$XSCHEM_LIBRARY_PATH`, and `extra_dirs`.
    #[must_use]
    pub fn discover(extra_dirs: &[PathBuf]) -> Self {
        Self::discover_for(extra_dirs, None)
    }

    /// [`Self::discover`] for a project that names its own `pdk`: its symbols and models come
    /// before those of the PDK that `$PDK` names.
    #[must_use]
    pub fn discover_for(extra_dirs: &[PathBuf], pdk: Option<&str>) -> Self {
        let pdk_root =
            lunarschem_toolpaths::resolve(lunarschem_toolpaths::Tool::PdkRoot).map(|r| r.path);
        let xschem_path = env::var("XSCHEM_LIBRARY_PATH").ok();
        let active = pdk.map(str::to_owned).or_else(|| env::var("PDK").ok());
        Self::discover_with_env(
            pdk_root.as_deref(),
            xschem_path.as_deref(),
            extra_dirs,
            active.as_deref(),
        )
    }

    /// Mark the libraries in `folder`, the project's own, as part of the project.
    #[must_use]
    pub fn with_project(mut self, folder: &Path) -> Self {
        let folder = lunarschem_files::real_path(folder).unwrap_or_else(|_| folder.to_path_buf());
        let inside = |path: &Path| {
            lunarschem_files::real_path(path).is_ok_and(|path| path.starts_with(&folder))
        };
        let user = |kind: LibraryKind| kind == LibraryKind::User;
        let mut own = BTreeSet::new();
        for library in self.libraries.iter_mut().filter(|l| user(l.kind)) {
            if library
                .root_path
                .as_deref()
                .is_some_and(|p| inside(Path::new(p)))
            {
                library.kind = LibraryKind::Project;
                own.insert(library.name.clone());
            }
        }
        for entry in self.entries.iter_mut().filter(|e| user(e.library_kind)) {
            let path = self.entry_paths.get(&entry.id);
            if own.contains(&entry.library) && path.is_some_and(|path| inside(path)) {
                entry.library_kind = LibraryKind::Project;
            }
        }
        self
    }

    /// Deterministic discovery entry point accepting explicit environment values for testing.
    #[must_use]
    pub fn discover_with_env(
        pdk_root: Option<&Path>,
        xschem_lib_path: Option<&str>,
        extra_dirs: &[PathBuf],
        active: Option<&str>,
    ) -> Self {
        let mut provider = Self::default();
        let mut seen_roots = BTreeSet::new();
        let mut scan_roots: Vec<(String, LibraryKind, PathBuf, Vec<String>)> = Vec::new();

        if let Some(root) = pdk_root.filter(|p| p.is_dir()) {
            provider
                .pdk_env
                .vars
                .insert("PDK_ROOT".to_owned(), root.to_string_lossy().into_owned());
            collect_pdk_root_libs(root, None, active, &mut provider.pdk_env, &mut scan_roots);
        }

        if let Some(raw_paths) = xschem_lib_path {
            for dir in env::split_paths(raw_paths) {
                if dir.is_dir() {
                    let lib_name = dir_label(&dir, "xschem_library");
                    scan_roots.push((lib_name, LibraryKind::User, dir, Vec::new()));
                }
            }
        }

        for dir in extra_dirs {
            // A folder of PDKs, such as the pack LunarSchem downloads, stands in for a `$PDK_ROOT`
            // that is not set, and adds the PDKs that a set one does not hold: sheets name their
            // models by it.
            let own = provider.pdk_env.vars.get("PDK_ROOT").cloned();
            let missing: Vec<String> = pdk_names(dir)
                .into_iter()
                .filter(|name| {
                    own.as_ref()
                        .is_none_or(|r| !Path::new(r).join(name).is_dir())
                })
                .collect();
            if !missing.is_empty() {
                let root = dir.to_string_lossy().into_owned();
                if own.is_none() {
                    provider.pdk_env.vars.insert("PDK_ROOT".to_owned(), root);
                } else {
                    for name in &missing {
                        let known = &mut provider.pdk_env.other_roots;
                        known.entry(name.clone()).or_insert_with(|| root.clone());
                    }
                }
                collect_pdk_root_libs(
                    dir,
                    Some(&missing),
                    active,
                    &mut provider.pdk_env,
                    &mut scan_roots,
                );
            } else if dir.is_dir() {
                let lib_name = dir_label(dir, "user_library");
                scan_roots.push((lib_name, LibraryKind::User, dir.clone(), Vec::new()));
            }
        }

        for (lib_name, kind, root_dir, model_dirs) in scan_roots {
            if provider.entries.len() >= MAX_INDEXED_SYMBOLS {
                break;
            }
            let canonical =
                lunarschem_files::real_path(&root_dir).unwrap_or_else(|_| root_dir.clone());
            if !seen_roots.insert(canonical) {
                continue;
            }
            let before = provider.entries.len();
            scan_library_dir(
                &root_dir,
                &root_dir,
                &lib_name,
                kind,
                0,
                &mut BTreeSet::new(),
                &mut provider.entries,
                &mut provider.entry_paths,
                &mut provider.script_paths,
            );
            let added = provider.entries.len().saturating_sub(before);
            provider.libraries.push(LibraryInfo {
                name: lib_name,
                kind,
                root_path: Some(root_dir.to_string_lossy().into_owned()),
                symbol_count: added,
                model_dirs,
            });
        }

        provider
    }
}

impl LibraryProvider for NativeLibraryProvider {
    fn libraries(&self) -> &[LibraryInfo] {
        &self.libraries
    }

    fn entries(&self) -> &[CatalogEntry] {
        &self.entries
    }

    fn load_symbol(&self, symbol_ref: &str) -> Result<Option<(String, Symbol)>, String> {
        let Some((canonical_key, path)) = resolve_entry_path(&self.entry_paths, symbol_ref) else {
            return Ok(None);
        };
        let text = read_bounded_utf8(&path, MAX_SYM_BYTES)?;
        let doc = parse_document(&text)
            .map_err(|e| format!("failed to parse symbol `{}`: {e}", path.display()))?;
        let sym = match doc {
            Document::Symbol(sym) => sym,
            Document::Schematic(_) => {
                return Err(format!(
                    "file `{}` is a schematic, expected a symbol",
                    path.display()
                ));
            }
        };
        Ok(Some((canonical_key, sym)))
    }

    fn load_script(&self, script_ref: &str) -> Result<Option<(String, String)>, String> {
        let Some((canonical_key, path)) = resolve_script_path(&self.script_paths, script_ref)
        else {
            return Ok(None);
        };
        let text = read_bounded_utf8(&path, MAX_SYM_BYTES)?;
        Ok(Some((canonical_key, text)))
    }

    fn pdk_environment(&self) -> PdkEnvironment {
        self.pdk_env.clone()
    }
}

/// The folders in `dir` that are laid out as an open-source PDK.
fn pdk_names(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|e| e.path().join("libs.tech").join("xschem").is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// Add the PDKs in `pdk_root`, or only those named in `only`.
fn collect_pdk_root_libs(
    pdk_root: &Path,
    only: Option<&[String]>,
    active: Option<&str>,
    env_out: &mut PdkEnvironment,
    roots_out: &mut Vec<(String, LibraryKind, PathBuf, Vec<String>)>,
) {
    let Ok(read_dir) = fs::read_dir(pdk_root) else {
        return;
    };
    let mut subdirs: Vec<PathBuf> = read_dir
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    // The PDK in use comes first: its models and its ngspice start-up file are the ones meant.
    let active = active.map(std::ffi::OsStr::new);
    subdirs.sort_by_key(|dir| (active.is_none() || dir.file_name() != active, dir.clone()));

    for pdk_dir in subdirs {
        let Some(pdk_name) = pdk_dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if only.is_some_and(|names| !names.iter().any(|n| n == pdk_name)) {
            continue;
        }
        let mut model_dirs = Vec::new();
        let ngspice_dir = pdk_dir.join("libs.tech").join("ngspice");
        if ngspice_dir.is_dir() {
            let ng_str = ngspice_dir.to_string_lossy().into_owned();
            model_dirs.push(ng_str.clone());
            env_out.model_dirs.push(ng_str.clone());

            let own = model_vars(pdk_name, &pdk_dir, &ngspice_dir);
            for (key, value) in &own {
                env_out
                    .vars
                    .entry(key.clone())
                    .or_insert_with(|| value.clone());
            }
            env_out.by_pdk.insert(pdk_name.to_owned(), own);
        }

        let xschem_dir = pdk_dir.join("libs.tech").join("xschem");
        if xschem_dir.is_dir() {
            roots_out.push((
                pdk_name.to_owned(),
                LibraryKind::Pdk,
                xschem_dir,
                model_dirs,
            ));
        }
    }
}

/// The variables by which the symbols of the PDK `name` find its models.
fn model_vars(name: &str, pdk_dir: &Path, ngspice_dir: &Path) -> BTreeMap<String, String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let mut vars = BTreeMap::new();
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("sky130") {
        vars.insert("SKYWATER_MODELS".to_owned(), text(ngspice_dir));
        let stdcells = pdk_dir
            .join("libs.ref")
            .join("sky130_fd_sc_hd")
            .join("spice");
        if stdcells.is_dir() {
            vars.insert("SKYWATER_STDCELLS".to_owned(), text(&stdcells));
        }
    } else if lower.starts_with("gf180mcu") {
        vars.insert("GF180MCU_MODELS".to_owned(), text(ngspice_dir));
    } else if lower.contains("sg13g2") {
        let own = ngspice_dir.join("models");
        let models = if own.is_dir() { &own } else { ngspice_dir };
        vars.insert("IHP_MODELS".to_owned(), text(models));
    }
    vars
}

#[allow(clippy::too_many_arguments)]
fn scan_library_dir(
    root: &Path,
    dir: &Path,
    lib_name: &str,
    kind: LibraryKind,
    depth: usize,
    visited_dirs: &mut BTreeSet<PathBuf>,
    entries: &mut Vec<CatalogEntry>,
    entry_paths: &mut BTreeMap<String, PathBuf>,
    script_paths: &mut BTreeMap<String, PathBuf>,
) {
    if depth > MAX_SCAN_DEPTH || entries.len() >= MAX_INDEXED_SYMBOLS {
        return;
    }
    let canonical = lunarschem_files::real_path(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited_dirs.insert(canonical) {
        return;
    }

    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = read_dir.filter_map(Result::ok).map(|e| e.path()).collect();
    children.sort();

    for path in children {
        if entries.len() >= MAX_INDEXED_SYMBOLS {
            break;
        }
        let Some(name_str) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name_str.starts_with('.') || matches!(name_str, "target" | "node_modules") {
            continue;
        }

        if path.is_dir() {
            scan_library_dir(
                root,
                &path,
                lib_name,
                kind,
                depth + 1,
                visited_dirs,
                entries,
                entry_paths,
                script_paths,
            );
            continue;
        }

        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        if ext.as_deref() == Some("tcl") {
            if let Ok(meta) = fs::metadata(&path)
                && meta.len() <= MAX_SYM_BYTES
                && let Ok(rel) = path.strip_prefix(root)
            {
                let rel_key = rel.to_string_lossy().replace('\\', "/");
                script_paths.entry(rel_key).or_insert(path);
            }
            continue;
        }
        if !matches!(ext.as_deref(), Some("sym" | "lsym" | "fsym")) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_SYM_BYTES {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel_key = rel.to_string_lossy().replace('\\', "/");
        if entry_paths.contains_key(&rel_key) {
            continue;
        }

        let category = rel_key
            .split_once('/')
            .map_or_else(|| "general".to_owned(), |(first, _)| first.to_owned());
        let (device_type, description) = probe_symbol_metadata(&path);
        let name = symbol_display_name(&rel_key);
        let mut keywords = vec![category.clone()];
        if let Some(dt) = &device_type {
            keywords.push(dt.clone());
        }

        entry_paths.insert(rel_key.clone(), path);
        entries.push(CatalogEntry {
            id: rel_key,
            name,
            library: lib_name.to_owned(),
            library_kind: kind,
            category,
            device_type,
            description,
            keywords,
            pin_count: None,
        });
    }
}

fn probe_symbol_metadata(path: &Path) -> (Option<String>, String) {
    let Ok(header) = read_bounded_utf8(path, MAX_HEADER_PROBE_BYTES) else {
        return (None, String::new());
    };
    let mut device_type = None;
    let mut description = String::new();

    for line in header.lines() {
        let trimmed = line.trim();
        if device_type.is_none() {
            if let Some(rest) = trimmed.strip_prefix("type=") {
                device_type = Some(rest.trim_matches('"').to_owned());
            } else if let Some(rest) = trimmed.strip_prefix("K {type=") {
                device_type = Some(rest.trim_end_matches('}').trim_matches('"').to_owned());
            } else if let Some(rest) = trimmed.strip_prefix("(prop \"type\" \"")
                && let Some(val) = rest.strip_suffix("\")")
            {
                device_type = Some(val.to_owned());
            }
        }
        if description.is_empty()
            && let Some(rest) = trimmed.strip_prefix("(prop \"description\" \"")
            && let Some(val) = rest.strip_suffix("\")")
        {
            description = val.to_owned();
        }
        if device_type.is_some() && !description.is_empty() {
            break;
        }
    }
    (device_type, description)
}

fn resolve_entry_path(map: &BTreeMap<String, PathBuf>, raw_ref: &str) -> Option<(String, PathBuf)> {
    let norm = raw_ref.trim().replace('\\', "/");
    let clean = norm.strip_prefix("./").unwrap_or(&norm);
    if clean.is_empty() {
        return None;
    }

    if let Some(path) = map.get(clean) {
        return Some((clean.to_owned(), path.clone()));
    }
    for candidate in ext_variants(clean) {
        if let Some(path) = map.get(&candidate) {
            return Some((candidate, path.clone()));
        }
    }

    let target_base = clean.rsplit('/').next().unwrap_or(clean);
    let target_variants = ext_variants(target_base);
    for (key, path) in map {
        let key_base = key.rsplit('/').next().unwrap_or(key);
        if key_base == target_base || target_variants.iter().any(|v| v == key_base) {
            return Some((key.clone(), path.clone()));
        }
    }
    None
}

fn resolve_script_path(
    map: &BTreeMap<String, PathBuf>,
    raw_ref: &str,
) -> Option<(String, PathBuf)> {
    let norm = raw_ref.trim().replace('\\', "/");
    let clean = norm.strip_prefix("./").unwrap_or(&norm);
    if clean.is_empty() {
        return None;
    }
    if let Some(path) = map.get(clean) {
        return Some((clean.to_owned(), path.clone()));
    }
    let target_base = clean.rsplit('/').next().unwrap_or(clean);
    for (key, path) in map {
        let key_base = key.rsplit('/').next().unwrap_or(key);
        if key_base == target_base {
            return Some((key.clone(), path.clone()));
        }
    }
    None
}

fn ext_variants(path: &str) -> Vec<String> {
    const ENDINGS: [&str; 3] = [".sym", ".lsym", ".fsym"];
    let own = ENDINGS.iter().find(|e| path.ends_with(*e));
    let stem = own.and_then(|e| path.strip_suffix(e)).unwrap_or(path);
    ENDINGS
        .iter()
        .filter(|e| Some(*e) != own)
        .map(|e| format!("{stem}{e}"))
        .collect()
}

fn read_bounded_utf8(path: &Path, max_bytes: u64) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if (buf.len() as u64) > max_bytes {
        return Err(format!(
            "file {} exceeds {} byte limit",
            path.display(),
            max_bytes
        ));
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn dir_label(dir: &Path, fallback: &str) -> String {
    dir.file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

#[cfg(test)]
mod tests;
