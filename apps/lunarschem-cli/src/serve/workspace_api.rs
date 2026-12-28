// SPDX-License-Identifier: GPL-3.0-or-later
//! `/v1/workspace/<op>`: what the browser asks of the served folder. Paths are full paths inside
//! the folder, written with `/`; anything outside it is refused.

use std::collections::BTreeMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use lunarschem_engine::{base64, text_to_write};
use lunarschem_files::write_file;
use lunarschem_script::folder::{self, resolve_inside_root};
use lunarschem_script::{LoadedWorkspace, NativeVfs, load_workspace, normalize_dir};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ServeState, design, libraries};

/// Settings files read for the workspace, in its folder and those of its members and parents.
const SETTINGS_FILES: [&str; 9] = [
    "lunarschem.toml",
    "lunarschem.yaml",
    "lunarschem.yml",
    "ferroschem.toml",
    "lunarschem.local.toml",
    "lunarschem.local.yaml",
    "lunarschem.local.yml",
    "ferroschem.local.toml",
    "xschemrc",
];
const MAX_SETTINGS_FILES: usize = 128;
/// Largest file sent to the browser, as large as the layouts it opens.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

pub(super) fn answer(state: &ServeState, op: &str, body: &[u8]) -> Result<Value, String> {
    let root = state.root.as_path();
    match op {
        "hello" => Ok(json!({ "version": env!("CARGO_PKG_VERSION") })),
        "open" => open(root),
        "library" => {
            let asked: Library = parse(body)?;
            Ok(libraries::read(state, asked.workspace_only))
        }
        "look" => {
            let asked: Look = parse(body)?;
            let stamps: BTreeMap<String, Option<String>> = asked
                .paths
                .into_iter()
                .map(|path| {
                    let now = inside(root, &path)
                        .and_then(|p| read_bytes(&p))
                        .map(|bytes| stamp(&bytes));
                    (path, now.ok())
                })
                .collect();
            Ok(with(list(root), "stamps", json!(stamps)))
        }
        "design" => {
            let asked: One = parse(body)?;
            design::read(state, &inside(root, &asked.path)?)
        }
        "file" => {
            let asked: One = parse(body)?;
            file(&inside(root, &asked.path)?)
        }
        "sources" => sources(root, &parse(body)?),
        "write" => write(state, parse(body)?),
        "mkdir" => {
            let asked: One = parse(body)?;
            let _writing = state.writing.lock();
            folder::create_dir(root, &asked.path)?;
            Ok(list(root))
        }
        "rename" => {
            let asked: Two = parse(body)?;
            let _writing = state.writing.lock();
            let (from, to) = folder::rename_entry(root, &asked.from, &asked.to)?;
            let names = json!({ "from": shown(&from), "to": shown(&to) });
            Ok(with(list(root), "renamed", names))
        }
        "duplicate" => {
            let asked: Two = parse(body)?;
            let _writing = state.writing.lock();
            folder::duplicate_file(root, &asked.from, &asked.to)?;
            Ok(list(root))
        }
        "delete" => {
            let asked: Delete = parse(body)?;
            let _writing = state.writing.lock();
            folder::delete_entry(root, &asked.path, asked.is_dir)?;
            Ok(list(root))
        }
        "setting" => {
            let asked: Setting = parse(body)?;
            let _writing = state.writing.lock();
            let value = asked
                .value
                .as_deref()
                .map(lunarschem_script::edit::parse_value);
            let root_text = root.to_string_lossy();
            let file = folder::write_setting(&root_text, &asked.key, value.as_ref(), asked.local)?;
            Ok(with(open(root)?, "file", json!(file)))
        }
        "search" => {
            let asked: Search = parse(body)?;
            let texts: Vec<(String, String)> = folder::searched_files(root)
                .into_iter()
                .filter_map(|rel| Some((rel.clone(), folder::read_searched(&root.join(rel))?)))
                .collect();
            let texts = texts
                .iter()
                .map(|(rel, text)| (rel.as_str(), text.as_str()));
            serde_json::to_value(folder::search_texts(&asked.query, texts))
                .map_err(|e| e.to_string())
        }
        _ => Err(format!("unknown request `{op}`")),
    }
}

#[derive(Deserialize)]
struct Library {
    #[serde(default)]
    workspace_only: bool,
}

#[derive(Deserialize)]
struct Look {
    paths: Vec<String>,
}

#[derive(Deserialize)]
struct One {
    path: String,
}

#[derive(Deserialize)]
struct Two {
    from: String,
    to: String,
}

#[derive(Deserialize)]
struct Delete {
    path: String,
    is_dir: bool,
}

#[derive(Deserialize)]
struct Setting {
    key: String,
    value: Option<String>,
    local: bool,
}

#[derive(Deserialize)]
struct Search {
    query: String,
}

#[derive(Deserialize)]
struct Sources {
    dir: String,
    sources: Vec<String>,
    include_dirs: Vec<String>,
}

#[derive(Deserialize)]
struct Write {
    files: Vec<WriteFile>,
    /// Write over files that changed since the browser read them.
    #[serde(default)]
    replace: bool,
}

#[derive(Deserialize)]
struct WriteFile {
    path: String,
    text: Option<String>,
    data_base64: Option<String>,
    /// The file as the browser knows it; none for one it takes to be new.
    known: Option<String>,
}

fn parse<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Result<T, String> {
    serde_json::from_slice(body).map_err(|e| format!("the request does not read: {e}"))
}

fn with(mut answer: Value, key: &str, value: Value) -> Value {
    if let Some(map) = answer.as_object_mut() {
        map.insert(key.to_owned(), value);
    }
    answer
}

/// `path` as the browser names it.
pub(super) fn shown(path: &Path) -> String {
    normalize_dir(&path.to_string_lossy())
}

/// What tells one state of a file from another.
pub(super) fn stamp(bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{:016x}-{:x}", hasher.finish(), bytes.len())
}

/// The file `path` names, when it is inside the served folder.
fn inside(root: &Path, path: &str) -> Result<PathBuf, String> {
    let rel = Path::new(path)
        .strip_prefix(shown(root))
        .map_err(|_| format!("{path} is not in the folder that is served"))?;
    resolve_inside_root(root, &rel.to_string_lossy())
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let size = fs::metadata(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(format!("{} is larger than 64 MB", path.display()));
    }
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn list(root: &Path) -> Value {
    let (files, dirs) = folder::list_workspace_entries(root);
    json!({ "files": files, "dirs": dirs })
}

/// The settings files that the workspace at `root` loads, by full path.
pub(super) fn settings_of(root: &Path) -> BTreeMap<String, String> {
    let mut folders = vec![root.to_path_buf()];
    let loaded = load_workspace(&root.to_string_lossy(), &NativeVfs).ok();
    let mut next: Option<&LoadedWorkspace> = loaded.as_ref();
    while let Some(workspace) = next {
        folders.push(PathBuf::from(&workspace.root));
        next = workspace.parent.as_deref();
    }
    let dirs = folder::list_workspace_entries(root).1;
    folders.extend(dirs.into_iter().map(|dir| root.join(dir)));
    folders
        .iter()
        .flat_map(|dir| SETTINGS_FILES.map(|name| dir.join(name)))
        .filter_map(|path| Some((shown(&path), folder::read_searched(&path)?)))
        .take(MAX_SETTINGS_FILES)
        .collect()
}

fn open(root: &Path) -> Result<Value, String> {
    let answer = with(list(root), "root", json!(shown(root)));
    Ok(with(answer, "settings", json!(settings_of(root))))
}

/// A file that is not a design, with the text layouts beside it, which may hold its cells.
fn file(path: &Path) -> Result<Value, String> {
    let bytes = read_bytes(path)?;
    let mut beside = BTreeMap::new();
    if lunarschem_engine::is_text_layout(&path.to_string_lossy()) {
        let mut left = MAX_FILE_BYTES;
        for entry in path
            .parent()
            .and_then(|d| fs::read_dir(d).ok())
            .into_iter()
            .flatten()
        {
            let Ok(entry) = entry else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let size = entry.metadata().map_or(u64::MAX, |m| m.len());
            if entry.path() == path || !lunarschem_engine::is_text_layout(&name) || size > left {
                continue;
            }
            if let Ok(text) = fs::read_to_string(entry.path()) {
                left -= size;
                beside.insert(name, text);
            }
        }
    }
    Ok(json!({
        "path": shown(path),
        "stamp": stamp(&bytes),
        "data_base64": base64::encode(&bytes),
        "beside": beside,
    }))
}

/// The project's Verilog and VHDL that the `[digital]` patterns pick.
fn sources(root: &Path, asked: &Sources) -> Result<Value, String> {
    let dir = if Path::new(&asked.dir) == Path::new(&shown(root)) {
        root.to_path_buf()
    } else {
        inside(root, &asked.dir)?
    };
    let found = lunarschem_hdl::native::collect_project_files(
        &dir,
        &asked.sources,
        &asked.include_dirs,
        &[],
    )
    .map_err(|e| e.to_string())?;
    let files: Vec<Value> = found
        .files
        .into_iter()
        .map(|file| {
            json!({
                "name": file.path,
                "path": shown(&dir.join(&file.path)),
                "stamp": stamp(file.text.as_bytes()),
                "text": file.text,
            })
        })
        .collect();
    Ok(json!({ "files": files }))
}

/// Write files together. When one changed since the browser read it, none is written, and the
/// answer names those that did.
fn write(state: &ServeState, asked: Write) -> Result<Value, String> {
    let root = state.root.as_path();
    let _writing = state.writing.lock();
    let mut files = Vec::new();
    let mut changed = Vec::new();
    for file in asked.files {
        let path = inside(root, &file.path)?;
        let bytes = match (file.text, file.data_base64) {
            (Some(text), None) => {
                let now = std::fs::read_to_string(&path).ok();
                text_to_write(&file.path, now.as_deref(), &text)
                    .as_bytes()
                    .to_vec()
            }
            (None, Some(data)) => base64::decode(&data).map_err(|e| e.to_string())?,
            _ => return Err("a file needs `text` or `data_base64`".to_owned()),
        };
        if !asked.replace && path.exists() {
            let now = read_bytes(&path).map(|bytes| stamp(&bytes))?;
            if file.known.as_deref() != Some(now.as_str()) {
                changed.push(json!({ "path": file.path, "stamp": now }));
            }
        }
        files.push((file.path, path, bytes));
    }
    if !changed.is_empty() {
        return Ok(json!({ "changed": changed }));
    }
    let mut stamps = BTreeMap::new();
    for (name, path, bytes) in files {
        folder::make_parent(&path)?;
        write_file(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        stamps.insert(name, stamp(&bytes));
    }
    Ok(with(list(root), "stamps", json!(stamps)))
}
