// SPDX-License-Identifier: GPL-3.0-or-later
//! The web app as `lunarschem-cli serve` gives it: the workspace, its files and the libraries are
//! on that computer, and saving writes them there (ADR 0047).
//!
//! Nothing here runs in the web app on its own: [`ServedHost`] is only made when the page carries
//! the mark of `serve`. Each question is one `POST /v1/workspace/<op>`, answered in [`answers`].

// Only the page in the browser makes a `ServedHost` and asks it to look at the folder.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

mod answers;
#[cfg(target_arch = "wasm32")]
mod fetch;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use lunarschem_engine::{Session, base64};
use lunarschem_ui_egui::workspace::{NewFileKind, WorkspaceFileKind, new_source_text};
use lunarschem_ui_egui::{
    LunarSchemUi, PlatformRequest, SheetFile, WebSimBackendMode, file_name_from_path,
};
use serde_json::{Value, json};

use crate::sim_web::SERVED_FROM;

/// How often the folder is looked at for changes, in seconds.
const LOOK_EVERY: f64 = 10.0;

/// What a question was for, kept until its answer comes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ask {
    Open,
    Library,
    Look,
    /// Read a design or another file, to open it.
    Read {
        path: String,
    },
    Sources,
    Write(WriteFor),
    /// Change the folder; the answer is its new list. With a file to open then.
    Tree,
    Setting {
        note: String,
    },
    Search,
}

/// Which save a write belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WriteFor {
    Design {
        tab_id: u64,
        save_id: u64,
    },
    Source {
        tab_id: u64,
        save_id: u64,
    },
    Layout {
        tab_id: u64,
        save_id: u64,
    },
    /// A file that must not exist yet; opened afterwards when `open`.
    New {
        open: bool,
    },
}

struct Write {
    purpose: WriteFor,
    /// Full path, and `text` or `data_base64` with what goes in it.
    files: Vec<(String, &'static str, String)>,
    replace: bool,
}

type Answers = Arc<Mutex<Vec<(Ask, Result<Value, String>)>>>;

/// Where answers arrive; it wakes the app.
#[derive(Clone, Default)]
pub(crate) struct AnswerBox {
    answers: Answers,
    ctx: Option<egui::Context>,
}

impl AnswerBox {
    pub(crate) fn put(&self, ask: Ask, answer: Result<Value, String>) {
        if let Ok(mut answers) = self.answers.lock() {
            answers.push((ask, answer));
        }
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
    }

    fn take(&self) -> Vec<(Ask, Result<Value, String>)> {
        self.answers
            .lock()
            .map(|mut answers| std::mem::take(&mut *answers))
            .unwrap_or_default()
    }
}

/// Sends one question: its name, its body, what it is for, and where the answer goes.
type Sender = Box<dyn Fn(&str, Value, Ask, AnswerBox)>;

pub struct ServedHost {
    origin: String,
    key: String,
    send: Sender,
    answers: AnswerBox,
    started: bool,
    /// The served folder, once it is open.
    root: Option<String>,
    /// Each file as it was when it was last read or written here.
    known: BTreeMap<String, String>,
    /// Files to open, one after the other.
    to_open: VecDeque<String>,
    opening: bool,
    /// The answer to the first question, the folder, is here.
    answered: bool,
    libraries_read: bool,
    writes: VecDeque<Write>,
    writing: bool,
    looking: bool,
    next_look: f64,
    /// Changes on the computer the user was told of.
    told: BTreeMap<String, String>,
    connected: bool,
    /// Files to open again after a reload, as the browser remembers them.
    reopen: Vec<String>,
}

impl ServedHost {
    pub(crate) fn new(origin: String, key: String, send: Sender) -> Self {
        Self {
            origin,
            key,
            send,
            answers: AnswerBox::default(),
            started: false,
            root: None,
            known: BTreeMap::new(),
            to_open: VecDeque::new(),
            opening: false,
            answered: false,
            libraries_read: false,
            writes: VecDeque::new(),
            writing: false,
            looking: false,
            next_look: 0.0,
            told: BTreeMap::new(),
            connected: true,
            reopen: Vec::new(),
        }
    }

    /// The host for a page that `lunarschem-cli serve` gave; `None` for the web app on its own.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn from_page(ctx: egui::Context) -> Option<Self> {
        let (origin, key) = fetch::page_mark()?;
        let (to, with) = (origin.clone(), key.clone());
        let send = move |op: &str, body: Value, ask: Ask, answers: AnswerBox| {
            fetch::post(
                format!("{to}/v1/workspace/{op}"),
                with.clone(),
                body,
                ask,
                answers,
            );
        };
        let mut host = Self::new(origin, key, Box::new(send));
        host.answers.ctx = Some(ctx);
        Some(host)
    }

    fn ask(&self, op: &str, body: Value, ask: Ask) {
        (self.send)(op, body, ask, self.answers.clone());
    }

    pub(crate) const fn is_started(&self) -> bool {
        self.started
    }

    /// Whether files are still on their way. What the browser remembers must wait for them, or a
    /// reload now would forget these tabs.
    pub(crate) fn is_opening(&self) -> bool {
        self.connected && (!self.answered || self.opening || !self.to_open.is_empty())
    }

    /// Start, once what the browser remembers is back: `reopen` are its files without changes.
    pub(crate) fn start(&mut self, ui: &mut LunarSchemUi, reopen: Vec<String>) {
        self.started = true;
        self.reopen = reopen;
        let _ = SERVED_FROM.set(self.origin.clone());
        let mut web = ui.web_sim.clone().unwrap_or_default();
        web.mode = WebSimBackendMode::LocalBridge;
        web.bridge_url.clone_from(&self.origin);
        web.bridge_token.clone_from(&self.key);
        web.served = true;
        ui.web_sim = Some(web);
        ui.request_test_sim_bridge();
        self.ask("open", json!({}), Ask::Open);
        self.ask("library", json!({}), Ask::Library);
    }

    fn rel<'a>(&self, path: &'a str) -> Option<&'a str> {
        path.strip_prefix(self.root.as_deref()?)?.strip_prefix('/')
    }

    fn full(&self, rel: &str) -> String {
        format!("{}/{rel}", self.root.as_deref().unwrap_or_default())
    }

    /// Whether the served folder is `root`; another open folder was picked in the browser.
    fn is_root(&self, root: &str) -> bool {
        self.root.as_deref() == Some(root)
    }

    /// Do what `request` asks when it is about the served folder; else give it back.
    pub(crate) fn take(
        &mut self,
        ui: &mut LunarSchemUi,
        request: PlatformRequest,
    ) -> Option<PlatformRequest> {
        match request {
            PlatformRequest::OpenRecent { id } if self.rel(&id).is_some() => self.open_file(id),
            PlatformRequest::OpenWorkspaceFile { root, rel_path }
                if self.is_root(&root)
                    && WorkspaceFileKind::classify(&rel_path) != WorkspaceFileKind::Config =>
            {
                self.open_file(self.full(&rel_path));
            }
            PlatformRequest::SaveFile {
                save_id,
                tab_id,
                path,
                text,
                sheets,
                replace,
                ..
            } if self.rel(&path).is_some() => {
                let mut files = vec![(path.clone(), "text", text)];
                for sheet in sheets {
                    match self.sheet_path(ui, tab_id, &path, &sheet) {
                        Ok(at) => files.push((at, "text", sheet.text)),
                        Err(why) => {
                            ui.abandon_save(tab_id, save_id);
                            ui.report_error(why);
                            return None;
                        }
                    }
                }
                self.write(Write {
                    purpose: WriteFor::Design { tab_id, save_id },
                    files,
                    replace,
                });
            }
            PlatformRequest::SaveSource {
                save_id,
                tab_id,
                path: Some(path),
                text,
                ..
            } if self.rel(&path).is_some() => self.write(Write {
                purpose: WriteFor::Source { tab_id, save_id },
                files: vec![(path, "text", text)],
                replace: false,
            }),
            PlatformRequest::SaveLayout {
                save_id,
                tab_id,
                path: Some(path),
                ..
            } if self.rel(&path).is_some() => match ui.layout_to_write(tab_id, save_id, &path) {
                Ok(bytes) => self.write(Write {
                    purpose: WriteFor::Layout { tab_id, save_id },
                    files: vec![(path, "data_base64", base64::encode(&bytes))],
                    replace: false,
                }),
                Err(why) => {
                    ui.abandon_layout_save(tab_id, save_id);
                    ui.report_error(why);
                }
            },
            PlatformRequest::SaveFileAsDialog {
                save_id,
                tab_id,
                suggested_name,
                ..
            }
            | PlatformRequest::SaveSource {
                save_id,
                tab_id,
                path: None,
                suggested_name,
                ..
            }
            | PlatformRequest::SaveLayout {
                save_id,
                tab_id,
                path: None,
                suggested_name,
            } if self.root.is_some() => ui.ask_save_name(tab_id, save_id, &suggested_name),
            PlatformRequest::SaveBlockSymbol {
                name,
                disk_path,
                text,
            } if self.root.is_some() => {
                let path = disk_path.filter(|path| self.rel(path).is_some());
                self.write(Write {
                    purpose: WriteFor::New { open: false },
                    files: vec![(path.unwrap_or_else(|| self.full(&name)), "text", text)],
                    replace: false,
                });
            }
            PlatformRequest::CreateWorkspaceFile {
                root,
                rel_path,
                kind,
            } if self.is_root(&root) => match new_file_text(&rel_path, kind) {
                Ok(text) => self.write(Write {
                    purpose: WriteFor::New { open: true },
                    files: vec![(self.full(&rel_path), "text", text)],
                    replace: false,
                }),
                Err(why) => ui.report_error(why),
            },
            PlatformRequest::CreateWorkspaceDir { root, rel_path } if self.is_root(&root) => {
                self.ask("mkdir", json!({ "path": rel_path }), Ask::Tree);
            }
            PlatformRequest::RenameWorkspaceEntry {
                root,
                old_rel,
                new_rel,
            } if self.is_root(&root) => {
                let body = json!({ "from": old_rel, "to": new_rel });
                self.ask("rename", body, Ask::Tree);
            }
            PlatformRequest::DuplicateWorkspaceFile {
                root,
                src_rel,
                dst_rel,
            } if self.is_root(&root) => {
                let body = json!({ "from": src_rel, "to": dst_rel });
                self.ask("duplicate", body, Ask::Tree);
            }
            PlatformRequest::DeleteWorkspaceEntry {
                root,
                rel_path,
                is_dir,
            } if self.is_root(&root) => {
                let body = json!({ "path": rel_path, "is_dir": is_dir });
                self.ask("delete", body, Ask::Tree);
            }
            PlatformRequest::SaveWorkspaceSetting {
                root,
                key,
                value,
                local,
            } if self.is_root(&root) => {
                if key.is_empty() {
                    ui.report_error("type the setting's name, for example pdk.corner");
                    return None;
                }
                let note = match &value {
                    Some(value) => format!("{key} = {value} saved"),
                    None => format!("{key} removed"),
                };
                let body = json!({ "key": key, "value": value, "local": local });
                self.ask("setting", body, Ask::Setting { note });
            }
            PlatformRequest::SearchWorkspace { root, query } if self.is_root(&root) => {
                self.ask("search", json!({ "query": query }), Ask::Search);
            }
            PlatformRequest::LoadHdlProject {
                dir,
                sources,
                include_dirs,
            } if self.root.is_some() => {
                let body = json!({ "dir": dir, "sources": sources, "include_dirs": include_dirs });
                self.ask("sources", body, Ask::Sources);
            }
            PlatformRequest::RefreshWorkspaceFiles { .. } if self.root.is_some() => {
                self.look(ui);
            }
            PlatformRequest::OpenWorkspace { root } if self.is_root(&root) => {
                self.ask("open", json!({}), Ask::Open);
            }
            PlatformRequest::OpenWorkspaceDialog | PlatformRequest::OpenWorkspace { .. } => {
                ui.report_error(
                    "This page shows the one folder that lunarschem-cli serve was started with. \
                     Start it again with another folder to work there.",
                );
            }
            // The browser remembers its own open files, and leaves the desktop app's alone.
            PlatformRequest::SaveWorkspaceSession { .. } => {}
            other => return Some(other),
        }
        None
    }

    /// The file an edited sheet of the design at `top` is saved to: the one it was read from, or a
    /// new one beside the design.
    fn sheet_path(
        &self,
        ui: &LunarSchemUi,
        tab_id: u64,
        top: &str,
        sheet: &SheetFile,
    ) -> Result<String, String> {
        if let Some(source) = ui.sheet_source(tab_id, &sheet.name) {
            return if self.rel(source).is_some() {
                Ok(source.to_owned())
            } else {
                Err(format!(
                    "{source} is outside the folder that is served, so it cannot be changed here"
                ))
            };
        }
        let name = sheet.name.trim().trim_start_matches("./");
        let plain = !name.is_empty()
            && !name.starts_with('/')
            && !name.contains(['\\', ':'])
            && name.split('/').all(|part| !matches!(part, "" | "." | ".."));
        let folder = top.rsplit_once('/').map_or("", |(folder, _)| folder);
        if plain {
            Ok(format!("{folder}/{name}"))
        } else {
            Err(format!(
                "cannot tell where to save the subcircuit sheet `{}`",
                sheet.name
            ))
        }
    }

    fn open_file(&mut self, path: String) {
        self.to_open.push_back(path);
        self.open_next();
    }

    /// Ask for the next file to open. Designs wait for the libraries their symbols are in.
    fn open_next(&mut self) {
        if self.opening || !self.libraries_read {
            return;
        }
        let Some(path) = self.to_open.pop_front() else {
            return;
        };
        self.opening = true;
        let op = if WorkspaceFileKind::classify(&path).is_design() {
            "design"
        } else {
            "file"
        };
        self.ask(op, json!({ "path": path }), Ask::Read { path });
    }

    fn write(&mut self, write: Write) {
        self.writes.push_back(write);
        self.write_next();
    }

    /// Writes go one after the other: the next must know the files as the one before left them.
    fn write_next(&mut self) {
        if self.writing {
            return;
        }
        let Some(write) = self.writes.pop_front() else {
            return;
        };
        self.writing = true;
        let files: Vec<Value> = write
            .files
            .into_iter()
            .map(|(path, kind, data)| {
                let known = match write.purpose {
                    WriteFor::New { .. } => None,
                    _ => self.known.get(&path),
                };
                json!({ "path": path, "known": known, kind: data })
            })
            .collect();
        let body = json!({ "files": files, "replace": write.replace });
        self.ask("write", body, Ask::Write(write.purpose));
    }

    fn look(&mut self, ui: &LunarSchemUi) {
        if self.looking {
            return;
        }
        self.looking = true;
        let paths: Vec<&String> = self
            .known
            .keys()
            .filter(|path| open_paths(ui).contains(path))
            .collect();
        self.ask("look", json!({ "paths": paths }), Ask::Look);
    }

    /// Look at the folder now and then. Returns the seconds to the next time.
    pub(crate) fn tick(&mut self, ui: &LunarSchemUi, now: f64) -> Option<f64> {
        self.root.as_ref()?;
        if now >= self.next_look {
            self.next_look = now + LOOK_EVERY;
            self.look(ui);
        }
        Some(self.next_look - now)
    }
}

/// The files of the open tabs.
fn open_paths(ui: &LunarSchemUi) -> Vec<String> {
    let designs = ui.tab_summaries().into_iter().filter_map(|t| t.source_path);
    let files = ui
        .file_tabs()
        .iter()
        .filter_map(|tab| tab.path().map(str::to_owned));
    let sources = ui.digital.files.iter().filter_map(|f| f.disk_path.clone());
    designs.chain(files).chain(sources).collect()
}

/// What a new file of `kind` holds.
fn new_file_text(rel_path: &str, kind: NewFileKind) -> Result<String, String> {
    let name = file_name_from_path(rel_path);
    let kind = match kind {
        NewFileKind::Schematic => "schematic",
        NewFileKind::Symbol => "symbol",
        NewFileKind::Verilog => return Ok(new_source_text(name)),
    };
    let format = lunarschem_ui_egui::infer_export_format(name);
    let mut session = Session::new();
    session
        .execute("doc.new", &json!({ "kind": kind, "name": name }))
        .and_then(|_| session.execute("doc.export", &json!({ "format": format })))
        .map_err(|e| e.to_string())?["text"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "the new file has no text".to_owned())
}
