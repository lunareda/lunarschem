// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of testbenches in the Digital panel: which passed, which failed and why, and running
//! them all one after another.

use std::collections::{BTreeMap, VecDeque};

use egui::Ui;
use lunarschem_hdl::{Diagnostic, HdlOutput, Severity, TestCase};

use crate::app::LunarSchemUi;
use crate::components::button::UiButton;
use crate::components::panel::PanelFrame;
use crate::components::section::Section;
use crate::components::select_list::{ListRow, list_row};
use crate::digital::state::DigitalRunStatus;
use crate::style::icons::IconId;

/// What the last run of one testbench came to.
#[derive(Debug, Clone, Default)]
pub struct TestResult {
    pub ok: bool,
    pub duration_ms: u64,
    pub diagnostics: Vec<Diagnostic>,
    /// The tests of a Python file.
    pub cases: Vec<TestCase>,
    log: String,
    /// The sources it ran with, as [`DigitalUiState::sources_key`] names them.
    ///
    /// [`DigitalUiState::sources_key`]: crate::digital::state::DigitalUiState
    sources: u64,
}

/// The testbenches' results, and the runs still to come.
#[derive(Debug, Clone, Default)]
pub struct TestList {
    /// Python files with tests among the sources.
    pub python: Vec<String>,
    /// By testbench module, or by Python file.
    pub results: BTreeMap<String, TestResult>,
    closed: bool,
    queue: VecDeque<String>,
    /// Every testbench is run: this many, and what they said so far.
    batch: Option<(usize, usize)>,
    /// The testbench that runs now, and the sources it was started with.
    pub(crate) running: Option<(String, u64)>,
}

impl TestList {
    /// Whether one after another is run, where no waveform is shown.
    #[must_use]
    pub const fn is_batch(&self) -> bool {
        self.batch.is_some()
    }

    pub(crate) fn stop(&mut self) {
        self.queue.clear();
        self.batch = None;
        self.running = None;
    }
}

/// `61 ms`, `1.8 s`.
fn duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        #[allow(clippy::cast_precision_loss)]
        let seconds = ms as f64 / 1000.0;
        format!("{seconds:.1} s")
    }
}

impl TestResult {
    /// `passed, 61 ms`, or what went wrong first.
    fn note(&self) -> String {
        if self.ok {
            let cases = match self.cases.len() {
                0 => String::new(),
                1 => "1 test, ".to_owned(),
                n => format!("{n} tests, "),
            };
            return format!("passed, {cases}{}", duration(self.duration_ms));
        }
        let first = self
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error);
        first.map_or_else(
            || "failed".to_owned(),
            |error| format!("failed: {}", error.message),
        )
    }
}

impl LunarSchemUi {
    /// The testbench modules, then the Python tests.
    #[must_use]
    pub fn hdl_tests(&self) -> Vec<String> {
        let modules = self.digital.modules.iter();
        let benches = modules.filter(|m| m.testbench).map(|m| m.name.clone());
        benches.chain(self.digital.tests.python.clone()).collect()
    }

    /// Run every testbench, one after another.
    pub fn run_all_tests(&mut self) {
        if self.digital.is_running() {
            return;
        }
        let tests = self.hdl_tests();
        self.digital.tests.stop();
        self.digital.diagnostics.clear();
        self.digital.tests.batch = Some((tests.len(), 0));
        self.digital.tests.queue = tests.into();
        self.run_next_test();
    }

    /// Start the next testbench of the queue. One that cannot start has failed.
    fn run_next_test(&mut self) {
        while let Some(name) = self.digital.tests.queue.pop_front() {
            self.start_run(false, false, Some(name.clone()));
            let message = match &self.digital.status {
                DigitalRunStatus::Running { .. } => return,
                DigitalRunStatus::Failed(message) => message.clone(),
                _ => String::new(),
            };
            let sources = self.digital.sources_key();
            self.digital.tests.running = Some((name, sources));
            self.keep_failure(message);
        }
        let Some((all, passed)) = self.digital.tests.batch.take() else {
            return;
        };
        self.digital.status = DigitalRunStatus::Finished {
            summary: format!("{passed} of {all} testbenches passed"),
            ok: passed == all,
        };
    }

    /// The testbench under way could not be run.
    pub(crate) fn keep_failure(&mut self, message: String) {
        let diagnostic = Diagnostic {
            file: None,
            line: None,
            column: None,
            severity: Severity::Error,
            code: None,
            message,
        };
        self.keep_test_result(&HdlOutput {
            diagnostics: vec![diagnostic],
            ..HdlOutput::default()
        });
    }

    /// Keep what the testbench under way came to, and go on to the next one.
    pub(crate) fn keep_test_result(&mut self, output: &HdlOutput) {
        let tests = &mut self.digital.tests;
        let Some((name, sources)) = tests.running.take() else {
            return;
        };
        tests.results.insert(
            name,
            TestResult {
                ok: output.ok,
                duration_ms: output.duration_ms,
                diagnostics: output.diagnostics.clone(),
                cases: output.tests.clone(),
                log: output.log.clone(),
                sources,
            },
        );
        if let Some((_, passed)) = &mut tests.batch {
            *passed = passed.saturating_add(usize::from(output.ok));
        }
    }

    /// After a testbench ended: the next one, when all are run.
    pub(crate) fn go_on_with_tests(&mut self) {
        if !self.digital.tests.is_batch() {
            return;
        }
        self.run_next_test();
        if !self.digital.tests.is_batch() {
            let results = &self.digital.tests.results;
            let failed = results.values().filter(|result| !result.ok);
            let messages = failed.flat_map(|result| result.diagnostics.clone());
            self.digital.diagnostics = messages.collect();
        }
    }

    /// Choose the testbench `name`, and show what its last run said.
    pub fn show_test(&mut self, name: &str) {
        self.digital.top = Some(name.to_owned());
        if let Some(result) = self.digital.tests.results.get(name) {
            self.digital.diagnostics.clone_from(&result.diagnostics);
            self.digital.log.clone_from(&result.log);
        }
    }
}

pub(super) fn show(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let names = ui_state.hdl_tests();
    if names.is_empty() {
        return;
    }
    let theme = *frame.theme;
    let sources = ui_state.digital.sources_key();
    let digital = &ui_state.digital;
    let (available, busy) = (digital.runs_available, digital.is_running());
    let running = digital.tests.running.as_ref().map(|(name, _)| name.clone());
    let mut open = !digital.tests.closed;
    let mut run_all = None;
    let mut chosen = None;
    Section::new("Tests", &mut open).count(names.len()).show(
        ui,
        &theme,
        |ui| {
            let button = UiButton::new()
                .icon(IconId::Play)
                .label("Run All")
                .tooltip("Run every testbench, one after another")
                .enabled(available && !busy)
                .show(ui, &theme);
            run_all = Some(button);
        },
        |ui| {
            for (index, name) in names.iter().enumerate() {
                let result = digital.tests.results.get(name);
                let mut note = match result {
                    _ if running.as_ref() == Some(name) => "running".to_owned(),
                    Some(result) => result.note(),
                    None => "not run".to_owned(),
                };
                if result.is_some_and(|result| result.sources != sources) {
                    note.push_str(" (the sources changed since)");
                }
                let icon = match result {
                    Some(result) if result.ok => Some(IconId::Check),
                    Some(_) => Some(IconId::Close),
                    None => None,
                };
                let row = ListRow::new(name).icon(icon).trailing(&note);
                let row = list_row(ui, &row, digital.top.as_ref() == Some(name), &theme);
                if row.clicked() {
                    chosen = Some(name.clone());
                }
                frame
                    .layout
                    .register_rect(format!("digital.test.{index}"), row.rect);
            }
        },
    );
    ui_state.digital.tests.closed = !open;
    if let Some(button) = run_all {
        frame.layout.register_rect("digital.run_all", button.rect);
        if button.clicked() {
            ui_state.run_all_tests();
        }
    }
    if let Some(name) = chosen {
        ui_state.show_test(&name);
    }
}
