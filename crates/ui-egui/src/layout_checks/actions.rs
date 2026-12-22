// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Layout Checks panel asks of the host, and what the host sends back.
//!
//! A check is prepared here with `Session::verify_prepare`, the same preparation the
//! `verify.*` commands make, and run by the host on a worker of its own, so the editor keeps
//! drawing while Magic, KLayout or Netgen works. The host hands the result back to
//! [`FerroSchemUi::deliver_layout_check`], which keeps it in the session of the tab that started
//! the run, exactly as the command would.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use ferroschem_engine::{EngineError, RemoteRun, VerifyDone, VerifyRun};
use ferroschem_verify::{ToolHost, VerifyError};

use crate::app::tabs::PlatformRequest;
use crate::app::{AppView, FerroSchemUi};
use crate::components::panel::PanelId;
use crate::layout_checks::state::{
    CheckFailure, CheckPage, CheckStatus, LayoutTool, read_drc, read_lvs, read_pex,
};

/// What a web page tells a user who asks for a layout check there without the Local Bridge.
pub const CHECKS_NEED_BRIDGE: &str = "Layout checks run Magic, KLayout and Netgen, which a \
     browser cannot start by itself. Run `ferroschem-cli sim-bridge` on the computer that has them, \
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
        other => CheckFailure::Other(other.to_string()),
    }
}

impl FerroSchemUi {
    /// Let the panel start Magic, KLayout and Netgen through `host`, or say it cannot (`None`).
    pub fn set_layout_tool_host(&mut self, host: Option<Arc<dyn ToolHost>>) {
        self.layout_checks.runs_available = host.is_some();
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

    /// Give the open document's session the programs, before a layout command.
    pub(crate) fn lend_layout_tool_host(&mut self) {
        if let Some(host) = &self.layout_tool_host.0 {
            self.session.set_tool_host(Some(Arc::clone(host)));
        }
    }

    /// Start the check of `page` with the panel's settings.
    pub fn run_layout_check(&mut self, page: CheckPage) {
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
            self.layout_checks.status = CheckStatus::Stopped { page };
        }
    }

    /// What a check started with [`PlatformRequest::RunLayoutCheck`] came to. The result is kept
    /// in the session of the tab that started it, and shown in the panel. A run that was stopped
    /// or replaced is ignored.
    pub fn deliver_layout_check(&mut self, run_id: u64, tab_id: u64, done: VerifyDone) {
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
        let Some(session) = self.tab_session_mut(tab_id) else {
            self.layout_checks.status = CheckStatus::Failed {
                page,
                failure: CheckFailure::Other(
                    "The document that started the check was closed".to_owned(),
                ),
            };
            return;
        };
        let result = session.verify_finish(done);
        let log = session.verify_log().unwrap_or_default().to_owned();
        let state = &mut self.layout_checks;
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
                state.drc = Some(read_drc(&value));
                state.view.active_marker = None;
            }
            CheckPage::Lvs => {
                let mut result = read_lvs(&value, tab_id);
                result.sheet = std::mem::take(&mut state.lvs_sheet);
                state.lvs = Some(result);
            }
            CheckPage::Extraction => state.pex = Some(read_pex(&value, state.resistance)),
        }
        self.open_panel(PanelId::LayoutChecks);
    }

    /// Ask the host for a layout file to show.
    pub fn request_open_layout(&mut self) {
        self.platform_requests
            .push(PlatformRequest::OpenLayoutDialog);
    }

    /// Load the layout at `path` (desktop) and show it in the Layout panel. The checks use it
    /// from then on.
    pub fn open_layout_path(&mut self, path: &str) {
        self.lend_layout_tool_host();
        let mut params = serde_json::json!({ "path": path });
        for (key, value) in [
            ("pdk", &self.layout_checks.pdk),
            ("pdk_root", &self.layout_checks.pdk_root),
        ] {
            if !value.trim().is_empty() {
                params[key] = serde_json::json!(value.trim());
            }
        }
        match self.session.execute("layout.load", &params) {
            Ok(_) => {
                // The same file opened again keeps its results, as its markers are kept too.
                let same = self.layout_checks.layout_path == path;
                if !same {
                    self.layout_checks.forget_results();
                }
                path.clone_into(&mut self.layout_checks.layout_path);
                let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
                self.record_recent(path, name);
                self.show_loaded_layout();
            }
            Err(e) => self.report_error(format!("Could not open the layout: {e}")),
        }
    }

    /// Show the layout the checks use: the file named in the panel, or the one already open.
    pub fn show_checked_layout(&mut self) {
        let path = self.layout_checks.layout_path.trim().to_owned();
        let open = self.session.loaded_layout().map(|l| l.path.as_deref());
        if path.is_empty() || open == Some(Some(path.as_str())) {
            self.open_panel(PanelId::Layout);
        } else {
            self.open_layout_path(&path);
        }
    }

    /// Load a GDSII file's bytes (a browser has no path) and show it in the Layout panel.
    pub fn open_layout_bytes(&mut self, name: &str, bytes: &[u8]) {
        let lower = name.to_ascii_lowercase();
        let lower = lower.strip_suffix(".gz").unwrap_or(&lower);
        if !(lower.ends_with(".gds") || lower.ends_with(".gds2") || lower.ends_with(".gdsii")) {
            self.report_error(
                "In the browser only GDSII (.gds) layouts open: a .mag file needs the PDK's \
                 files. Write a .gds from Magic with `gds write`, or use the desktop app",
            );
            return;
        }
        let params = serde_json::json!({
            "data_base64": ferroschem_engine::base64::encode(bytes),
            "name": name,
        });
        match self.session.execute("layout.load", &params) {
            Ok(_) => {
                self.layout_checks.forget_results();
                self.show_loaded_layout();
            }
            Err(e) => self.report_error(format!("Could not open the layout: {e}")),
        }
    }

    fn show_loaded_layout(&mut self) {
        self.layout_checks.view.reset();
        self.layout_checks.view_cell.clear();
        // Opened from the Start page: show it.
        self.view = AppView::Workspace;
        self.open_panel(PanelId::Layout);
    }

    /// Show DRC violation `index` in the Layout panel.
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
                self.layout_checks.view_cell.clear();
                let marker = self
                    .session
                    .loaded_layout()
                    .and_then(|l| l.marker_rows.iter().position(|row| *row == index));
                self.layout_checks.focus = Some((place, marker));
                self.open_panel(PanelId::Layout);
            }
            Some(None) => self
                .report_error("The tool did not say where this violation is in the checked cell"),
            None => {}
        }
    }

    /// Show on the schematic what LVS difference `index` names: its instance, or its net.
    pub fn show_lvs_difference(&mut self, index: usize) {
        let Some(lvs) = &self.layout_checks.lvs else {
            return;
        };
        let Some(row) = lvs.differences.get(index) else {
            return;
        };
        let (instance, net) = (row.instance.clone(), row.net.clone());
        if instance.is_none() && net.is_none() {
            return;
        }
        if lvs.tab_id != self.active_tab_id {
            self.report_error("This difference is in another tab's schematic");
            return;
        }
        let path: Vec<String> = lvs
            .sheet
            .split('.')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        let shown = index;
        let index = instance
            .as_deref()
            .and_then(|name| self.instance_named(&path, name));
        let kind = index.map(|_| "instance");
        self.navigate_to_sheet_and_target(&path, kind, index, None);
        if let Some(lvs) = &mut self.layout_checks.lvs {
            lvs.shown = Some(shown);
        }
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
