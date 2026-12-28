// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Layout Checks panel asks of the host, and what the host sends back.
//!
//! A check is prepared here with `Session::verify_prepare`, the same preparation the
//! `verify.*` commands make, and run by the host on a worker of its own, so the editor keeps
//! drawing while Magic, KLayout or Netgen works. The host hands the result back to
//! [`LunarSchemUi::deliver_layout_check`], which keeps it in the session of the tab that started
//! the run, exactly as the command would.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use lunarlayout_verify::{CellLibraries, ToolHost, VerifyError};
use lunarschem_engine::{EngineError, RemoteRun, VerifyDone, VerifyRun};

use crate::app::LunarSchemUi;
use crate::app::file_tabs::FileTab;
use crate::app::file_tabs::FileTabKind;
use crate::app::tabs::{PlatformRequest, file_name_from_path};
use crate::components::panel::PanelId;
use crate::components::toast::Severity;
use crate::layout_checks::cells::LayoutCells;
use crate::layout_checks::open_layouts::LayoutOwner;
use crate::layout_checks::state::{
    CheckFailure, CheckPage, CheckStatus, LayoutTool, ShowOn, read_drc, read_lvs, read_pex,
};

/// What a web page tells a user who asks for a layout check there without the Local Bridge.
pub const CHECKS_NEED_BRIDGE: &str = "Layout checks run Magic, KLayout and Netgen, which a \
     browser cannot start by itself. Run `lunarschem-cli sim-bridge` on the computer that has them, \
     then choose Local Bridge in Preferences > Simulation. The desktop app needs no bridge.";

/// A prepared check, handed to the host in [`PlatformRequest::RunLayoutCheck`].
///
/// The host takes the run out once with [`Self::take`], or [`Self::take_remote`] in the browser; a
/// request that is cloned shares it.
#[derive(Clone)]
pub struct PreparedCheck(Arc<Mutex<Option<CheckRun>>>);

/// Where the tools of a check are.
enum CheckRun {
    Here(Box<VerifyRun>),
    Bridge(Box<RemoteRun>),
}

impl PreparedCheck {
    #[must_use]
    pub fn new(run: VerifyRun) -> Self {
        Self(Arc::new(Mutex::new(Some(CheckRun::Here(Box::new(run))))))
    }

    /// A check for the Local Bridge.
    #[must_use]
    pub fn remote(run: RemoteRun) -> Self {
        Self(Arc::new(Mutex::new(Some(CheckRun::Bridge(Box::new(run))))))
    }

    fn take_any(&self) -> Option<CheckRun> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// The run, the first time it is asked for.
    #[must_use]
    pub fn take(&self) -> Option<VerifyRun> {
        match self.take_any()? {
            CheckRun::Here(run) => Some(*run),
            CheckRun::Bridge(_) => None,
        }
    }

    /// The run for the Local Bridge, the first time it is asked for.
    #[must_use]
    pub fn take_remote(&self) -> Option<RemoteRun> {
        match self.take_any()? {
            CheckRun::Bridge(run) => Some(*run),
            CheckRun::Here(_) => None,
        }
    }
}

impl fmt::Debug for PreparedCheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PreparedCheck")
    }
}

impl PartialEq for PreparedCheck {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PreparedCheck {}

/// The programs a check can use, for the host to set.
pub struct LayoutToolHost(pub Option<Arc<dyn ToolHost>>);

impl fmt::Debug for LayoutToolHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() {
            "LayoutToolHost(set)"
        } else {
            "LayoutToolHost(none)"
        })
    }
}

impl Clone for LayoutToolHost {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

/// What a run without a layout says, before any tool is started.
pub const NO_LAYOUT_YET: &str =
    "Choose a layout first: type the path of a .gds or .mag file, or press Open...";

/// The same in the browser, which has no paths.
const NO_LAYOUT_YET_WEB: &str = "Open a layout first: press Open... and pick a .gds file.";

/// Sort an engine error into the panel's words.
fn failure(error: &EngineError) -> CheckFailure {
    match error {
        EngineError::Verify(VerifyError::ToolMissing(m)) => {
            CheckFailure::ToolMissing(format!("{m}. Install it, then run again"))
        }
        EngineError::Verify(e @ VerifyError::Timeout { .. }) => CheckFailure::Timeout(format!(
            "{e}. Nothing was checked to the end, so there is no result. Raise the time limit \
             and run again"
        )),
        EngineError::Verify(VerifyError::WhichPdk(names)) => CheckFailure::WhichPdk(names.clone()),
        other => CheckFailure::Other(other.to_string()),
    }
}

impl LunarSchemUi {
    /// Let the panel start Magic, KLayout and Netgen through `host`, or say it cannot (`None`).
    pub fn set_layout_tool_host(&mut self, host: Option<Arc<dyn ToolHost>>) {
        self.layout_checks.runs_available = host.is_some();
        let files = host.clone().map(CellLibraries::new).unwrap_or_default();
        self.layout_cells = LayoutCells::new(files);
        self.layout_tool_host = LayoutToolHost(host);
    }

    /// The browser app: checks run on the Local Bridge, when it is chosen and set up (`ready`).
    pub fn set_layout_checks_bridge(&mut self, ready: bool) {
        self.layout_checks.on_bridge = true;
        self.layout_checks.runs_available = ready;
    }

    /// Where the host found each program (`None` when it did not).
    pub fn set_layout_tools_found(&mut self, found: Vec<(LayoutTool, Option<String>)>) {
        self.layout_checks.tools_found = Some(found);
    }

    /// Give the open document's session the programs and library cells, before a layout command.
    pub(crate) fn lend_layout_tool_host(&mut self) {
        if let Some(host) = &self.layout_tool_host.0 {
            self.session.set_tool_host(Some(Arc::clone(host)));
        }
        self.follow_cell_pdk();
        let files = Arc::clone(&self.layout_cells.files);
        self.session.set_cell_files(Some(files));
    }

    /// Start the check of `page` with the panel's settings.
    pub fn run_layout_check(&mut self, page: CheckPage) {
        self.settle_layouts();
        let state = &mut self.layout_checks;
        if state.is_running() {
            return;
        }
        state.page = page;
        if !state.runs_available {
            state.status = CheckStatus::Failed {
                page,
                failure: CheckFailure::Other(CHECKS_NEED_BRIDGE.to_owned()),
            };
            return;
        }
        if state.layout_path.trim().is_empty() && self.session.loaded_layout().is_none() {
            state.status = CheckStatus::Failed {
                page,
                failure: CheckFailure::Other(
                    if state.on_bridge {
                        NO_LAYOUT_YET_WEB
                    } else {
                        NO_LAYOUT_YET
                    }
                    .to_owned(),
                ),
            };
            return;
        }
        let command = state.command(page);
        let params = state.params(page);
        self.lend_layout_tool_host();
        let sheet = self.session.hier_path();
        let prepared = if self.layout_checks.on_bridge {
            self.session
                .verify_prepare_remote(command, &params)
                .map(|run| (run.cell().to_owned(), PreparedCheck::remote(run)))
        } else {
            self.session
                .verify_prepare(command, &params)
                .map(|run| (run.cell().to_owned(), PreparedCheck::new(run)))
        };
        // A path that was typed is open now, in a tab of its own.
        self.settle_layouts();
        let (what, check) = match prepared {
            Ok(prepared) => prepared,
            Err(e) => {
                self.layout_checks.status = CheckStatus::Failed {
                    page,
                    failure: failure(&e),
                };
                return;
            }
        };
        let started_on = self.layout_step(self.open_layouts.owner);
        let state = &mut self.layout_checks;
        state.next_run_id = state.next_run_id.wrapping_add(1);
        let run_id = state.next_run_id;
        let tab_id = self.active_tab_id;
        state.status = CheckStatus::Running {
            run_id,
            tab_id,
            page,
            what,
        };
        state.lvs_sheet = sheet;
        state.started_on = started_on;
        self.open_layouts.running = Some(self.open_layouts.owner);
        self.platform_requests
            .push(PlatformRequest::RunLayoutCheck {
                run_id,
                tab_id,
                check,
            });
    }

    /// Stop the check under way. Its result, if it still comes, is ignored.
    pub fn stop_layout_check(&mut self) {
        if let CheckStatus::Running { run_id, page, .. } = self.layout_checks.status {
            self.platform_requests
                .push(PlatformRequest::CancelLayoutCheck { run_id });
            self.layout_checks.status = CheckStatus::Idle;
            let owner = self.checked_layout();
            self.with_layout_checks_of(owner, |state| {
                state.status = CheckStatus::Stopped { page };
            });
        }
    }

    /// The open layout of `owner` and the step of its history shown now.
    pub(crate) fn layout_step(&self, owner: LayoutOwner) -> Option<(u64, u64)> {
        let layout = self.layout_tab(owner)?.layout()?;
        Some((layout.editor.id(), layout.editor.step()))
    }

    /// The layout the check under way started on.
    fn checked_layout(&mut self) -> LayoutOwner {
        self.open_layouts
            .running
            .take()
            .unwrap_or(self.open_layouts.owner)
    }

    /// What a check started with [`PlatformRequest::RunLayoutCheck`] came to. The result is kept
    /// in the session of the tab that started it and with the layout it ran on, whatever is on
    /// screen by now. A run that was stopped or replaced is ignored.
    pub fn deliver_layout_check(&mut self, run_id: u64, tab_id: u64, done: VerifyDone) {
        let Err(done) = self.deliver_extraction(run_id, tab_id, Box::new(done)) else {
            return;
        };
        let done = *done;
        let CheckStatus::Running {
            run_id: running,
            page,
            ..
        } = self.layout_checks.status
        else {
            return;
        };
        if running != run_id {
            return;
        }
        // What was changed while the tool ran stays.
        self.settle_layouts();
        // The session gets the layout that was checked, and at the end the one it works on again.
        self.forget_handed_layout();
        self.layout_checks.status = CheckStatus::Idle;
        let sheet = std::mem::take(&mut self.layout_checks.lvs_sheet);
        let owner = self.checked_layout();
        let checked = self.layout_tab(owner).and_then(|tab| tab.layout().cloned());
        let checked_state = self.layout_checks.started_on.take();
        let Some(session) = self.tab_session_mut(tab_id) else {
            self.with_layout_checks_of(owner, |state| {
                state.status = CheckStatus::Failed {
                    page,
                    failure: CheckFailure::Other(
                        "The document that started the check was closed".to_owned(),
                    ),
                };
            });
            return;
        };
        // The document may work on another layout by now; the markers go on the one checked.
        session.show_layout(checked);
        let result = session.verify_finish(done);
        let log = session.verify_log().unwrap_or_default().to_owned();
        let extraction = session.last_extraction().cloned();
        let marked = session.loaded_layout().cloned();
        let _ = session.take_layout_change();
        if let (LayoutOwner::File(id), Some(layout)) = (owner, marked) {
            self.update_layout_tab(id, layout);
        }
        self.with_layout_checks_of(owner, |state| {
            let value = match result {
                Ok(value) => value,
                Err(e) => {
                    state.status = CheckStatus::Failed {
                        page,
                        failure: failure(&e),
                    };
                    return;
                }
            };
            state.log = log;
            state.status = CheckStatus::Idle;
            match page {
                CheckPage::Drc => {
                    let mut result = read_drc(&value);
                    result.checked = checked_state;
                    state.drc = Some(result);
                    state.view.active_marker = None;
                }
                CheckPage::Lvs => {
                    let mut result = read_lvs(&value, tab_id);
                    result.sheet = sheet;
                    result.checked = checked_state;
                    let places = result.differences.iter().map(|d| d.place.clone());
                    state.view.differences.set(places.collect());
                    state.lvs = Some(result);
                }
                CheckPage::Extraction => {
                    let mut result = read_pex(&value, state.resistance);
                    result.checked = checked_state;
                    state.pex = Some(result);
                    state.pex_report = extraction;
                }
            }
        });
        self.settle_layouts();
        if owner == self.open_layouts.owner {
            self.open_panel(PanelId::LayoutChecks);
        } else if let Some(name) = self.layout_tab(owner).map(|tab| tab.name.clone()) {
            // Nothing on screen says so: the results wait with their layout.
            self.toasts.push(
                Severity::Info,
                format!("{} of {name} finished", page.label()),
            );
        }
    }

    /// Ask the host for layout files to open.
    pub fn request_open_layout(&mut self) {
        self.ask_for_layout_of_document(false);
        self.platform_requests
            .push(PlatformRequest::OpenLayoutDialog);
    }

    /// Ask the host for the layout of the document shown.
    pub(crate) fn request_document_layout(&mut self) {
        self.request_open_layout();
        self.ask_for_layout_of_document(true);
    }

    /// Open the layout at `path` (desktop) in a tab of its own, or read it again in the tab it
    /// has. The checks of its schematic use it from then on.
    pub fn open_layout_path(&mut self, path: &str) {
        let _ = self.load_layout_path(path);
    }

    /// Open the layouts picked for [`PlatformRequest::OpenLayoutDialog`].
    pub fn open_picked_layouts(&mut self, paths: &[String]) {
        let opened: Vec<u64> = paths
            .iter()
            .filter_map(|path| self.load_layout_path(path))
            .collect();
        self.finish_layout_dialog(&opened);
    }

    fn load_layout_path(&mut self, path: &str) -> Option<u64> {
        self.settle_layouts();
        let open = self
            .file_tabs
            .iter()
            .find(|tab| tab.layout().is_some() && tab.path.as_deref() == Some(path));
        if let Some(id) = open
            .filter(|tab| self.file_tab_modified(tab))
            .map(FileTab::id)
        {
            self.show_unsaved_layout(id);
            return Some(id);
        }
        if open.is_none() && !self.room_for_file_tab() {
            return None;
        }
        self.lend_layout_tool_host();
        let mut params = serde_json::json!({ "path": path });
        self.name_pdk(&mut params);
        match self.load_layout_tab(&params) {
            Ok(id) => {
                self.record_recent(path, file_name_from_path(path));
                Some(id)
            }
            Err(e) => {
                let name = file_name_from_path(path);
                self.report_error(format!("Could not open the layout `{name}`: {e}"));
                None
            }
        }
    }

    /// Show layout tab `id` in place of reading its file again, which would drop its changes.
    fn show_unsaved_layout(&mut self, id: u64) {
        self.show_file_tab(id);
        let name = self.file_tab(id).map(|tab| tab.name.clone());
        self.toasts.push(
            Severity::Info,
            format!(
                "{} is open with unsaved changes, so it was not read again",
                name.unwrap_or_default()
            ),
        );
    }

    /// Show the layout the checks use: the file named in the panel, or the one already open.
    pub fn show_checked_layout(&mut self) {
        self.settle_layouts();
        let path = self.layout_checks.layout_path.trim().to_owned();
        let open = self.session.loaded_layout().map(|l| l.path.as_deref());
        if path.is_empty() || open == Some(Some(path.as_str())) {
            self.reveal_layout();
        } else {
            self.ask_for_layout_of_document(true);
            self.open_picked_layouts(&[path]);
        }
    }

    /// Open a layout file's bytes (a browser has no path) in a tab of its own. `beside` are the
    /// files next to it, where a Magic or DEF layout finds its cells. A layout of the same name is
    /// replaced, and what was found in it dropped, unless it has unsaved changes.
    pub fn open_layout_bytes(&mut self, name: &str, bytes: &[u8], beside: &[(String, Vec<u8>)]) {
        let _ = self.load_layout_bytes(name, bytes, beside);
    }

    /// Open the layout file at `path`, which the host read, so that saving writes it back there.
    /// One that is open already is shown as it is.
    pub fn open_layout_from(&mut self, path: &str, bytes: &[u8], beside: &[(String, Vec<u8>)]) {
        let open = |tab: &&FileTab| tab.layout().is_some() && tab.path.as_deref() == Some(path);
        if let Some(id) = self.file_tabs.iter().find(open).map(FileTab::id) {
            self.show_file_tab(id);
            return;
        }
        let name = crate::app::tabs::file_name_from_path(path);
        let Some(id) = self.load_layout_bytes(name, bytes, beside) else {
            return;
        };
        if let Some(tab) = self
            .file_tab_mut(id)
            .filter(|tab| !tab.layout().is_some_and(|layout| layout.is_modified()))
        {
            if let FileTabKind::Layout { layout, .. } = &mut tab.kind {
                layout.path = Some(path.to_owned());
            }
            tab.path = Some(path.to_owned());
        }
    }

    /// Open the layouts picked for [`PlatformRequest::OpenLayoutDialog`] in a browser: names and
    /// contents.
    pub fn open_picked_layout_bytes(&mut self, files: &[(String, Vec<u8>)]) {
        let opened: Vec<u64> = files
            .iter()
            .filter_map(|(name, bytes)| self.load_layout_bytes(name, bytes, files))
            .collect();
        self.finish_layout_dialog(&opened);
    }

    fn load_layout_bytes(
        &mut self,
        name: &str,
        bytes: &[u8],
        beside: &[(String, Vec<u8>)],
    ) -> Option<u64> {
        self.settle_layouts();
        let open = self
            .file_tabs
            .iter()
            .find(|tab| tab.layout().is_some() && tab.path.is_none() && tab.name == name);
        if let Some(id) = open
            .filter(|tab| self.file_tab_modified(tab))
            .map(FileTab::id)
        {
            self.show_unsaved_layout(id);
            return Some(id);
        }
        let open = open.map(FileTab::id);
        if open.is_none() && !self.room_for_file_tab() {
            return None;
        }
        let mut params = serde_json::json!({
            "data_base64": lunarschem_engine::base64::encode(bytes),
            "name": name,
        });
        if lunarschem_engine::is_text_layout(name) {
            let texts = beside
                .iter()
                .filter(|(file, _)| file != name && lunarschem_engine::is_text_layout(file))
                .map(|(file, bytes)| {
                    let text = String::from_utf8_lossy(bytes).into_owned();
                    (file.clone(), serde_json::Value::String(text))
                });
            params["files"] = serde_json::Value::Object(texts.collect());
        }
        match self.load_layout_tab(&params) {
            Ok(id) => {
                if open == Some(id) {
                    let owner = LayoutOwner::File(id);
                    if self.open_layouts.running == Some(owner) {
                        self.stop_layout_check();
                    }
                    self.with_layout_checks_of(owner, |state| {
                        state.forget_results();
                        state.view.reset();
                    });
                }
                Some(id)
            }
            Err(e) => {
                self.report_error(format!("Could not open the layout `{name}`: {e}"));
                None
            }
        }
    }

    /// Show DRC violation `index` on the layout.
    pub fn show_drc_marker(&mut self, index: usize) {
        let place = self
            .layout_checks
            .drc
            .as_ref()
            .and_then(|r| r.markers.get(index))
            .map(|m| m.at_um);
        match place {
            Some(Some(place)) => {
                // The places are in the checked cell, which the view then shows.
                self.open_checked_cell();
                let marker = self
                    .session
                    .loaded_layout()
                    .and_then(|l| l.marker_rows.iter().position(|row| *row == index));
                self.layout_checks.focus = Some((place, marker));
                self.reveal_layout();
            }
            Some(None) => self
                .report_error("The tool did not say where this violation is in the checked cell"),
            None => {}
        }
    }

    /// Show LVS difference `index` where the shapes are, or on the schematic what it names: its instance, or
    /// its net.
    pub fn show_lvs_difference(&mut self, index: usize, on: ShowOn) {
        let Some(lvs) = &mut self.layout_checks.lvs else {
            return;
        };
        let Some(row) = lvs.differences.get(index) else {
            return;
        };
        if on == ShowOn::Layout {
            lvs.shown = Some(index);
            if let Some(cell) = self.layout_checks.view.show_difference(index) {
                self.open_layout_cell(&cell);
                self.reveal_layout();
            }
            return;
        }
        let (instance, net) = (row.instance.clone(), row.net.clone());
        if instance.is_none() && net.is_none() {
            return;
        }
        let tab_id = lvs.tab_id;
        let path: Vec<String> = lvs
            .sheet
            .split('.')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        // The schematic compared may be behind the layout, or in another tab.
        let Some(tab) = self.find_tab_index_by_id(tab_id) else {
            self.report_error("The schematic of this difference was closed");
            return;
        };
        let owner = self.open_layouts.owner;
        let _ = self.switch_tab(tab);
        self.show_document_view();
        self.settle_layouts();
        let shown = index;
        let index = instance
            .as_deref()
            .and_then(|name| self.instance_named(&path, name));
        let kind = index.map(|_| "instance");
        self.navigate_to_sheet_and_target(&path, kind, index, None);
        self.with_layout_checks_of(owner, |state| {
            if let Some(lvs) = &mut state.lvs {
                lvs.shown = Some(shown);
            }
        });
        if let Some(net) = net {
            self.select_net(Some(net));
        }
    }

    /// The index of instance `name` on the sheet at `path`.
    fn instance_named(&mut self, path: &[String], name: &str) -> Option<usize> {
        if self.session.hier_path() != sheet_key(path) {
            let params = serde_json::json!({ "path": path });
            self.session.execute("hier.navigate", &params).ok()?;
        }
        self.session
            .document
            .as_schematic()?
            .instances
            .iter()
            .position(|i| {
                i.instance_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            })
    }
}

/// `["x1", "x2"]` as the session writes it: `"x1.x2."`.
fn sheet_key(path: &[String]) -> String {
    path.iter().map(|s| format!("{s}.")).collect()
}
