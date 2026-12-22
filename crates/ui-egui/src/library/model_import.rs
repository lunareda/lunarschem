// SPDX-License-Identifier: GPL-3.0-or-later
//! Bringing a component model file into the library: the steps behind the
//! Import Model File dialog.
//!
//! The host reads the file the user picked and hands it over whole. Every
//! step is an engine command (`model.inspect`, `model.validate`,
//! `model.validate.judge`, `model.import`), so the dialog can do nothing the
//! commands do not. A model's test circuit runs on the same simulator as a
//! normal run (installed ngspice on desktop, the in-browser simulator or the
//! bridge on the web).
//!
//! Imported files are kept by the host and replayed into every document's
//! library, so a model imported once is there in every tab and after a restart.

use serde_json::{Map, Value, json};

use crate::app::FerroSchemUi;
use crate::app::tabs::{PlatformRequest, TabSlot};
use crate::app::types::SimDelivery;
use crate::components::toast::Severity;
pub(crate) use crate::library::model_includes::IncludeSources;
use ferroschem_engine::Session;
use ferroschem_sim::install_guide::is_ngspice_missing;

/// The largest file a host should hand over; the engine applies its own,
/// smaller limits to what it reads out of it.
pub const MAX_MODEL_PICK_BYTES: u64 = 32 * 1024 * 1024;

/// File name endings offered by the file picker.
pub const MODEL_FILE_EXTENSIONS: &[&str] = &[
    "lib", "mod", "model", "cir", "sub", "sp", "spi", "spice", "inc", "ckt", "txt", "zip",
];

/// How long a model's test circuit may run.
const TEST_TIMEOUT_MS: u64 = 20_000;

/// Pin roles offered for a subcircuit's pins, as `model.validate` names them.
pub(crate) const PIN_ROLES: &[(&str, &str)] = &[
    ("in_plus", "Non-inverting input"),
    ("in_minus", "Inverting input"),
    ("output", "Output"),
    ("supply_pos", "Positive supply"),
    ("supply_neg", "Negative supply"),
    ("ground", "Ground"),
    ("reg_in", "Regulator input"),
    ("adjust", "Adjust"),
    ("enable", "Enable"),
    ("anode", "Anode"),
    ("cathode", "Cathode"),
    ("gate", "Gate"),
    ("drain", "Drain"),
    ("source", "Source"),
    ("base", "Base"),
    ("collector", "Collector"),
    ("emitter", "Emitter"),
    ("unknown", "Other"),
];

/// A model file kept in the Downloaded library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedModelImport {
    /// The library folder under `downloaded/`.
    pub library: String,
    pub file_name: String,
    pub bytes: Vec<u8>,
    /// The `model.import` options the user chose: section, approvals, models,
    /// pin roles and where the file came from, as a JSON object. Never the file itself.
    pub options: String,
}

impl SavedModelImport {
    /// Put this import into `session`'s library.
    ///
    /// # Errors
    /// The engine's message when the file no longer imports.
    pub fn apply_to(&self, session: &mut Session) -> Result<Value, String> {
        let mut params = content_params(&self.file_name, &self.bytes)?;
        if let Ok(Value::Object(options)) = serde_json::from_str::<Value>(&self.options) {
            for (k, v) in options {
                params.insert(k.clone(), v.clone());
            }
        }
        params.insert("apply".into(), Value::Bool(true));
        session
            .execute("model.import", &Value::Object(params))
            .map_err(|e| e.to_string())
    }
}

/// Where the model's test circuit stands.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum ModelTest {
    #[default]
    NotRun,
    Running {
        run_id: u64,
        bench: Value,
    },
    /// `model.validate.judge`'s verdict.
    Done(Value),
    Failed(String),
    /// The test could not start because this computer has no ngspice: the
    /// dialog shows how to install it.
    NgspiceMissing,
}

/// The Import Model File dialog's state.
#[derive(Debug, Clone, Default)]
pub struct ModelImportState {
    pub(crate) open: bool,
    pub(crate) file_name: String,
    pub(crate) bytes: Vec<u8>,
    /// `model.inspect`'s answer.
    pub(crate) inspect: Value,
    /// Which file of an archive.
    pub(crate) file: usize,
    pub(crate) section: Option<String>,
    pub(crate) entry: usize,
    pub(crate) all_entries: bool,
    pub(crate) approve_all: bool,
    /// One role per pin of the chosen entry.
    pub(crate) roles: Vec<String>,
    pub(crate) library: String,
    pub(crate) test: ModelTest,
    /// `model.import`'s preview, shown before anything changes.
    pub(crate) preview: Option<Value>,
    pub(crate) error: Option<String>,
    /// Where the file came from, recorded with the import; `None` for a file
    /// the user picked.
    pub(crate) source: Option<Value>,
    /// Where the model's includes are looked for, and what the user allowed or added.
    pub(crate) includes: IncludeSources,
}

/// The `text` or `archive_base64` parameter for `bytes`.
pub(crate) fn content_params(file_name: &str, bytes: &[u8]) -> Result<Map<String, Value>, String> {
    let mut params = Map::new();
    params.insert("file_name".into(), Value::String(file_name.to_owned()));
    if bytes.starts_with(b"PK\x03\x04") {
        params.insert(
            "archive_base64".into(),
            Value::String(ferroschem_engine::base64::encode(bytes)),
        );
    } else {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| format!("{file_name} is not a text model file or a zip"))?;
        params.insert("text".into(), Value::String(text.to_owned()));
    }
    Ok(params)
}

fn file_stem(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    base.rsplit_once('.')
        .map_or(base, |(stem, _)| stem)
        .to_owned()
}

impl ModelImportState {
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn files(&self) -> &[Value] {
        self.inspect
            .get("files")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn current_file(&self) -> Option<&Value> {
        self.files().get(self.file)
    }

    pub(crate) fn entries(&self) -> &[Value] {
        self.current_file()
            .and_then(|f| f.get("entries"))
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn current_entry(&self) -> Option<&Value> {
        self.entries().get(self.entry)
    }

    pub(crate) fn entry_name(&self) -> Option<&str> {
        self.current_entry()
            .and_then(|e| e.get("name"))
            .and_then(Value::as_str)
    }

    /// True for a subcircuit, whose pins need roles.
    pub(crate) fn entry_is_subckt(&self) -> bool {
        self.current_entry()
            .and_then(|e| e.get("kind"))
            .and_then(Value::as_str)
            == Some("subckt")
    }

    fn is_archive(&self) -> bool {
        self.bytes.starts_with(b"PK\x03\x04")
    }

    /// Choose the file, section and model shown first, and their pin roles.
    pub(crate) fn pick_entry(&mut self, entry: usize) {
        self.entry = entry;
        self.roles = self
            .current_entry()
            .and_then(|e| e.get("pins"))
            .and_then(Value::as_array)
            .map(|pins| {
                pins.iter()
                    .map(|p| {
                        p.get("role")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                            .to_owned()
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.test = ModelTest::NotRun;
        self.preview = None;
        self.error = None;
    }

    pub(crate) fn pick_file(&mut self, file: usize) {
        self.file = file;
        self.section = self
            .current_file()
            .and_then(|f| f.get("lib_sections"))
            .and_then(Value::as_array)
            .and_then(|s| s.first())
            .and_then(Value::as_str)
            .map(str::to_owned);
        self.pick_entry(0);
    }

    /// The file and how to read it: the parameters every step shares.
    fn base_params(&self) -> Result<Map<String, Value>, String> {
        let mut params = content_params(&self.file_name, &self.bytes)?;
        if self.is_archive()
            && let Some(name) = self
                .current_file()
                .and_then(|f| f.get("file_name"))
                .and_then(Value::as_str)
        {
            params.insert("member".into(), Value::String(name.to_owned()));
        }
        params.extend(self.choices());
        params.extend(self.includes.params());
        Ok(params)
    }

    /// The user's choices that do not depend on the step.
    fn choices(&self) -> Map<String, Value> {
        let mut params = Map::new();
        if let Some(section) = &self.section {
            params.insert("lib_section".into(), Value::String(section.clone()));
        }
        if self.approve_all {
            params.insert("approve_all".into(), Value::Bool(true));
        }
        params
    }

    /// `model.import`'s options, without the file: what is kept and replayed.
    pub(crate) fn import_options(&self) -> Value {
        let mut options = self.choices();
        if self.is_archive()
            && let Some(name) = self
                .current_file()
                .and_then(|f| f.get("file_name"))
                .and_then(Value::as_str)
        {
            options.insert("member".into(), Value::String(name.to_owned()));
        }
        options.insert("library".into(), Value::String(self.library.clone()));
        if let Some(name) = self.entry_name() {
            if !self.all_entries {
                options.insert("entries".into(), json!([name]));
            }
            if self.entry_is_subckt() {
                options.insert("roles".into(), json!({ name: self.roles }));
            }
        }
        options.insert(
            "source".into(),
            self.source
                .clone()
                .unwrap_or_else(|| json!({ "requested_by": "user" })),
        );
        Value::Object(options)
    }
}

impl FerroSchemUi {
    /// Ask the host for a model file to import.
    pub fn request_import_model_file(&mut self) {
        self.platform_requests
            .push(PlatformRequest::OpenModelFileDialog);
    }

    /// The host read `bytes` from the file the user picked: look at it and
    /// open the dialog.
    pub fn deliver_model_file(&mut self, file_name: &str, bytes: Vec<u8>) {
        self.deliver_model_file_from(file_name, bytes, None);
    }

    /// As [`Self::deliver_model_file`], with the folder the file is in (desktop),
    /// where its includes are looked for. While the dialog waits for a file that
    /// an include or a missing model needs, the file goes to that instead.
    pub fn deliver_model_file_from(
        &mut self,
        file_name: &str,
        bytes: Vec<u8>,
        dir: Option<String>,
    ) {
        if self.model_import.open && self.model_import.includes.awaiting_file {
            self.add_model_include_file(file_name, &bytes);
            return;
        }
        if file_name.to_ascii_lowercase().ends_with(".va") {
            self.report_error(format!(
                "`{file_name}` is a Verilog-A model. Compile it with the command \
                 `sim.veriloga.compile`, which makes a symbol for it"
            ));
            return;
        }
        self.open_model_import(file_name, bytes, dir, None);
    }

    /// Look at `bytes` and open the dialog on them, with the folder they are in
    /// (desktop) and where they came from (`None` for a file the user picked).
    pub(crate) fn open_model_import(
        &mut self,
        file_name: &str,
        bytes: Vec<u8>,
        dir: Option<String>,
        source: Option<Value>,
    ) {
        let mut state = ModelImportState {
            file_name: file_name.to_owned(),
            library: file_stem(file_name),
            bytes,
            source,
            includes: IncludeSources::new(dir, self.model_search_dirs()),
            ..ModelImportState::default()
        };
        let inspected = content_params(file_name, &state.bytes).and_then(|mut params| {
            params.extend(state.includes.params());
            self.session
                .execute("model.inspect", &Value::Object(params))
                .map_err(|e| e.to_string())
        });
        match inspected {
            Ok(result) => {
                state.inspect = result;
                if state.files().is_empty() {
                    self.report_error(format!("{file_name} holds no model files"));
                    return;
                }
                state.pick_file(0);
                state.open = true;
                self.model_import = state;
            }
            Err(e) => self.report_error(format!("Could not read {file_name}: {e}")),
        }
    }

    /// Close the dialog without importing.
    pub fn close_model_import(&mut self) {
        self.model_import = ModelImportState::default();
    }

    /// Build the chosen model's test circuit and run it on the host's simulator.
    pub fn start_model_test(&mut self) {
        let state = &self.model_import;
        let Some(entry) = state.entry_name().map(str::to_owned) else {
            return;
        };
        let built = state.base_params().and_then(|mut params| {
            params.insert("entry".into(), Value::String(entry));
            if state.entry_is_subckt() {
                params.insert("roles".into(), json!(state.roles));
            }
            params.insert("run".into(), Value::Bool(false));
            self.session
                .execute("model.validate", &Value::Object(params))
                .map_err(|e| e.to_string())
        });
        let bench = match built {
            Ok(out) => out.get("bench").cloned().unwrap_or(Value::Null),
            Err(e) => {
                self.model_import.test = ModelTest::Failed(e);
                return;
            }
        };
        let Some(deck) = bench.get("deck").and_then(Value::as_str).map(str::to_owned) else {
            self.model_import.test = ModelTest::Failed("no test circuit was built".into());
            return;
        };
        let run_id = self.take_sim_run_id();
        self.platform_requests.push(PlatformRequest::RunSimulation {
            run_id,
            tab_id: self.active_tab_id,
            deck,
            timeout_ms: TEST_TIMEOUT_MS,
            working_dir: None,
            spiceinit: None,
            spiceinit_wasm: None,
            cosim: None,
        });
        self.model_import.test = ModelTest::Running { run_id, bench };
    }

    /// True when `run_id` is the model's test circuit.
    #[must_use]
    pub fn is_model_test_run(&self, run_id: u64) -> bool {
        matches!(self.model_import.test, ModelTest::Running { run_id: id, .. } if id == run_id)
    }

    /// Judge the test circuit's results.
    pub(crate) fn finish_model_test(&mut self, outcome: Result<SimDelivery, String>) {
        let ModelTest::Running { bench, .. } = std::mem::take(&mut self.model_import.test) else {
            return;
        };
        let params = match outcome {
            Ok(d) => json!({
                "bench": bench,
                "raw_base64": ferroschem_engine::base64::encode(&d.raw_bytes),
                "log": d.log,
            }),
            // The simulator did not run: nothing to judge.
            Err(e) => {
                self.model_import.test = if is_ngspice_missing(&e) {
                    ModelTest::NgspiceMissing
                } else {
                    ModelTest::Failed(e)
                };
                return;
            }
        };
        self.model_import.test = match self.session.execute("model.validate.judge", &params) {
            Ok(out) => ModelTest::Done(out.get("verdict").cloned().unwrap_or(Value::Null)),
            Err(e) => ModelTest::Failed(e.to_string()),
        };
    }

    /// Show what importing would add, without changing anything.
    pub fn preview_model_import(&mut self) {
        let state = &self.model_import;
        let params = state.base_params().map(|mut params| {
            if let Value::Object(options) = state.import_options() {
                params.extend(options);
            }
            params
        });
        let result = params.and_then(|params| {
            self.session
                .execute("model.import", &Value::Object(params))
                .map_err(|e| e.to_string())
        });
        match result {
            Ok(preview) => {
                self.model_import.preview = Some(preview);
                self.model_import.error = None;
            }
            Err(e) => self.model_import.error = Some(e),
        }
    }

    /// Import as previewed, into every open document, and have the host keep the file.
    pub fn apply_model_import(&mut self) {
        let state = &self.model_import;
        let mut first = SavedModelImport {
            library: state.library.clone(),
            file_name: state.file_name.clone(),
            bytes: state.bytes.clone(),
            options: state.import_options_reading_disk().to_string(),
        };
        let result = match first.apply_to(&mut self.session) {
            Ok(result) => result,
            Err(e) => {
                self.model_import.error = Some(e);
                return;
            }
        };
        // Keep the included files' text, so the import loads again after a
        // restart, in the web app, or once those files have moved.
        first.options = self.model_import.import_options_kept(&result).to_string();
        let saved = first;
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot {
                // Same file, same engine: what imported here imports there.
                let _ = saved.apply_to(&mut tab.session);
                tab.cached_revision = None;
            }
        }
        // Another import into the same library replaces it.
        self.downloaded_models
            .retain(|m| !(m.library == saved.library && m.file_name == saved.file_name));
        self.downloaded_models.push(saved);
        self.platform_requests
            .push(PlatformRequest::StoreDownloadedModels {
                models: self.downloaded_models.clone(),
            });
        let count = result
            .get("symbols")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        let library = self.model_import.library.clone();
        self.close_model_import();
        self.toasts.push(
            Severity::Success,
            format!(
                "Imported {count} part{} into Downloaded › {library}",
                if count == 1 { "" } else { "s" }
            ),
        );
    }

    /// The models the host kept: put them into every document's library.
    pub fn restore_downloaded_models(&mut self, models: Vec<SavedModelImport>) {
        let mut problems = Vec::new();
        for model in &models {
            if let Err(e) = model.apply_to(&mut self.session) {
                problems.push(format!("{}: {e}", model.file_name));
            }
            for slot in &mut self.tabs {
                if let TabSlot::Inactive(tab) = slot {
                    let _ = model.apply_to(&mut tab.session);
                    tab.cached_revision = None;
                }
            }
        }
        self.downloaded_models = models;
        if !problems.is_empty() {
            self.report_error(format!(
                "Some downloaded models could not be loaded: {}",
                problems.join("; ")
            ));
        }
    }

    /// The models kept in the Downloaded library.
    #[must_use]
    pub fn downloaded_models(&self) -> &[SavedModelImport] {
        &self.downloaded_models
    }

    /// Put the kept models into a new document's library.
    pub(crate) fn seed_downloaded_models(&self, session: &mut Session) {
        for model in &self.downloaded_models {
            let _ = model.apply_to(session);
        }
    }
}

#[cfg(test)]
#[path = "model_import/tests.rs"]
mod tests;
