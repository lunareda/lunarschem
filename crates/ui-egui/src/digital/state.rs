// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Digital panel holds: the Verilog and VHDL files a run compiles, the run
//! settings, and what the last check or run reported.
//!
//! The sources are the project's, not one schematic's, so they live beside the
//! tabs and stay when the document changes. A source is edited in a file tab, which
//! shows one entry of [`DigitalUiState::files`] ([`crate::digital::sources`]).

use std::collections::BTreeMap;
use std::ops::Range;

use lunarschem_engine::FileStamp;
use lunarschem_hdl::{Diagnostic, DumpFormat, MAX_RUN_FILES, MAX_SOURCE_BYTES, Severity};
use lunarschem_hdl::{HdlSyntax, Outline, outline};
use serde_json::{Map, Value, json};

use crate::digital::assist::{Completion, RenameDraft};
use crate::digital::layout_flow::LayoutFlowState;
use crate::digital::sources::with_stem_end;
use crate::digital::tests::TestList;
use crate::workspace::WorkspaceFileKind;

/// Which simulator a run asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DigitalSimChoice {
    /// The project's `[digital]` choice, else GHDL for VHDL and Icarus Verilog.
    #[default]
    Auto,
    Icarus,
    Verilator,
    Ghdl,
}

impl DigitalSimChoice {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Icarus, Self::Verilator, Self::Ghdl];

    /// The `simulator` parameter, or `None` for [`Self::Auto`].
    #[must_use]
    pub const fn id(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Icarus => Some("icarus"),
            Self::Verilator => Some("verilator"),
            Self::Ghdl => Some("ghdl"),
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Icarus => "Icarus",
            Self::Verilator => "Verilator",
            Self::Ghdl => "GHDL",
        }
    }
}

/// One open source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigitalFile {
    /// Stays the same when the file is saved under another name.
    pub(crate) id: u64,
    /// Project-relative path, as the simulator and its messages name it.
    pub path: String,
    pub text: String,
    /// The text before [`Self::replace_text`] changed it, until its editor keeps it as an undo step.
    pub(crate) undo_to: Option<String>,
    /// The text as last read or saved.
    pub saved: String,
    /// Where the file is on disk, when the host read it from there.
    pub disk_path: Option<String>,
    /// The file at `disk_path` as this text knows it.
    pub(crate) on_disk: Option<FileStamp>,
    /// Newer text found on disk while this file had unsaved edits.
    pub disk_text: Option<String>,
    /// One of the project's `[digital]` sources, which stays when its tab closes.
    pub(crate) in_project: bool,
    /// A source of another workspace whose tab stayed open when this one was opened. It is shown and
    /// edited, and no part of what is checked and run here.
    pub(crate) elsewhere: bool,
    /// What the text declares, and the text it was read from.
    pub(crate) outline: Outline,
    outline_key: Option<u64>,
}

/// The newest save of one source still waiting for the host's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingSourceSave {
    pub(crate) save_id: u64,
    /// Close the tab once this save is written.
    pub(crate) close: bool,
    /// What was handed to the host to write.
    pub(crate) text: String,
}

impl DigitalFile {
    /// Change the whole text from outside its editor, as one step that can be undone.
    pub(crate) fn replace_text(&mut self, text: String) {
        if text != self.text {
            let before = std::mem::replace(&mut self.text, text);
            self.undo_to.get_or_insert(before);
        }
    }

    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.text != self.saved
    }

    /// Verilog, VHDL, a Python test, or data that these read: what the simulators and the lists of
    /// sources get. Any other text, such as a SPICE netlist, is only shown and edited.
    #[must_use]
    pub fn is_source(&self) -> bool {
        let extension = self.path.rsplit_once('.').map_or("", |(_, ext)| ext);
        self.in_project
            || WorkspaceFileKind::classify(&self.path) == WorkspaceFileKind::Hdl
            || ["hex", "mem", "dat"]
                .iter()
                .any(|data| extension.eq_ignore_ascii_case(data))
    }

    pub(crate) fn syntax(&self) -> HdlSyntax {
        if self.is_source() {
            HdlSyntax::for_path(&self.path)
        } else if WorkspaceFileKind::classify(&self.path) == WorkspaceFileKind::Model {
            HdlSyntax::Spice
        } else {
            HdlSyntax::Text
        }
    }

    #[must_use]
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// `text` is what the file holds now. Unsaved edits stay, and the new text is held for Reload.
    pub(crate) fn take_disk_text(&mut self, text: String) {
        if text != self.text && self.is_dirty() {
            self.disk_text = (text != self.saved).then_some(text);
            return;
        }
        self.text.clone_from(&text);
        self.saved = text;
        self.disk_text = None;
    }
}

/// Where the last check or run stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DigitalRunStatus {
    #[default]
    Idle,
    Running {
        run_id: u64,
        tab_id: u64,
        lint: bool,
    },
    Finished {
        summary: String,
        ok: bool,
    },
    Failed(String),
}

/// A module the sources define, for the top picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleEntry {
    pub name: String,
    pub testbench: bool,
    /// The file it is in, as the listing names it.
    pub path: String,
    /// The modules it has instances of.
    pub uses: Vec<String>,
}

/// State of the Digital panel.
#[derive(Debug, Clone, Default)]
pub struct DigitalUiState {
    pub files: Vec<DigitalFile>,
    /// The file last shown, which commands without a file of their own act on.
    pub active: usize,
    pub(crate) next_file_id: u64,
    /// Saves under way, by the tab of the file.
    pub(crate) saves: BTreeMap<u64, PendingSourceSave>,
    pub simulator: DigitalSimChoice,
    /// `None` runs the one testbench the sources hold.
    pub top: Option<String>,
    pub dump: DumpFormat,
    /// Run length, such as `10u` or `250ns`; empty runs to `$finish`.
    pub end_time: String,
    /// Let the design run programs and reach files outside the project.
    pub trusted: bool,
    pub status: DigitalRunStatus,
    pub diagnostics: Vec<Diagnostic>,
    pub log: String,
    /// The host can start the simulators (the desktop app).
    pub runs_available: bool,
    pub next_run_id: u64,
    /// Modules found in the sources, read again when the text changes.
    pub modules: Vec<ModuleEntry>,
    pub modules_error: Option<String>,
    pub(crate) modules_key: Option<u64>,
    /// A selection (char range) to make in the shown file on the next frame.
    pub select: Option<(usize, usize)>,
    /// The file and line (from 1) the last jump went to.
    pub last_jump: Option<(String, u32)>,
    /// Text the find box looks for in the shown file.
    pub find: String,
    /// The last find match, as a char index in the shown file.
    pub(crate) find_at: Option<usize>,
    /// What Replace puts in the place of a match.
    pub(crate) replace: String,
    /// Find and replace are shown in the source tab.
    pub(crate) find_open: bool,
    /// Put the cursor into the find box on the next frame.
    pub(crate) find_focus: bool,
    /// What the last replace did.
    pub(crate) find_note: String,
    /// The names offered at the cursor.
    pub(crate) completion: Option<Completion>,
    pub(crate) rename: Option<RenameDraft>,
    /// What the last rename or jump did, shown under the text.
    pub(crate) editor_note: String,
    /// The module that all the others are in, which a layout is made of.
    pub design_top: Option<String>,
    /// The run settings are unfolded in the panel.
    pub settings_open: bool,
    /// The character that the menu of the text is about.
    pub(crate) menu_at: usize,
    /// Give the text the keys again on the next frame.
    pub(crate) refocus: bool,
    /// Keys that came in one frame with the text before them, and wait for the next one.
    pub(crate) later_keys: Vec<egui::Event>,
    /// The selected characters of the text in front.
    pub(crate) selected: Range<usize>,
    /// What the last click in a finished layout was on.
    pub(crate) in_layout: super::links::NamedInLayout,
    /// Do not check the sources while they are typed.
    pub no_live_check: bool,
    /// When the text last changed, on the clock of the UI, until it was checked.
    pub(crate) typed_at: Option<f64>,
    /// An undo (`false`) or redo asked for outside the text field, which keeps the steps.
    pub(crate) step: Option<bool>,
    /// The check under way was started by typing, not by the user.
    pub(crate) quiet_check: bool,
    pub show_log: bool,
    /// The module "Make Symbol" uses; `None` takes the first that is not a testbench.
    pub symbol_module: Option<String>,
    /// Compile the open schematic with the sources; `None` does when it has blocks.
    pub include_schematic: Option<bool>,
    /// The testbenches and what they came to.
    pub tests: TestList,
    /// The run under way compiles the open schematic, so its waveform belongs there.
    pub(crate) run_in_schematic: bool,
    /// Making a layout from the sources.
    pub layout: LayoutFlowState,
    /// A file and line (from 1) to show once the host has read the file.
    pub pending_reveal: Option<(String, u32)>,
    /// The project folder whose sources were asked for.
    pub(crate) project: Option<String>,
    /// They were asked for because one of them was opened, so they are only listed.
    pub(crate) project_beside: bool,
    /// The simulation that starts once the host has read the sources of its blocks.
    pub(crate) run_when_read: Option<RunWhenRead>,
}

/// A simulation that waits for the sources of its blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunWhenRead {
    /// The tab of its schematic.
    pub tab_id: u64,
    /// All enabled corners, not one run.
    pub corners: bool,
}

/// What the editor keeps for the text of one side, when two sources are shown side by side.
#[derive(Debug, Clone, Default)]
pub(crate) struct PaneState {
    active: usize,
    select: Option<(usize, usize)>,
    selected: Range<usize>,
    find_at: Option<usize>,
    find_open: bool,
    find_note: String,
    completion: Option<Completion>,
    rename: Option<RenameDraft>,
    editor_note: String,
    find_focus: bool,
    refocus: bool,
    step: Option<bool>,
}

impl DigitalUiState {
    /// Put the state of the side in use away in `other`, and take what is there.
    pub(crate) fn swap_pane(&mut self, other: &mut PaneState) {
        use std::mem::swap;
        swap(&mut self.active, &mut other.active);
        swap(&mut self.select, &mut other.select);
        swap(&mut self.selected, &mut other.selected);
        swap(&mut self.find_at, &mut other.find_at);
        swap(&mut self.find_open, &mut other.find_open);
        swap(&mut self.find_note, &mut other.find_note);
        swap(&mut self.completion, &mut other.completion);
        swap(&mut self.rename, &mut other.rename);
        swap(&mut self.editor_note, &mut other.editor_note);
        swap(&mut self.find_focus, &mut other.find_focus);
        swap(&mut self.refocus, &mut other.refocus);
        swap(&mut self.step, &mut other.step);
    }

    #[must_use]
    pub fn active_file(&self) -> Option<&DigitalFile> {
        self.files.get(self.active)
    }

    pub fn active_file_mut(&mut self) -> Option<&mut DigitalFile> {
        self.files.get_mut(self.active)
    }

    /// Whether a check or run that the user started is under way.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.status, DigitalRunStatus::Running { .. }) && !self.quiet_check
    }

    /// Forget what the last check, run and tests said, as when another project is opened. One that is
    /// under way still reports.
    pub(crate) fn forget_reports(&mut self) {
        if matches!(self.status, DigitalRunStatus::Running { .. }) {
            return;
        }
        self.status = DigitalRunStatus::Idle;
        self.diagnostics.clear();
        self.log.clear();
        self.tests.results.clear();
    }

    pub(crate) fn file_by_id(&self, id: u64) -> Option<&DigitalFile> {
        self.files.iter().find(|f| f.id == id)
    }

    pub(crate) fn file_by_id_mut(&mut self, id: u64) -> Option<&mut DigitalFile> {
        self.files.iter_mut().find(|f| f.id == id)
    }

    /// Add `text` as `path` and make it the active file. A file that is there already takes the
    /// text like a change on disk: its unsaved edits stay.
    pub fn add_file(
        &mut self,
        path: &str,
        text: String,
        disk_path: Option<String>,
    ) -> Result<usize, String> {
        let mut path = clean_path(path)?;
        if text.len() > MAX_SOURCE_BYTES {
            return Err(format!("{path} is larger than 16 MiB"));
        }
        let same = |f: &DigitalFile| match (&f.disk_path, &disk_path) {
            (Some(open), Some(new)) => open == new,
            _ => f.path == path,
        };
        if let Some(index) = self.files.iter().position(same) {
            if let Some(file) = self.files.get_mut(index) {
                file.take_disk_text(text);
                if disk_path.is_some() {
                    file.disk_path = disk_path;
                }
            }
            self.active = index;
            return Ok(index);
        }
        if self.files.len() >= MAX_RUN_FILES {
            return Err(format!("at most {MAX_RUN_FILES} files can be open"));
        }
        // Another file of the same name, from another folder, is named with its folder.
        path = self
            .name_with_folder(&path, disk_path.as_deref(), None)
            .ok_or_else(|| format!("another file called {path} is open"))?;
        let id = self.next_file_id;
        self.next_file_id = self.next_file_id.saturating_add(1);
        self.files.push(DigitalFile {
            id,
            path,
            saved: text.clone(),
            text,
            undo_to: None,
            disk_path,
            on_disk: None,
            disk_text: None,
            in_project: false,
            elsewhere: false,
            outline: Outline::default(),
            outline_key: None,
        });
        self.active = self.files.len().saturating_sub(1);
        Ok(self.active)
    }

    /// `path`, or when a file is called that, `path` behind as many folders of `disk_path` as make it another
    /// name. The file `id` itself may have it. `None` when there are not enough folders.
    pub(crate) fn name_with_folder(
        &self,
        path: &str,
        disk_path: Option<&str>,
        id: Option<u64>,
    ) -> Option<String> {
        let place = disk_path.unwrap_or_default().replace('\\', "/");
        // Those in `path` already are not added again: `other/rtl/top.v`, not `rtl/rtl/top.v`.
        let own = place
            .strip_suffix(path)
            .filter(|before| before.ends_with('/'));
        let mut folders = own
            .map_or(place.as_str(), |before| before)
            .rsplit('/')
            .skip(1);
        let mut path = path.to_owned();
        while self
            .files
            .iter()
            .any(|f| f.path == path && Some(f.id) != id)
        {
            let folder = folders.next().filter(|folder| !folder.is_empty())?;
            path = format!("{folder}/{path}");
        }
        Some(path)
    }

    /// Call the file at `index` `path`, as the project in use does. Another file called that, of another project,
    /// takes another name, or a run would take it for the project's own. It keeps its text and its tab.
    pub(crate) fn give_path(&mut self, index: usize, path: &str) {
        let Ok(path) = clean_path(path) else {
            return;
        };
        if self.files.get(index).is_none_or(|f| f.path == path) {
            return;
        }
        while let Some(other) = self.files.iter().position(|f| f.path == path) {
            let disk_path = self.files.get(other).and_then(|f| f.disk_path.as_deref());
            let name = self.name_with_folder(&path, disk_path, None);
            let name = name.unwrap_or_else(|| {
                let mut names = (2..).map(|n| with_stem_end(&path, &format!(" {n}")));
                let unused = names.find(|name| self.files.iter().all(|f| f.path != *name));
                unused.unwrap_or_default()
            });
            if let Some(file) = self.files.get_mut(other) {
                file.path = name;
            }
        }
        if let Some(file) = self.files.get_mut(index) {
            file.path = path;
        }
    }

    /// Start a new Verilog file with an empty testbench.
    pub fn new_file(&mut self) -> Result<usize, String> {
        let mut n = 1usize;
        let path = loop {
            let candidate = if n == 1 {
                "testbench.v".to_owned()
            } else {
                format!("testbench_{n}.v")
            };
            if !self.files.iter().any(|f| f.path == candidate) {
                break candidate;
            }
            n = n.saturating_add(1);
        };
        let module = path.trim_end_matches(".v");
        let text = format!(
            "`timescale 1ns/1ps\n\nmodule {module};\n  initial begin\n    #10 $finish;\n  end\nendmodule\n"
        );
        let index = self.add_file(&path, String::new(), None)?;
        if let Some(file) = self.files.get_mut(index) {
            file.text = text;
        }
        Ok(index)
    }

    /// Take the file `id` out of the sources.
    pub(crate) fn remove_file(&mut self, id: u64) {
        if let Some(index) = self.files.iter().position(|f| f.id == id) {
            self.files.remove(index);
            if self.active >= index && self.active > 0 {
                self.active -= 1;
            }
        }
    }

    /// The files that are sources, without the texts that are only shown and those of another workspace.
    pub(crate) fn sources(&self) -> impl Iterator<Item = &DigitalFile> {
        let files = self.files.iter();
        files.filter(|file| file.is_source() && !file.elsewhere)
    }

    #[must_use]
    pub fn has_sources(&self) -> bool {
        self.sources().next().is_some()
    }

    /// The `files` parameter of the `hdl.*` commands.
    #[must_use]
    pub fn files_param(&self) -> Value {
        Value::Array(
            self.sources()
                .map(|f| json!({ "path": f.path, "text": f.text }))
                .collect(),
        )
    }

    /// The parameters of a check or run with these settings.
    pub fn run_params(&self) -> Result<Value, String> {
        let mut params = Map::new();
        params.insert("files".to_owned(), self.files_param());
        if let Some(id) = self.simulator.id() {
            params.insert("simulator".to_owned(), json!(id));
        }
        if let Some(top) = &self.top {
            params.insert("top".to_owned(), json!(top));
        }
        params.insert("dump".to_owned(), json!(self.dump.id()));
        if let Some(seconds) = parse_run_time(&self.end_time)? {
            params.insert("end_time".to_owned(), json!(seconds));
        }
        params.insert("trusted".to_owned(), json!(self.trusted));
        Ok(Value::Object(params))
    }

    /// A key that changes when any source text or path does.
    #[must_use]
    pub(crate) fn sources_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for file in self.sources() {
            file.path.hash(&mut hasher);
            file.text.hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Read again what each source declares, when its text changed.
    pub(crate) fn refresh_outlines(&mut self) {
        use std::hash::{Hash, Hasher};
        for file in &mut self.files {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (&file.path, &file.text).hash(&mut hasher);
            let key = Some(hasher.finish());
            if file.outline_key != key {
                file.outline = outline(file.syntax(), &file.text);
                file.outline_key = key;
            }
        }
    }

    /// The file and line a message points at, matching its path to an open file.
    #[must_use]
    pub fn diagnostic_target(&self, diagnostic: &Diagnostic) -> Option<(usize, u32)> {
        let line = diagnostic.line?;
        let index = self.find_file(diagnostic.file.as_deref()?)?;
        Some((index, line.max(1)))
    }

    /// The open file a path names: the same path, a path ending in it, or the one
    /// open file with that name.
    #[must_use]
    pub fn find_file(&self, named: &str) -> Option<usize> {
        let named = named.replace('\\', "/");
        self.files
            .iter()
            .position(|f| f.path == named)
            .or_else(|| {
                self.files
                    .iter()
                    .position(|f| named.ends_with(&format!("/{}", f.path)))
            })
            .or_else(|| {
                let base = named.rsplit('/').next().unwrap_or(&named);
                let mut same = self
                    .files
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| f.file_name() == base);
                match (same.next(), same.next()) {
                    (Some((i, _)), None) => Some(i),
                    _ => None,
                }
            })
    }

    /// Show `line` (from 1) of the open file `path` names. `false` when none is open.
    pub fn reveal_line(&mut self, path: &str, line: u32) -> bool {
        let Some(index) = self.find_file(path) else {
            return false;
        };
        self.active = index;
        self.find_at = None;
        if let Some(file) = self.files.get(index) {
            let line = line.max(1);
            let start = line_start_char(&file.text, line);
            self.select = Some((start, start));
            self.last_jump = Some((file.path.clone(), line));
        }
        true
    }

    /// Show the file and line `diagnostic` points at. `false` when it points nowhere open.
    pub fn jump_to(&mut self, diagnostic: &Diagnostic) -> bool {
        let Some((index, line)) = self.diagnostic_target(diagnostic) else {
            return false;
        };
        self.active = index;
        if let Some(file) = self.files.get(index) {
            let start = line_start_char(&file.text, line);
            self.select = Some((start, start));
            self.last_jump = Some((file.path.clone(), line));
        }
        true
    }

    /// Select the next match of the find text in the shown file, wrapping at the end.
    /// Case is ignored. `false` when there is no match.
    pub fn find_next(&mut self) -> bool {
        let needle: Vec<char> = self.find.chars().flat_map(char::to_lowercase).collect();
        let Some(file) = self.files.get(self.active) else {
            return false;
        };
        if needle.is_empty() {
            return false;
        }
        let hay: Vec<char> = file.text.chars().flat_map(char::to_lowercase).collect();
        if hay.len() != file.text.chars().count() {
            // A letter whose lower case is longer would shift the indices.
            return false;
        }
        let from = self.find_at.map_or(0, |at| at + 1);
        let matches_at = |i: usize| hay.get(i..i + needle.len()) == Some(needle.as_slice());
        let found = (from..hay.len())
            .find(|&i| matches_at(i))
            .or_else(|| (0..from.min(hay.len())).find(|&i| matches_at(i)));
        match found {
            Some(at) => {
                self.find_at = Some(at);
                self.select = Some((at, at + needle.len()));
                true
            }
            None => {
                self.find_at = None;
                false
            }
        }
    }

    /// Replace the match found last in the shown file, and find the next one.
    pub(crate) fn replace_match(&mut self) {
        self.find_note.clear();
        let length = self.find.chars().count();
        if let Some(at) = self.find_at
            && let Some(file) = self.files.get_mut(self.active)
        {
            let byte = |index: usize| {
                let mut chars = file.text.char_indices().map(|(byte, _)| byte);
                chars.nth(index).unwrap_or(file.text.len())
            };
            let range = byte(at)..byte(at.saturating_add(length));
            let same = file.text.get(range.clone()).map(str::to_lowercase);
            if same == Some(self.find.to_lowercase()) {
                let mut text = file.text.clone();
                text.replace_range(range, &self.replace);
                file.replace_text(text);
                // Go on after what was just put in, which may hold the text looked for.
                let last = at.saturating_add(self.replace.chars().count());
                self.find_at = last.checked_sub(1);
            }
        }
        self.find_next();
    }

    /// Replace every match in the shown file. Returns how many there were.
    pub(crate) fn replace_all(&mut self) -> usize {
        self.find_at = None;
        let needle = self.find.to_lowercase();
        let Some(file) = self
            .files
            .get_mut(self.active)
            .filter(|_| !needle.is_empty())
        else {
            return 0;
        };
        let lower = file.text.to_lowercase();
        if lower.len() != file.text.len() {
            // A letter whose lower case is longer would shift the places.
            let count = file.text.matches(&self.find).count();
            file.replace_text(file.text.replace(&self.find, &self.replace));
            return count;
        }
        let mut out = String::with_capacity(file.text.len());
        let mut done = 0usize;
        let mut count = 0usize;
        for (at, _) in lower.match_indices(&needle) {
            let Some(before) = file.text.get(done..at) else {
                continue;
            };
            out.push_str(before);
            out.push_str(&self.replace);
            done = at.saturating_add(needle.len());
            count = count.saturating_add(1);
        }
        out.push_str(file.text.get(done..).unwrap_or_default());
        file.replace_text(out);
        count
    }

    /// The lines (from 1) of open file `index` that the last messages point at.
    #[must_use]
    pub fn line_marks(&self, index: usize) -> Vec<(u32, Severity)> {
        self.diagnostics
            .iter()
            .filter_map(|d| match self.diagnostic_target(d) {
                Some((i, line)) if i == index => Some((line, d.severity)),
                _ => None,
            })
            .collect()
    }

    /// The file at `disk_path` changed on disk. A file with no unsaved edits takes
    /// the new text; one with edits keeps them and holds the new text for Reload.
    /// `false` when no open file is at that path.
    pub fn changed_on_disk(&mut self, disk_path: &str, text: String) -> bool {
        let Some(file) = self
            .files
            .iter_mut()
            .find(|f| f.disk_path.as_deref() == Some(disk_path))
        else {
            return false;
        };
        file.take_disk_text(text);
        true
    }

    /// Take the disk's newer text in the shown file, dropping its edits.
    pub fn reload_from_disk(&mut self) {
        if let Some(file) = self.active_file_mut()
            && let Some(text) = file.disk_text.take()
        {
            file.text.clone_from(&text);
            file.saved = text;
        }
    }

    /// Error and warning counts of the last check or run.
    #[must_use]
    pub fn counts(&self) -> (usize, usize) {
        let errors = self
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count();
        let warnings = self
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count();
        (errors, warnings)
    }
}

/// A project-relative path with `/` separators, refused when it climbs out.
fn clean_path(path: &str) -> Result<String, String> {
    let path = path.trim().replace('\\', "/");
    let path = path.trim_start_matches("./").to_owned();
    if path.is_empty()
        || path.starts_with('/')
        || path.split('/').any(|part| part == ".." || part.is_empty())
    {
        return Err(format!("`{path}` is not a path inside the project"));
    }
    Ok(path)
}

/// The char index where line `line` (from 1) starts in `text`.
#[must_use]
pub fn line_start_char(text: &str, line: u32) -> usize {
    let wanted = usize::try_from(line.saturating_sub(1)).unwrap_or(usize::MAX);
    if wanted == 0 {
        return 0;
    }
    let mut seen = 0usize;
    for (chars, ch) in text.chars().enumerate() {
        if ch == '\n' {
            seen += 1;
            if seen == wanted {
                return chars + 1;
            }
        }
    }
    text.chars().count()
}

/// Seconds from a run length such as `10u`, `250 ns`, `1.5ms` or `2e-6`. Empty is `None`.
pub fn parse_run_time(text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let split = text
        .char_indices()
        .find(|&(i, c)| {
            !(c.is_ascii_digit()
                || c == '.'
                || ((c == 'e' || c == 'E')
                    && text.get(i + 1..).is_some_and(|rest| {
                        rest.starts_with(|n: char| n.is_ascii_digit() || n == '-' || n == '+')
                    }))
                || ((c == '-' || c == '+') && i > 0))
        })
        .map_or(text.len(), |(i, _)| i);
    let number: f64 = text
        .get(..split)
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("`{text}` is not a time"))?;
    let unit = text.get(split..).unwrap_or("").trim();
    let unit = unit.strip_suffix('s').unwrap_or(unit);
    let scale = match unit {
        "" => 1.0,
        "m" => 1e-3,
        "u" | "µ" => 1e-6,
        "n" => 1e-9,
        "p" => 1e-12,
        "f" => 1e-15,
        _ => return Err(format!("`{text}` is not a time (try 10u or 250ns)")),
    };
    let seconds = number * scale;
    if !(seconds.is_finite() && seconds > 0.0) {
        return Err("the run time must be above 0".to_owned());
    }
    Ok(Some(seconds))
}

#[cfg(test)]
mod tests;
