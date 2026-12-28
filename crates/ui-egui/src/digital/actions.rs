// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Digital panel asks of the host, and what the host sends back.
//!
//! A check or run is prepared here with `Session::hdl_prepare`, the same
//! request `hdl.lint` and `hdl.sim.run` build, and started by the host on a
//! worker of its own, so the editor keeps drawing while the simulator works.

use lunarschem_hdl::{HdlOutput, Severity};
use serde_json::{Value, json};

use crate::app::LunarSchemUi;
use crate::app::tabs::{PlatformRequest, file_name_from_path};
use crate::components::panel::PanelId;
use crate::digital::state::{DigitalRunStatus, ModuleEntry, RunWhenRead};

/// What a web page tells a user who asks for a run there.
pub const RUNS_NEED_HOST: &str = "Digital runs in the browser need the Local Bridge: start \
     `lunarschem-cli sim-bridge` and choose Local Bridge in the simulation settings";

/// A file the host read for the Digital panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedHdlFile {
    /// Project-relative path, or the file's name when it has no project.
    pub path: String,
    pub text: String,
    /// Where the host read it, so it can be saved back.
    pub disk_path: Option<String>,
}

impl LunarSchemUi {
    /// Tell the panel whether the host can start the digital simulators.
    pub fn set_digital_runs_available(&mut self, available: bool) {
        self.digital.runs_available = available;
    }

    /// Ask the host for files to open.
    pub fn request_open_hdl_files(&mut self) {
        self.platform_requests
            .push(PlatformRequest::OpenHdlFilesDialog);
    }

    /// The folder of the loaded `lunarschem.toml`, when the document has a project.
    #[must_use]
    pub fn project_folder(&self) -> Option<String> {
        self.session
            .project_loaded_sources()
            .iter()
            .find(|src| {
                src.rsplit(['/', '\\'])
                    .next()
                    .is_some_and(|name| name == "lunarschem.toml" || name == "ferroschem.toml")
            })
            .map(|src| {
                let cut = src.rfind(['/', '\\']).unwrap_or(0);
                src.get(..cut).unwrap_or("").to_owned()
            })
            .filter(|dir| !dir.is_empty())
    }

    /// Ask the host to read the sources the project's `[digital]` patterns pick.
    pub fn request_load_project_hdl(&mut self) {
        let digital = &self.session.project_config().digital;
        let Some(dir) = self.session.digital_folder() else {
            self.digital.status = DigitalRunStatus::Failed(
                "Open a schematic from a project with a lunarschem.toml first".to_owned(),
            );
            return;
        };
        if digital.sources.is_empty() {
            self.digital.status = DigitalRunStatus::Failed(
                "The project's lunarschem.toml lists no [digital] sources".to_owned(),
            );
            return;
        }
        let request = PlatformRequest::LoadHdlProject {
            dir,
            sources: digital.sources.clone(),
            include_dirs: digital.include_dirs.clone(),
        };
        self.digital.project = self.session.digital_folder();
        self.digital.project_beside = false;
        self.platform_requests.push(request);
    }

    /// Read the other sources of the project, once, when one of them is opened: a check, a
    /// definition and a rename need them all.
    pub(crate) fn load_project_beside(&mut self) {
        let dir = self.session.digital_folder();
        let listed = !self.session.project_config().digital.sources.is_empty();
        // The browser has no project folder to read.
        if !listed || self.in_browser_only() || dir.is_none() || dir == self.digital.project {
            return;
        }
        self.request_load_project_hdl();
        self.digital.project_beside = true;
    }

    /// In the web app of a computer: ask it for the sources of the blocks in the deck that could not be
    /// prepared, and run once they are here. Returns whether they were asked for.
    pub(crate) fn run_with_sources_of_host(&mut self, corners: bool) -> bool {
        // Asked for already, and the run still misses one.
        if self.web_sim.is_none() || self.in_browser_only() || self.digital.run_when_read.is_some()
        {
            return false;
        }
        let sources = self.session.unread_block_sources();
        let Some(dir) = self
            .session
            .digital_folder()
            .filter(|_| !sources.is_empty())
        else {
            return false;
        };
        self.digital.run_when_read = Some(RunWhenRead {
            tab_id: self.active_tab_id,
            corners,
        });
        let include_dirs = self.session.project_config().digital.include_dirs.clone();
        self.platform_requests
            .push(PlatformRequest::LoadHdlProject {
                dir,
                sources,
                include_dirs,
            });
        true
    }

    /// The host could not read the sources it was asked for.
    pub fn hdl_project_unread(&mut self) {
        self.digital.run_when_read = None;
        self.digital.project_beside = false;
    }

    /// Check the sources (`lint`) or run the testbench with the panel's settings.
    pub fn run_hdl(&mut self, lint: bool) {
        if !self.digital.is_running() {
            self.start_hdl(lint, false);
        }
    }

    /// Run from the editor or the top bar: the testbench in the file in front, when there is one,
    /// and otherwise the one last chosen.
    pub(crate) fn run_testbench_in_front(&mut self) {
        self.refresh_hdl_modules();
        self.open_panel(PanelId::Digital);
        let path = self.front_source().and_then(|tab| self.source_file(tab));
        if let Some(file) = path.filter(|file| file.elsewhere) {
            let text = format!(
                "{} is from another workspace: open that one to run it",
                file_name_from_path(&file.path)
            );
            self.digital.status = DigitalRunStatus::Failed(text);
            return;
        }
        if let Some(path) = path.map(|file| file.path.clone()) {
            let digital = &self.digital;
            let here = |name: &String| {
                let mut modules = digital.modules.iter();
                *name == path || modules.any(|m| m.testbench && m.path == path && m.name == *name)
            };
            // One of several in the file stays chosen.
            let chosen = digital.top.as_ref().is_some_and(here);
            let found = self.hdl_tests().into_iter().find(here);
            if !chosen && let Some(name) = found {
                self.digital.top = Some(name);
            }
        }
        self.run_hdl(false);
    }

    /// See [`Self::run_hdl`]. A `quiet` check was started by typing: it says nothing when it cannot
    /// run, and gives way to what the user starts.
    pub(crate) fn start_hdl(&mut self, lint: bool, quiet: bool) {
        self.stop_hdl();
        self.start_run(lint, quiet, None);
    }

    /// [`Self::start_hdl`] with nothing under way, for the testbench `top` when one is named.
    pub(super) fn start_run(&mut self, lint: bool, quiet: bool, top: Option<String>) {
        if !self.digital.runs_available {
            self.digital.status = DigitalRunStatus::Failed(RUNS_NEED_HOST.to_owned());
            return;
        }
        let request = self.digital.run_params().and_then(|mut params| {
            if let Some(top) = top {
                params["top"] = json!(top);
            }
            let params = self.with_schematic(params);
            self.session
                .hdl_prepare(&params, !lint)
                .map_err(|e| e.to_string())
        });
        let request = match request {
            Ok(request) => request,
            Err(message) => {
                if !quiet {
                    self.digital.status = DigitalRunStatus::Failed(message);
                }
                return;
            }
        };
        let test = request.python_test.clone().or_else(|| request.top.clone());
        self.digital.tests.running = test
            .filter(|_| !lint)
            .map(|test| (test, self.digital.sources_key()));
        self.digital.run_in_schematic = self.hdl_includes_schematic();
        self.digital.quiet_check = quiet;
        self.digital.next_run_id = self.digital.next_run_id.wrapping_add(1);
        let run_id = self.digital.next_run_id;
        let tab_id = self.active_tab_id;
        self.digital.status = DigitalRunStatus::Running {
            run_id,
            tab_id,
            lint,
        };
        if !quiet && !self.digital.tests.is_batch() {
            self.digital.diagnostics.clear();
        }
        self.platform_requests.push(PlatformRequest::RunHdl {
            run_id,
            tab_id,
            lint,
            request: Box::new(request),
        });
    }

    /// Stop the check or run under way.
    pub fn stop_hdl(&mut self) {
        self.digital.tests.stop();
        if let DigitalRunStatus::Running { run_id, .. } = self.digital.status {
            self.platform_requests
                .push(PlatformRequest::CancelHdl { run_id });
            self.digital.status = DigitalRunStatus::Finished {
                summary: "Stopped".to_owned(),
                ok: false,
            };
            if std::mem::take(&mut self.digital.quiet_check) {
                self.digital.status = DigitalRunStatus::Idle;
            }
        }
    }

    /// What a check or run started with [`PlatformRequest::RunHdl`] came to. A run that
    /// was stopped or replaced is ignored. The waveform opens in a tab of its own, or with the
    /// schematic when that was part of the run. A failed testbench has one too.
    pub fn deliver_hdl_result(
        &mut self,
        run_id: u64,
        tab_id: u64,
        lint: bool,
        outcome: Result<HdlOutput, String>,
    ) {
        if !matches!(self.digital.status, DigitalRunStatus::Running { run_id: id, .. } if id == run_id)
        {
            return;
        }
        let output = match outcome {
            Ok(output) => output,
            Err(message) if self.digital.quiet_check => {
                self.digital.no_live_check = true;
                self.digital.editor_note = format!("Checks while typing are off: {message}");
                self.digital.status = DigitalRunStatus::Idle;
                return;
            }
            Err(message) => {
                self.digital.status = DigitalRunStatus::Failed(message.clone());
                self.keep_failure(message);
                self.go_on_with_tests();
                return;
            }
        };
        let ran = self
            .digital
            .tests
            .running
            .as_ref()
            .map(|(name, _)| name.clone());
        if !lint {
            self.keep_test_result(&output);
        }
        let errors = output
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count();
        let warnings = output
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count();
        let what = if lint { "Check" } else { "Run" };
        let mut summary = if output.ok {
            format!("{what} finished in {} ms", output.duration_ms)
        } else {
            format!("{what} failed")
        };
        if let Some(stop) = &output.stop {
            summary.push_str(&format!(" ({stop})"));
        }
        summary.push_str(&format!(
            ": {errors} error{}, {warnings} warning{}",
            plural(errors),
            plural(warnings)
        ));
        if output.cache_hit {
            summary.push_str(", built earlier");
        }
        let no_signals = !lint && lunarschem_engine::is_empty_dump(&output.dump_bytes);
        if no_signals {
            summary.push_str("; the design has no signals to record");
        }
        self.digital.status = DigitalRunStatus::Finished {
            summary,
            ok: output.ok,
        };
        self.digital.diagnostics = output.diagnostics;
        self.digital.log = output.log;
        if self.digital.tests.is_batch() {
            self.go_on_with_tests();
            return;
        }
        if lint {
            return;
        }
        if no_signals || output.stop.is_some() || output.dump_bytes.is_empty() {
            // Without a waveform the panel is the only place that says what came of the run.
            self.open_panel(PanelId::Digital);
        } else {
            let extension = output.dump_format.map_or("vcd", |f| f.id());
            let stem = ran.unwrap_or_else(|| "digital".to_owned());
            let stem = stem.rsplit('/').next().unwrap_or(&stem);
            let name = format!("{}.{extension}", stem.trim_end_matches(".py"));
            if self.digital.run_in_schematic {
                self.deliver_raw_import_to(tab_id, &name, &output.dump_bytes, false, None);
            } else {
                self.open_waveform_bytes(&name, &output.dump_bytes);
            }
            // The waveform is what was asked for, and the full-size panel would hide it.
            let here = !self.digital.run_in_schematic || self.active_tab_id() == tab_id;
            if here && self.active_panel_tab() == Some(PanelId::Digital) {
                self.show_document_view();
            }
        }
    }

    /// Read the modules the sources define again, when their text changed.
    pub(crate) fn refresh_hdl_modules(&mut self) {
        let key = self.digital.sources_key();
        if self.digital.modules_key == Some(key) {
            return;
        }
        self.digital.modules_key = Some(key);
        self.digital.modules.clear();
        self.digital.design_top = None;
        self.digital.modules_error = None;
        self.digital.tests.python.clear();
        if !self.digital.has_sources() {
            self.digital.top = None;
            self.digital.tests.results.clear();
            return;
        }
        let params = json!({ "files": self.digital.files_param() });
        match self.session.execute("hdl.sources.list", &params) {
            Ok(listed) => {
                let mut problems = Vec::new();
                for source in listed["sources"].as_array().into_iter().flatten() {
                    if let Some(error) = source["error"].as_str() {
                        problems.push(format!(
                            "{}: {error}",
                            source["path"].as_str().unwrap_or("?")
                        ));
                    }
                    for module in source["modules"].as_array().into_iter().flatten() {
                        if let Some(name) = module["name"].as_str() {
                            self.digital.modules.push(ModuleEntry {
                                name: name.to_owned(),
                                testbench: module["testbench"].as_bool().unwrap_or(false),
                                path: source["path"].as_str().unwrap_or_default().to_owned(),
                                uses: module["uses"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(|name| name.as_str().map(str::to_owned))
                                    .collect(),
                            });
                        }
                    }
                }
                self.digital.design_top = listed["top"].as_str().map(str::to_owned);
                let python = listed["python_tests"].as_array().into_iter().flatten();
                let python = python.filter_map(|path| path.as_str().map(str::to_owned));
                self.digital.tests.python = python.collect();
                if !problems.is_empty() {
                    self.digital.modules_error = Some(problems.join("; "));
                }
            }
            Err(e) => self.digital.modules_error = Some(e.to_string()),
        }
        // Drop results and a top choice for modules or test files that are gone.
        self.digital.tests.results.retain(|name, _| {
            self.digital.modules.iter().any(|m| &m.name == name)
                || self.digital.tests.python.contains(name)
        });
        if let Some(top) = &self.digital.top
            && !self.digital.modules.iter().any(|m| &m.name == top)
            && !self.digital.tests.python.contains(top)
        {
            self.digital.top = None;
        }
    }

    /// The `hdl.sources.list` answer for the open files, for a script or test.
    pub fn hdl_sources_listing(&mut self) -> Result<Value, String> {
        let params = json!({ "files": self.digital.files_param() });
        self.session
            .execute("hdl.sources.list", &params)
            .map_err(|e| e.to_string())
    }
}

const fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}
