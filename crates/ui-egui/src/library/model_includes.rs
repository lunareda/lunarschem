// SPDX-License-Identifier: GPL-3.0-or-later
//! What a model being imported includes: where its `.include` / `.lib` files are
//! looked for, the paths outside those folders the user allowed, and the files
//! the user added for an include or a model that no file defines.
//!
//! The engine looks in the model's own folder or zip and the project's folders by
//! itself. Any other path is read only after the user presses Allow Reading for
//! that real path, and only on desktop; in a browser the user adds the file.

use egui::{RichText, Ui};
use serde_json::{Map, Value, json};

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::library::model_import::{MAX_MODEL_PICK_BYTES, ModelImportState, content_params};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

/// What the user asked for in the includes list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IncludeAction {
    /// Read this real path, outside the model's and the project's folders.
    Allow(String),
    /// Pick a file for an include or a model that was not found.
    AddFile,
}

/// Where a model's includes are looked for, and what the user allowed or added.
#[derive(Debug, Clone, Default)]
pub(crate) struct IncludeSources {
    /// The picked file's folder (desktop).
    base_dir: Option<String>,
    /// The project's and the schematic's folders (desktop).
    search_dirs: Vec<String>,
    allowed: Vec<String>,
    /// Files the user added: name and text.
    added: Vec<(String, String)>,
    /// The next picked file is for an include, not a new model.
    pub(crate) awaiting_file: bool,
    pub(crate) action: Option<IncludeAction>,
}

impl IncludeSources {
    pub(crate) fn new(base_dir: Option<String>, search_dirs: Vec<String>) -> Self {
        Self {
            base_dir,
            search_dirs,
            ..Self::default()
        }
    }

    fn added_json(&self) -> Vec<Value> {
        self.added
            .iter()
            .map(|(name, text)| json!({ "name": name, "text": text }))
            .collect()
    }

    /// The `model.*` parameters for finding included files.
    pub(crate) fn params(&self) -> Map<String, Value> {
        let mut params = Map::new();
        if let Some(dir) = &self.base_dir {
            params.insert("base_dir".into(), Value::String(dir.clone()));
        }
        if !self.search_dirs.is_empty() {
            params.insert("search_dirs".into(), json!(self.search_dirs));
        }
        if !self.allowed.is_empty() {
            params.insert("allow_paths".into(), json!(self.allowed));
        }
        if !self.added.is_empty() {
            params.insert("add_files".into(), Value::Array(self.added_json()));
        }
        params
    }
}

impl ModelImportState {
    /// The options for the import itself, which may still read files on disk.
    pub(crate) fn import_options_reading_disk(&self) -> Value {
        let mut options = match self.import_options() {
            Value::Object(o) => o,
            _ => Map::new(),
        };
        options.extend(self.includes.params());
        Value::Object(options)
    }

    /// The options kept with the import: the included files' text instead of
    /// paths, so it loads again anywhere.
    pub(crate) fn import_options_kept(&self, result: &Value) -> Value {
        let mut options = match self.import_options() {
            Value::Object(o) => o,
            _ => Map::new(),
        };
        let mut files = self.includes.added_json();
        for file in result
            .get("included_files")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
        {
            let name = file.get("name").and_then(Value::as_str);
            if !files
                .iter()
                .any(|f| f.get("name").and_then(Value::as_str) == name)
            {
                files.push(file.clone());
            }
        }
        if !files.is_empty() {
            options.insert("add_files".into(), Value::Array(files));
        }
        Value::Object(options)
    }
}

impl FerroSchemUi {
    /// Folders a model's includes are looked for in, nearest first: the active
    /// schematic's, the open workspace's and each parent workspace's, then the
    /// project's.
    pub(crate) fn model_search_dirs(&self) -> Vec<String> {
        let schematic_dir = self.source_path.as_deref().and_then(|p| {
            let p = p.replace('\\', "/");
            p.rsplit_once('/').map(|(dir, _)| dir.to_owned())
        });
        let mut dirs: Vec<String> = Vec::new();
        let candidates = schematic_dir
            .into_iter()
            .chain(self.session.workspace_folders())
            .chain(self.session.project_folder());
        for dir in candidates {
            if !dir.is_empty() && !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
        dirs
    }

    /// A file the user picked for an include or a missing model.
    pub(crate) fn add_model_include_file(&mut self, file_name: &str, bytes: &[u8]) {
        let state = &mut self.model_import;
        state.includes.awaiting_file = false;
        let too_big = u64::try_from(bytes.len()).map_or(true, |n| n > MAX_MODEL_PICK_BYTES);
        let text = match std::str::from_utf8(bytes) {
            Ok(text) if !too_big => text.to_owned(),
            _ => {
                state.error = Some(format!("{file_name} is not a text model file"));
                return;
            }
        };
        let name = file_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(file_name)
            .to_owned();
        state.includes.added.retain(|(n, _)| *n != name);
        state.includes.added.push((name, text));
        self.reinspect_model();
    }

    /// Act on a button of the includes list.
    pub(crate) fn handle_model_include_action(&mut self) {
        match self.model_import.includes.action.take() {
            Some(IncludeAction::Allow(path)) => {
                if !self.model_import.includes.allowed.contains(&path) {
                    self.model_import.includes.allowed.push(path);
                }
                self.reinspect_model();
            }
            Some(IncludeAction::AddFile) => {
                self.model_import.includes.awaiting_file = true;
                self.platform_requests
                    .push(PlatformRequest::OpenModelFileDialog);
            }
            None => {}
        }
    }

    /// Look at the file again with what the user allowed or added, keeping the
    /// chosen file and model.
    fn reinspect_model(&mut self) {
        let state = &self.model_import;
        let file_name = state
            .current_file()
            .and_then(|f| f.get("file_name"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let entry_name = state.entry_name().map(str::to_owned);
        let inspected = content_params(&state.file_name, &state.bytes).and_then(|mut params| {
            params.extend(state.includes.params());
            self.session
                .execute("model.inspect", &Value::Object(params))
                .map_err(|e| e.to_string())
        });
        let state = &mut self.model_import;
        match inspected {
            Ok(result) => {
                state.inspect = result;
                let file = state
                    .files()
                    .iter()
                    .position(|f| {
                        f.get("file_name").and_then(Value::as_str) == file_name.as_deref()
                    })
                    .unwrap_or(0);
                state.pick_file(file);
                if let Some(entry) = state
                    .entries()
                    .iter()
                    .position(|e| e.get("name").and_then(Value::as_str) == entry_name.as_deref())
                {
                    state.pick_entry(entry);
                }
            }
            Err(e) => state.error = Some(e),
        }
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The includes of the chosen file and the models no file defines, with a way to
/// allow or add each one.
pub(crate) fn includes_section(ui: &mut Ui, state: &mut ModelImportState, theme: &UiTheme) {
    let Some(file) = state.current_file() else {
        return;
    };
    let includes: Vec<Value> = file
        .get("includes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let undefined: Vec<String> = state
        .current_entry()
        .and_then(|e| e.get("missing"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if includes.is_empty() && undefined.is_empty() {
        return;
    }
    let mut action = None;
    ui.add_space(6.0);
    ui.label(section_heading("Included Files", theme));
    for inc in &includes {
        let line = inc.get("line").and_then(Value::as_u64).unwrap_or(0);
        let place = if line == 0 {
            String::new()
        } else {
            format!("Line {line}: ")
        };
        match text(inc, "state") {
            "included" => {
                let why = inc
                    .get("message")
                    .and_then(Value::as_str)
                    .map_or(String::new(), |m| format!(" ({m})"));
                ui.label(muted_caption(
                    format!("{place}copied in {}{why}", text(inc, "found_at")),
                    theme,
                ));
            }
            "needs_approval" => {
                let real = text(inc, "found_at").to_owned();
                ui.label(
                    RichText::new(format!(
                        "{place}includes {real}, which is outside the model's and the project's folders."
                    ))
                    .color(theme.warning),
                );
                if ui.button("Allow Reading This File").clicked() {
                    action = Some(IncludeAction::Allow(real));
                }
            }
            "missing" => {
                ui.label(
                    RichText::new(format!(
                        "{place}includes {}, which was not found.",
                        text(inc, "path")
                    ))
                    .color(theme.warning),
                );
                if ui.button("Add File…").clicked() {
                    action = Some(IncludeAction::AddFile);
                }
            }
            _ => {
                ui.label(
                    RichText::new(format!("{place}{}", text(inc, "message"))).color(theme.danger),
                );
            }
        }
    }
    if !undefined.is_empty() {
        ui.label(
            RichText::new(format!(
                "{} {} used but not defined in any file found. Add the file that defines {}.",
                undefined.join(", "),
                if undefined.len() == 1 { "is" } else { "are" },
                if undefined.len() == 1 { "it" } else { "them" },
            ))
            .color(theme.warning),
        );
        if ui.button("Add File That Defines It…").clicked() {
            action = Some(IncludeAction::AddFile);
        }
    }
    if action.is_some() {
        state.includes.action = action;
    }
}
