// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Digital panel holds: the open Verilog and VHDL files, the run
//! settings, and what the last check or run reported.
//!
//! The sources are the project's, not one schematic's, so they live beside the
//! tabs and stay open when the document changes.

use ferroschem_hdl::{Diagnostic, DumpFormat, MAX_RUN_FILES, MAX_SOURCE_BYTES, Severity};
use serde_json::{Map, Value, json};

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
    /// Project-relative path, as the simulator and its messages name it.
    pub path: String,
    pub text: String,
    /// The text as last read or saved.
    pub saved: String,
    /// Where the file is on disk, when the host read it from there.
    pub disk_path: Option<String>,
    /// Newer text found on disk while this file had unsaved edits.
    pub disk_text: Option<String>,
}

impl DigitalFile {
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.text != self.saved
    }

    #[must_use]
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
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
}

/// State of the Digital panel.
#[derive(Debug, Clone, Default)]
pub struct DigitalUiState {
    pub files: Vec<DigitalFile>,
    pub active: usize,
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
    pub show_log: bool,
    /// The module "Make Symbol" uses; `None` takes the first that is not a testbench.
    pub symbol_module: Option<String>,
    /// Compile the open schematic with the sources; `None` does when it has blocks.
    pub include_schematic: Option<bool>,
    /// A file and line (from 1) to show once the host has read the file.
    pub pending_reveal: Option<(String, u32)>,
}

impl DigitalUiState {
    #[must_use]
    pub fn active_file(&self) -> Option<&DigitalFile> {
        self.files.get(self.active)
    }

    pub fn active_file_mut(&mut self) -> Option<&mut DigitalFile> {
        self.files.get_mut(self.active)
    }

    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.status, DigitalRunStatus::Running { .. })
    }

    /// Open `text` as `path`, replacing a file already open at that path, and show it.
    pub fn add_file(
        &mut self,
        path: &str,
        text: String,
        disk_path: Option<String>,
    ) -> Result<usize, String> {
        let path = clean_path(path)?;
        if text.len() > MAX_SOURCE_BYTES {
            return Err(format!("{path} is larger than 16 MiB"));
        }
        let file = DigitalFile {
            path: path.clone(),
            saved: text.clone(),
            text,
            disk_path,
            disk_text: None,
        };
        let index = if let Some(i) = self.files.iter().position(|f| f.path == path) {
            if let Some(slot) = self.files.get_mut(i) {
                *slot = file;
            }
            i
        } else {
            if self.files.len() >= MAX_RUN_FILES {
                return Err(format!("at most {MAX_RUN_FILES} files can be open"));
            }
            self.files.push(file);
            self.files.len().saturating_sub(1)
        };
        self.active = index;
        Ok(index)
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

    /// Close the file at `index`; the one before it is shown.
    pub fn close_file(&mut self, index: usize) {
        if index < self.files.len() {
            self.files.remove(index);
            if self.active >= index && self.active > 0 {
                self.active -= 1;
            }
        }
    }

    /// The `files` parameter of the `hdl.*` commands.
    #[must_use]
    pub fn files_param(&self) -> Value {
        Value::Array(
            self.files
                .iter()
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
        for file in &self.files {
            file.path.hash(&mut hasher);
            file.text.hash(&mut hasher);
        }
        hasher.finish()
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
        if text == file.text {
            file.saved = text;
            file.disk_text = None;
        } else if file.is_dirty() {
            file.disk_text = Some(text);
        } else {
            file.text.clone_from(&text);
            file.saved = text;
            file.disk_text = None;
        }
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
