// SPDX-License-Identifier: GPL-3.0-or-later
//! The session behind `lunarschem-cli mcp` when it works on files itself: it runs the engine's commands and
//! answers `open_file` and `save_file`.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use lunarschem_engine::{FileStamp, LoadedLayout, Session, text_to_write};
use lunarschem_files::{AssetSearch, real_path};
use lunarschem_hdl::{HdlFile, HdlLanguage};
use lunarschem_mcp::CommandBackend;
use lunarschem_sim::NativeNgspiceBackend;
use serde_json::{Map, Value, json};

use crate::assets::{
    autoload_for_command, autoload_hierarchy_for_netlist, autoload_referenced_symbols,
    build_search_dirs, infer_doc_format, load_project_files, open_session_from_file,
    preload_symbols_from_commands, read_bounded_asset_file, use_libraries, write_file_with_dirs,
};

/// Most design files that opening a folder lists.
const MAX_LISTED_FILES: usize = 200;
/// Deepest folder it looks into.
const MAX_LISTED_DEPTH: usize = 6;

pub(super) struct CliMcpBackend {
    session: Session,
    search_dirs: AssetSearch,
    loaded_files: BTreeSet<String>,
    /// The folders given with `--lib`.
    lib_dirs: Vec<PathBuf>,
    /// The file of the open design, and what was in it when it was read or written last.
    file: Option<(PathBuf, String)>,
    /// The design as it was then, to tell whether it has changed since.
    unchanged: String,
    /// Verilog and VHDL sources that were edited here and not saved, by their path in the project.
    sources: BTreeMap<String, String>,
}

impl CliMcpBackend {
    pub(super) fn start(
        open: Option<&Path>,
        lib_dirs: Vec<PathBuf>,
        descend_path: &[String],
    ) -> Result<Self, String> {
        let mut backend = Self {
            session: Session::new(),
            search_dirs: build_search_dirs(None, &lib_dirs),
            loaded_files: BTreeSet::new(),
            lib_dirs,
            file: None,
            unchanged: String::new(),
            sources: BTreeMap::new(),
        };
        match open {
            Some(path) if path.is_dir() => backend.open_folder(path)?,
            Some(path) => backend.open_design(path, descend_path)?,
            // As every command does, it uses the workspace of the folder that it is started in.
            None => backend.open_folder(Path::new("."))?,
        }
        Ok(backend)
    }

    /// Take over `session`, with the layout that is open now, as one belongs beside its schematic.
    fn use_session(&mut self, mut session: Session, dirs: AssetSearch, loaded: BTreeSet<String>) {
        session.set_sim_backend(Some(Box::new(NativeNgspiceBackend::default())));
        session.set_tool_host(Some(Arc::new(lunarschem_engine::native_tool_host())));
        session.set_hdl_backends(lunarschem_hdl::native::native_backends());
        if let Some(layout) = self.session.loaded_layout() {
            session.show_layout(Some(layout.clone()));
        }
        self.session = session;
        self.search_dirs = dirs;
        self.loaded_files = loaded;
        self.file = None;
        self.sources.clear();
        self.unchanged = self.design_text("native").unwrap_or_default();
    }

    fn open_folder(&mut self, dir: &Path) -> Result<(), String> {
        let mut session = Session::new();
        load_project_files(&mut session, dir, None, None, false)?;
        let mut libraries = self.lib_dirs.clone();
        for found in session.resolve_project_lib_dirs(dir) {
            if !libraries.contains(&found) {
                libraries.push(found);
            }
        }
        use_libraries(&mut session, &libraries);
        // A name in a new sheet is looked for as if the sheet were in this folder.
        let search_dirs = build_search_dirs(Some(&dir.join("new.lsch")), &libraries);
        let include = search_dirs.dirs().into_iter().map(Path::to_path_buf);
        session.set_include_dirs(include.collect());
        self.use_session(session, search_dirs, BTreeSet::new());
        Ok(())
    }

    fn open_design(&mut self, path: &Path, descend_path: &[String]) -> Result<(), String> {
        let on_disk = read_bounded_asset_file(path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        let (session, dirs, loaded) = open_session_from_file(path, &self.lib_dirs, descend_path)?;
        self.use_session(session, dirs, loaded);
        self.file = Some((path.to_path_buf(), on_disk));
        Ok(())
    }

    /// The top sheet, as text.
    fn design_text(&mut self, format: &str) -> Result<String, String> {
        let exported = self.command("doc.export", &json!({ "format": format, "sheet": "top" }))?;
        let text = exported.get("text").and_then(Value::as_str);
        text.map(str::to_owned)
            .ok_or_else(|| "the design has no text".to_owned())
    }

    fn command(&mut self, id: &str, params: &Value) -> Result<Value, String> {
        self.session.execute(id, params).map_err(|e| e.to_string())
    }

    /// The subcircuit sheets and symbols with changes: name and text.
    fn changed_sheets(&mut self) -> Result<Vec<(String, String)>, String> {
        let sheets = self.command("doc.sheets.unsaved", &Value::Null)?;
        let text = |sheet: &Value, key: &str| sheet.get(key)?.as_str().map(str::to_owned);
        Ok(sheets
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|sheet| Some((text(sheet, "name")?, text(sheet, "text")?)))
            .collect())
    }

    /// What would be lost when another design is opened now.
    fn unsaved(&mut self) -> Result<Vec<String>, String> {
        let mut unsaved = Vec::new();
        if self.design_text("native")? != self.unchanged {
            unsaved.push("the open design".to_owned());
        }
        unsaved.extend(self.changed_sheets()?.into_iter().map(|(name, _)| name));
        unsaved.extend(self.sources.keys().cloned());
        Ok(unsaved)
    }

    /// Ask before a new design takes the place of one with changes. Symbols that were just made belong to the
    /// project and not to the design that was open: they are given back, to go along.
    fn leave_design(&mut self, params: &Value) -> Result<Vec<(String, String)>, String> {
        if params.get("discard").and_then(Value::as_bool) == Some(true) {
            return Ok(Vec::new());
        }
        let (made, mut lost): (Vec<_>, Vec<_>) = self
            .changed_sheets()?
            .into_iter()
            .partition(|(name, _)| is_symbol_file(Path::new(name)));
        if self.design_text("native")? != self.unchanged {
            lost.insert(0, ("the open design".to_owned(), String::new()));
        }
        if lost.is_empty() {
            return Ok(made);
        }
        let lost: Vec<String> = lost.into_iter().map(|(name, _)| name).collect();
        Err(refuse_unsaved(&lost))
    }

    /// The folder that paths in the workspace start from, if one is open.
    fn workspace_root(&self) -> Option<PathBuf> {
        let workspace = self.session.workspace()?;
        Some(PathBuf::from(&workspace.root))
    }

    /// Give a digital command the project's sources: from disk, unless some were edited here.
    fn with_sources(&mut self, id: &str, params: &Value) -> Option<Value> {
        let given = |key: &str| params.get(key).is_some_and(|value| !value.is_null());
        if !id.starts_with("hdl.") || given("files") || given("project_dir") {
            return None;
        }
        let root = self.workspace_root()?;
        let by_text = id.starts_with("hdl.source.");
        if by_text || !self.sources.is_empty() {
            let sources = self.project_sources(&root);
            self.session.lend_sources(sources);
            return None;
        }
        self.session.lend_sources(Vec::new());
        let takes_folder = lunarschem_engine::command_catalog().iter().any(|meta| {
            meta.id == id
                && meta
                    .params_schema
                    .pointer("/properties/project_dir")
                    .is_some()
        });
        if !takes_folder {
            return None;
        }
        let mut params = params.as_object().cloned().unwrap_or_else(Map::new);
        params.insert(
            "project_dir".to_owned(),
            Value::from(root.to_string_lossy().into_owned()),
        );
        Some(Value::Object(params))
    }

    /// The project's sources as they are on disk, with the edits made here.
    fn project_sources(&mut self, root: &Path) -> Vec<HdlFile> {
        let listed = self.command(
            "hdl.sources.list",
            &json!({ "project_dir": root.to_string_lossy() }),
        );
        let mut texts: BTreeMap<String, String> = listed
            .ok()
            .as_ref()
            .and_then(|list| list.get("sources")?.as_array())
            .into_iter()
            .flatten()
            .filter_map(|source| source.get("path")?.as_str())
            .filter_map(|path| {
                Some((
                    path.to_owned(),
                    read_bounded_asset_file(&root.join(path)).ok()?,
                ))
            })
            .collect();
        texts.extend(self.sources.clone());
        let file = |(path, text)| HdlFile { path, text };
        texts.into_iter().map(file).collect()
    }

    /// A symbol that was made and put into the library is a file of the project, still to be saved.
    fn keep_made_symbol(&mut self, id: &str, params: &Value, made: &Value) -> Result<(), String> {
        // A symbol made from Verilog goes into the library unless told otherwise.
        let (name, text, by_default) = match id {
            "sym.generate_from_schematic" => ("symbol_name", "text", false),
            "hdl.symbol.generate" => ("file_name", "lsym", true),
            _ => return Ok(()),
        };
        let register = params.get("register").and_then(Value::as_bool);
        if !register.unwrap_or(by_default) {
            return Ok(());
        }
        if let (Some(name), Some(text)) = (made.get(name), made.get(text)) {
            let kept = json!({ "name": name, "text": text, "unsaved": true });
            self.command("lib.register_symbol", &kept)?;
        }
        Ok(())
    }

    fn save_design(&mut self, path: &Path, overwrite: bool) -> Result<Vec<PathBuf>, String> {
        let own = self.file.as_ref().filter(|(file, _)| same_file(file, path));
        if !overwrite && let Ok(there) = fs::read_to_string(path) {
            match own {
                None => return Err(refuse_overwrite(path, "is another file")),
                Some((_, read)) if *read != there => {
                    return Err(refuse_overwrite(
                        path,
                        "was changed on disk since it was opened",
                    ));
                }
                Some(_) => {}
            }
        }
        let kind = self.command("doc.export", &json!({ "format": "native", "sheet": "top" }))?;
        let is_symbol = kind.get("kind").and_then(Value::as_str) == Some("symbol");
        if is_symbol != is_symbol_file(path) {
            let (what, ending) = if is_symbol {
                ("symbol", ".lsym")
            } else {
                ("schematic", ".lsch")
            };
            return Err(format!(
                "the open design is a {what}; give its file the ending {ending}"
            ));
        }

        // Everything is decided before the first file is written.
        let folder = path.parent().unwrap_or_else(|| Path::new("")).to_path_buf();
        let sheets = self.changed_sheets()?;
        let mut files: Vec<(PathBuf, String)> = Vec::new();
        for (name, text) in &sheets {
            let read_from = self.search_dirs.find(name).filter(|_| {
                let key = |kind: &str| self.loaded_files.contains(&format!("{kind}:{name}"));
                key("sch") || key("sym")
            });
            let target = match read_from {
                Some(file) => file,
                None => {
                    lunarschem_hdl::check_relative_path(name).map_err(|e| e.to_string())?;
                    let file = folder.join(name);
                    if file.exists() && !overwrite {
                        return Err(refuse_overwrite(&file, "is another file"));
                    }
                    file
                }
            };
            files.push((target, text.clone()));
        }
        let text = self.design_text(infer_doc_format(path))?;
        files.push((path.to_path_buf(), text.clone()));

        let mut saved = Vec::new();
        for (file, text) in files {
            let now = fs::read_to_string(&file).ok();
            let text = text_to_write(&file.to_string_lossy(), now.as_deref(), &text);
            write_file_with_dirs(&file, text.as_bytes())?;
            saved.push(file);
        }
        let names: Vec<&String> = sheets.iter().map(|(name, _)| name).collect();
        if !names.is_empty() {
            self.command("doc.sheets.mark_saved", &json!({ "names": names }))?;
            for name in names {
                let kind = if is_symbol_file(Path::new(name)) {
                    "sym"
                } else {
                    "sch"
                };
                self.loaded_files.insert(format!("{kind}:{name}"));
            }
        }
        // What is placed next is looked for beside the file.
        let searched = self.search_dirs.dirs().into_iter().map(Path::to_path_buf);
        let libraries: Vec<PathBuf> = searched.collect();
        self.search_dirs = build_search_dirs(Some(path), &libraries);
        self.file = Some((path.to_path_buf(), text));
        self.unchanged = self.design_text("native")?;
        saved.reverse();
        Ok(saved)
    }

    fn save_layout(&mut self, path: Option<&Path>, overwrite: bool) -> Result<PathBuf, String> {
        let host = lunarschem_engine::native_tool_host();
        let mut layout = self
            .session
            .loaded_layout()
            .cloned()
            .ok_or("no layout is open")?;
        let own = layout.path.as_ref().map(PathBuf::from);
        let path = path.map(Path::to_path_buf).or_else(|| own.clone());
        let path = path.ok_or("the layout has no file yet; give a `path` that ends in .gds")?;
        let name = path.to_string_lossy().to_ascii_lowercase();
        if !(name.ends_with(".gds") || name.ends_with(".gds.gz")) {
            return Err(
                "a layout is saved as GDSII; give a `path` that ends in .gds or .gds.gz".to_owned(),
            );
        }
        if !overwrite && path.exists() {
            if !own.is_some_and(|own| same_file(&own, &path)) {
                return Err(refuse_overwrite(&path, "is another file"));
            }
            if layout.changed_on_disk(&host) {
                return Err(refuse_overwrite(
                    &path,
                    "was changed on disk since it was opened",
                ));
            }
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|t| t.as_secs());
        let copy = layout.to_gds(&name, now).map_err(|e| e.to_string())?;
        write_file_with_dirs(&path, &copy.bytes)?;
        let on_disk = fs::metadata(&path).ok().and_then(|meta| {
            Some(FileStamp {
                modified: meta.modified().ok()?,
                bytes: meta.len(),
            })
        });
        layout.mark_saved(
            &copy.state,
            Some(path.to_string_lossy().into_owned()),
            on_disk,
        );
        self.session.show_layout(Some(layout));
        Ok(path)
    }

    /// Save to the files that were opened: the design or the layout, or without `what` the design and a
    /// changed layout. The answer names what is still in memory only.
    fn save_what_is_open(&mut self, what: Option<&str>, overwrite: bool) -> Result<Value, String> {
        let layout = self.session.loaded_layout();
        let layout_changed = layout.is_some_and(LoadedLayout::is_modified);
        let (design, layout) = match what {
            Some("layout") => (false, true),
            Some(_) => (true, false),
            None => {
                let changed = !self.unsaved()?.is_empty();
                (
                    changed || self.file.is_some() || !layout_changed,
                    layout_changed,
                )
            }
        };
        let mut saved = Vec::new();
        if design {
            let file = self.file.as_ref().map(|(file, _)| file.clone());
            let file = file.ok_or("the design has no file yet; give a `path`, such as amp.lsch")?;
            saved = self.save_design(&file, overwrite)?;
        }
        if layout {
            saved.push(self.save_layout(None, overwrite)?);
        }
        let mut unsaved = self.unsaved()?;
        if layout_changed && !layout {
            unsaved.push("the open layout".to_owned());
        }
        Ok(match unsaved.is_empty() {
            true => json!({ "saved": saved }),
            false => json!({ "saved": saved, "not_saved": unsaved }),
        })
    }

    fn save_source(&mut self, path: &str) -> Result<PathBuf, String> {
        let root = self.workspace_root().ok_or("no workspace is open")?;
        let relative = Path::new(path)
            .strip_prefix(&root)
            .unwrap_or_else(|_| Path::new(path));
        let relative = relative.to_string_lossy().replace('\\', "/");
        let text = self.sources.get(&relative).ok_or_else(|| {
            format!("`{relative}` has no edits to save; hdl.source.edit makes them")
        })?;
        let file = root.join(&relative);
        write_file_with_dirs(&file, text.as_bytes())?;
        self.sources.remove(&relative);
        Ok(file)
    }
}

impl CommandBackend for CliMcpBackend {
    fn execute(&mut self, command_id: &str, params: &Value) -> Result<Value, String> {
        if matches!(command_id, "sch.instance.place" | "edit.batch") {
            let planned = [(command_id.to_owned(), params.clone())];
            preload_symbols_from_commands(
                &mut self.session,
                &planned,
                &self.search_dirs,
                &mut self.loaded_files,
            )?;
        }
        let new_design = matches!(command_id, "doc.new" | "doc.load");
        let made = if new_design {
            self.leave_design(params)?
        } else {
            Vec::new()
        };
        // These go into the sheets below, which are files until then. One that cannot be read may have
        // nothing to do with the command.
        let mut unread = None;
        if matches!(
            command_id,
            "hier.descend" | "hier.navigate" | "doc.find" | "doc.replace" | "erc.run"
        ) && self.session.document.as_schematic().is_some()
        {
            unread = autoload_hierarchy_for_netlist(
                &mut self.session,
                &self.search_dirs,
                &mut self.loaded_files,
            )
            .err();
        }
        autoload_for_command(
            &mut self.session,
            command_id,
            params,
            &self.search_dirs,
            &mut self.loaded_files,
        )?;

        let with_sources = self.with_sources(command_id, params);
        let result = self
            .command(command_id, with_sources.as_ref().unwrap_or(params))
            .map_err(|why| match unread {
                Some(unread) => format!("{why}; {unread}"),
                None => why,
            })?;
        for file in self.session.take_source_edits() {
            self.sources.insert(file.path, file.text);
        }

        if matches!(
            command_id,
            "doc.load" | "sch.instance.place" | "edit.batch" | "hier.descend"
        ) {
            autoload_referenced_symbols(
                &mut self.session,
                &self.search_dirs,
                &mut self.loaded_files,
            )?;
        }
        self.keep_made_symbol(command_id, params, &result)?;
        // Another document: saving it must not go over the file that was open.
        if new_design {
            for (name, text) in made {
                let kept = json!({ "name": name, "text": text, "unsaved": true });
                self.command("lib.register_symbol", &kept)?;
            }
            self.file = None;
            self.unchanged = self.design_text("native")?;
        }
        Ok(result)
    }

    fn has_files(&self) -> bool {
        true
    }

    fn open_file(&mut self, params: &Value) -> Result<Value, String> {
        let path = params
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if path.trim().is_empty() {
            return Err("give the `path` of a file or folder".to_owned());
        }
        let path = real_path(Path::new(path)).map_err(|e| format!("cannot open {path}: {e}"))?;
        let discard = params.get("discard").and_then(Value::as_bool) == Some(true);
        let shown = path.to_string_lossy().into_owned();
        let name = shown.to_ascii_lowercase();
        let ends = |endings: &[&str]| endings.iter().any(|ending| name.ends_with(ending));

        if path.is_file() && ends(&[".gds", ".gds.gz", ".gds2", ".mag", ".def", ".lef"]) {
            let opened =
                self.command("layout.load", &json!({ "path": shown, "discard": discard }))?;
            return Ok(json!({ "opened": "layout", "path": shown, "layout": opened }));
        }
        if path.is_file() && ends(&[".raw", ".vcd", ".fst"]) {
            let opened = self.command("wave.load", &json!({ "path": shown }))?;
            return Ok(json!({ "opened": "waveform", "path": shown, "waves": opened }));
        }

        if !discard {
            let unsaved = self.unsaved()?;
            if !unsaved.is_empty() {
                return Err(refuse_unsaved(&unsaved));
            }
        }
        if path.is_dir() {
            self.open_folder(&path)?;
            return Ok(json!({
                "opened": "folder",
                "path": shown,
                "workspace": self.command("workspace.info", &Value::Null)?,
                "files": design_files(&path),
            }));
        }
        if !ends(&[".lsch", ".lsym", ".fsch", ".fsym", ".sch", ".sym"]) {
            return Err(format!(
                "{shown} is not a design, a layout or a waveform; edit other files with your own tools"
            ));
        }
        self.open_design(&path, &[])?;
        let info = self.command("workspace.info", &Value::Null)?;
        let mut answer = json!({
            "opened": if is_symbol_file(&path) { "symbol" } else { "schematic" },
            "path": shown,
            "workspace": info.get("root"),
            "pdk": info.pointer("/pdk/name"),
        });
        if let (Some(answer), Some(layout)) = (answer.as_object_mut(), self.session.loaded_layout())
        {
            answer.insert("layout_still_open".to_owned(), json!(layout.path));
        }
        Ok(answer)
    }

    fn save_file(&mut self, params: &Value) -> Result<Value, String> {
        let overwrite = params.get("overwrite").and_then(Value::as_bool) == Some(true);
        let given = params.get("path").and_then(Value::as_str);
        let given = given.map(str::trim).filter(|path| !path.is_empty());
        let what = params.get("what").and_then(Value::as_str);
        let layout = what == Some("layout");
        let Some(path) = given else {
            return self.save_what_is_open(what, overwrite);
        };
        let name = path.to_ascii_lowercase();
        if HdlLanguage::from_path(path).is_some() {
            return Ok(json!({ "saved": [self.save_source(path)?] }));
        }
        let path = std::path::absolute(path).map_err(|e| format!("cannot save {path}: {e}"))?;
        if layout || name.ends_with(".gds") || name.ends_with(".gds.gz") {
            return Ok(json!({ "saved": [self.save_layout(Some(&path), overwrite)?] }));
        }
        if ![".lsch", ".lsym", ".sch", ".sym"]
            .iter()
            .any(|ending| name.ends_with(ending))
        {
            return Err(
                "a design ends in .lsch or .lsym (.sch or .sym for xschem), a layout in .gds"
                    .to_owned(),
            );
        }
        Ok(json!({ "saved": self.save_design(&path, overwrite)? }))
    }
}

fn refuse_unsaved(unsaved: &[String]) -> String {
    format!(
        "not saved yet: {}. Use save_file first, or pass `discard`: true to lose it",
        unsaved.join(", ")
    )
}

fn refuse_overwrite(path: &Path, why: &str) -> String {
    format!(
        "{} {why}; pass `overwrite`: true to replace it",
        path.display()
    )
}

fn is_symbol_file(path: &Path) -> bool {
    let ending = path.extension().and_then(OsStr::to_str).unwrap_or_default();
    ["lsym", "fsym", "sym"]
        .iter()
        .any(|sym| ending.eq_ignore_ascii_case(sym))
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((real_path(a), real_path(b)), (Ok(a), Ok(b)) if a == b)
}

/// The designs, layouts and sources in `dir`, by their path from there.
fn design_files(dir: &Path) -> Vec<String> {
    const ENDINGS: [&str; 10] = [
        "lsch", "lsym", "sch", "sym", "gds", "v", "sv", "vhd", "vhdl", "toml",
    ];
    let mut found = Vec::new();
    let mut folders = vec![(dir.to_path_buf(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let hidden = entry.file_name().to_string_lossy().starts_with('.');
            // A link could lead round in a circle.
            let Some(kind) = entry.file_type().ok().filter(|_| !hidden) else {
                continue;
            };
            if kind.is_dir() && depth < MAX_LISTED_DEPTH {
                folders.push((path, depth + 1));
            } else if path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|ending| ENDINGS.contains(&ending))
                && let Ok(relative) = path.strip_prefix(dir)
            {
                found.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
        if found.len() >= MAX_LISTED_FILES {
            break;
        }
    }
    found.sort();
    found.truncate(MAX_LISTED_FILES);
    found
}
