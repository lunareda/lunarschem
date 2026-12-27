// SPDX-License-Identifier: GPL-3.0-or-later
//! What the app does with each answer from `lunarschem-cli serve`.

use lunarschem_engine::{PdkEnvironment, base64};
use lunarschem_ui_egui::workspace::WorkspaceFileKind;
use lunarschem_ui_egui::{
    AppView, LunarSchemUi, OpenedHdlFile, ScriptLang, Severity, WorkspaceSearch,
    file_name_from_path,
};
use serde_json::{Value, json};

use super::{Ask, ServedHost, WriteFor, open_paths};
use crate::library_web::{PersistedLibraryBundle, WebLibraryHost};

impl ServedHost {
    /// Bring the answers that came into `ui`. Returns how many there were.
    pub(crate) fn pump(&mut self, ui: &mut LunarSchemUi, library: &mut WebLibraryHost) -> usize {
        let answers = self.answers.take();
        let count = answers.len();
        for (ask, answer) in answers {
            let reached = !matches!(&answer, Err(why) if why.starts_with(NO_ANSWER));
            if ask == Ask::Look {
                self.looking = false;
                self.note_connection(ui, reached);
            }
            let result = match (ask, answer) {
                (Ask::Look, Err(_)) => Ok(()),
                (Ask::Write(purpose), answer) => {
                    self.writing = false;
                    let done = self.written(ui, purpose, answer);
                    self.write_next();
                    done
                }
                (Ask::Read { path }, answer) => {
                    self.opening = false;
                    let shown = answer.and_then(|answer| self.show(ui, &path, &answer));
                    self.open_next();
                    shown
                }
                (Ask::Library, answer) => {
                    self.libraries_read = true;
                    let done = answer.and_then(|answer| take_libraries(ui, library, answer));
                    self.open_next();
                    done
                }
                (Ask::Open, answer) => {
                    self.answered = true;
                    answer.and_then(|answer| self.opened(ui, &answer))
                }
                (Ask::Sources, Err(why)) => {
                    ui.hdl_project_unread();
                    Err(why)
                }
                (_, Err(why)) => Err(why),
                (Ask::Look, Ok(answer)) => {
                    self.looked(ui, &answer);
                    Ok(())
                }
                (Ask::Tree, Ok(answer)) => {
                    let renamed = &answer["renamed"];
                    if let (Some(from), Some(to)) =
                        (renamed["from"].as_str(), renamed["to"].as_str())
                    {
                        self.renamed(ui, from, to);
                    }
                    self.relist(ui, &answer);
                    self.ask("library", json!({ "workspace_only": true }), Ask::Library);
                    Ok(())
                }
                (Ask::Setting { note }, Ok(answer)) => {
                    let loaded = self.load_settings(ui, &answer);
                    if loaded.is_ok() {
                        ui.toasts.push(Severity::Success, note);
                    }
                    loaded
                }
                (Ask::Sources, Ok(answer)) => {
                    let files = self.sources_of(&answer);
                    ui.deliver_hdl_project(files);
                    Ok(())
                }
                (Ask::Search, Ok(answer)) => serde_json::from_value::<WorkspaceSearch>(answer)
                    .map(|found| ui.set_workspace_search(found))
                    .map_err(|e| e.to_string()),
            };
            if let Err(why) = result {
                ui.report_error(why);
            }
        }
        count
    }

    fn note_connection(&mut self, ui: &mut LunarSchemUi, reached: bool) {
        if reached != self.connected {
            self.connected = reached;
            if reached {
                ui.toasts
                    .push(Severity::Success, "Your computer answers again.");
            } else {
                ui.toasts.push(
                    Severity::Warning,
                    "Your computer does not answer. Changes stay in this browser; save them when \
                     it is back.",
                );
            }
        }
    }

    fn load_settings(&self, ui: &mut LunarSchemUi, answer: &Value) -> Result<(), String> {
        let params = json!({
            "root": answer["root"],
            "files": answer["settings"],
            "trust_tools": false,
        });
        ui.session
            .execute("workspace.load", &params)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn opened(&mut self, ui: &mut LunarSchemUi, answer: &Value) -> Result<(), String> {
        let root = answer["root"]
            .as_str()
            .ok_or("the answer names no folder")?;
        let again = self.root.is_some();
        self.root = Some(root.to_owned());
        self.load_settings(ui, answer)?;
        let (files, dirs) = listed(answer);
        ui.workspace_opened_with_dirs(root, files, dirs);
        if !again {
            // What this browser had open, or what the desktop app did.
            let mut paths = std::mem::take(&mut self.reopen);
            paths.retain(|path| self.rel(path).is_some());
            if paths.is_empty() && open_paths(ui).is_empty() {
                paths = ui.workspace_saved_files();
                paths.retain(|path| {
                    self.rel(path)
                        .is_some_and(|rel| ui.workspace_ui.files.iter().any(|f| f == rel))
                });
            }
            self.to_open.extend(paths);
            self.open_next();
        }
        Ok(())
    }

    fn relist(&self, ui: &mut LunarSchemUi, answer: &Value) {
        let Some(root) = self.root.as_deref() else {
            return;
        };
        let (files, dirs) = listed(answer);
        if files != ui.workspace_ui.files || dirs != ui.workspace_ui.dirs {
            ui.refresh_workspace_files(root, files, dirs);
        }
    }

    fn renamed(&mut self, ui: &mut LunarSchemUi, from: &str, to: &str) {
        ui.update_open_paths_after_rename(from, to);
        let known = std::mem::take(&mut self.known);
        self.known = known
            .into_iter()
            .map(|(path, stamp)| {
                let rest = path.strip_prefix(from);
                match rest.filter(|rest| rest.is_empty() || rest.starts_with('/')) {
                    Some(rest) => (format!("{to}{rest}"), stamp),
                    None => (path, stamp),
                }
            })
            .collect();
    }

    /// Take the new list of files, and say once which open files changed on the computer.
    fn looked(&mut self, ui: &mut LunarSchemUi, answer: &Value) {
        self.relist(ui, answer);
        for (path, stamp) in answer["stamps"].as_object().into_iter().flatten() {
            let Some(stamp) = stamp.as_str() else {
                continue;
            };
            let known = self.known.get(path);
            // A write under way changes the file too.
            if self.writing || known.is_none_or(|known| known == stamp) {
                continue;
            }
            if self.told.insert(path.clone(), stamp.to_owned()).as_deref() != Some(stamp) {
                ui.toasts.push(
                    Severity::Info,
                    format!(
                        "{} changed on your computer. Close it and open it again to see that.",
                        file_name_from_path(path)
                    ),
                );
            }
        }
    }

    fn remember(&mut self, path: &str, stamp: &Value) {
        if let Some(stamp) = stamp.as_str() {
            self.known.insert(path.to_owned(), stamp.to_owned());
        }
    }

    /// Open the file that was read.
    fn show(&mut self, ui: &mut LunarSchemUi, path: &str, answer: &Value) -> Result<(), String> {
        let kind = WorkspaceFileKind::classify(path);
        if kind.is_design() {
            return self.show_design(ui, path, answer);
        }
        let bytes = base64::decode(answer["data_base64"].as_str().unwrap_or_default())?;
        let name = file_name_from_path(path);
        match kind {
            WorkspaceFileKind::Layout => {
                if !open_paths(ui).iter().any(|open| open == path) {
                    self.remember(path, &answer["stamp"]);
                }
                let beside: Vec<(String, Vec<u8>)> = answer["beside"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(name, text)| Some((name.clone(), text.as_str()?.into())))
                    .collect();
                ui.open_layout_from(path, &bytes, &beside);
            }
            WorkspaceFileKind::Waveform => ui.open_waveform_bytes(name, &bytes),
            _ => {
                let text = String::from_utf8(bytes).map_err(|_| format!("{name} is not text"))?;
                if kind == WorkspaceFileKind::Script {
                    return show_script(ui, name, text);
                }
                // One that is open already keeps its edits, and with them what they were made on.
                let open = &ui.digital.files;
                if !open.iter().any(|f| f.disk_path.as_deref() == Some(path)) {
                    self.remember(path, &answer["stamp"]);
                }
                ui.deliver_hdl_files(vec![OpenedHdlFile {
                    path: self.source_name(ui, path),
                    text,
                    disk_path: Some(path.to_owned()),
                }]);
            }
        }
        Ok(())
    }

    /// `path` as the project names it: from the project's folder, or by its file name.
    fn source_name(&self, ui: &LunarSchemUi, path: &str) -> String {
        let folder = ui.session.digital_folder();
        folder
            .as_deref()
            .and_then(|folder| path.strip_prefix(folder)?.strip_prefix('/'))
            .unwrap_or_else(|| file_name_from_path(path))
            .to_owned()
    }

    fn show_design(
        &mut self,
        ui: &mut LunarSchemUi,
        path: &str,
        answer: &Value,
    ) -> Result<(), String> {
        if let Some(index) = ui.find_open_path(path) {
            ui.reveal_tab(index);
            return Ok(());
        }
        let text = answer["text"].as_str().ok_or("the design has no text")?;
        ui.open_document(file_name_from_path(path), text, Some(path.to_owned()))?;
        self.remember(path, &answer["stamp"]);
        ui.session.sheet_sources.clear();
        if answer["workspace"].is_object() {
            self.load_settings(ui, &answer["workspace"])?;
        }
        for part in parts(&answer["generators"]) {
            ui.session
                .execute("lib.register_generator", part)
                .map_err(|e| e.to_string())?;
        }
        for part in parts(&answer["symbols"]) {
            if let (Some(name), Some(text)) = (part["name"].as_str(), part["text"].as_str()) {
                ui.register_symbol_text(name, text)?;
            }
        }
        for part in parts(&answer["sheets"]) {
            if let (Some(name), Some(text), Some(source)) = (
                part["name"].as_str(),
                part["text"].as_str(),
                part["path"].as_str(),
            ) {
                ui.register_schematic_text(name, text)?;
                ui.session
                    .sheet_sources
                    .insert(name.to_owned(), source.to_owned());
                self.known
                    .entry(source.to_owned())
                    .or_insert_with(|| part["stamp"].as_str().unwrap_or_default().to_owned());
            }
        }
        ui.view = AppView::Workspace;
        ui.fit_to_view();
        Ok(())
    }

    fn sources_of(&mut self, answer: &Value) -> Vec<OpenedHdlFile> {
        parts(&answer["files"])
            .filter_map(|file| {
                let path = file["path"].as_str()?;
                self.known
                    .entry(path.to_owned())
                    .or_insert_with(|| file["stamp"].as_str().unwrap_or_default().to_owned());
                Some(OpenedHdlFile {
                    path: file["name"].as_str()?.to_owned(),
                    text: file["text"].as_str()?.to_owned(),
                    disk_path: Some(path.to_owned()),
                })
            })
            .collect()
    }

    fn written(
        &mut self,
        ui: &mut LunarSchemUi,
        purpose: WriteFor,
        answer: Result<Value, String>,
    ) -> Result<(), String> {
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => {
                match purpose {
                    WriteFor::Design { tab_id, save_id } => ui.abandon_save(tab_id, save_id),
                    WriteFor::Source { tab_id, save_id } => ui.abandon_source_save(tab_id, save_id),
                    WriteFor::Layout { tab_id, save_id } => ui.abandon_layout_save(tab_id, save_id),
                    WriteFor::New { .. } => {}
                }
                return Err(format!("Not saved: {why}"));
            }
        };
        if let Some(changed) = answer["changed"].as_array() {
            let names = changed
                .iter()
                .filter_map(|file| file["path"].as_str())
                .map(|path| file_name_from_path(path).to_owned())
                .collect::<Vec<_>>();
            match purpose {
                WriteFor::New { .. } => {
                    return Err(format!("{} already exists", names.join(", ")));
                }
                WriteFor::Design { tab_id, save_id } => {
                    ui.ask_to_replace(tab_id, save_id, names, true, None);
                }
                WriteFor::Source { tab_id, save_id } | WriteFor::Layout { tab_id, save_id } => {
                    // Saving again after the question writes over what is there now.
                    for file in changed {
                        if let Some(path) = file["path"].as_str() {
                            self.remember(path, &file["stamp"]);
                        }
                    }
                    ui.ask_to_replace(tab_id, save_id, names, true, None);
                }
            }
            return Ok(());
        }
        let stamps = answer["stamps"].as_object().ok_or("the answer is empty")?;
        for (path, stamp) in stamps {
            self.remember(path, stamp);
        }
        self.relist(ui, &answer);
        let first = stamps.keys().next().cloned().unwrap_or_default();
        match purpose {
            WriteFor::Design { tab_id, save_id } => {
                ui.finish_save(tab_id, save_id, None);
            }
            WriteFor::Source { tab_id, save_id } => {
                let name = self.source_name(ui, &first);
                ui.finish_source_save(tab_id, save_id, &name, &first);
            }
            WriteFor::Layout { tab_id, save_id } => {
                ui.finish_layout_save(tab_id, save_id, &first);
            }
            WriteFor::New { open: true } => self.open_file(first),
            WriteFor::New { open: false } => ui.toasts.push(
                Severity::Success,
                format!("Saved {}", file_name_from_path(&first)),
            ),
        }
        // A symbol that changed is placed from the library as it is now.
        if stamps
            .keys()
            .any(|path| WorkspaceFileKind::classify(path) == WorkspaceFileKind::Symbol)
        {
            self.ask("library", json!({ "workspace_only": true }), Ask::Library);
        }
        Ok(())
    }
}

/// How the browser's side begins the message for a computer that gave no answer.
pub(super) const NO_ANSWER: &str = "your computer does not answer";

fn parts(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

fn listed(answer: &Value) -> (Vec<String>, Vec<String>) {
    let names = |key: &str| {
        parts(&answer[key])
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect()
    };
    (names("files"), names("dirs"))
}

fn show_script(ui: &mut LunarSchemUi, name: &str, text: String) -> Result<(), String> {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    let lang = match ending.to_ascii_lowercase().as_str() {
        "lua" => ScriptLang::Lua,
        "tcl" => ScriptLang::Tcl,
        _ => return Err(format!("{name}: Python scripts run in the desktop app")),
    };
    ui.script_console.load_code(lang, text);
    ui.view = AppView::Workspace;
    ui.open_script_console();
    Ok(())
}

fn take_libraries(
    ui: &mut LunarSchemUi,
    library: &mut WebLibraryHost,
    mut answer: Value,
) -> Result<(), String> {
    let libraries: Vec<PersistedLibraryBundle> =
        serde_json::from_value(answer["libraries"].take()).map_err(|e| e.to_string())?;
    let pdk: PdkEnvironment =
        serde_json::from_value(answer["pdk"].take()).map_err(|e| e.to_string())?;
    if answer["complete"] == false {
        ui.toasts.push(
            Severity::Warning,
            "Your libraries are too large to show all of them here.",
        );
    }
    library.set_served(ui, libraries, pdk);
    Ok(())
}
