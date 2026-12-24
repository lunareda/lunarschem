// SPDX-License-Identifier: GPL-3.0-or-later
//! Making a layout from the open sources: the settings, the run and its results (ADR 0042).

use ferroschem_hdl::{LayoutReport, LayoutStep};
use serde_json::{Value, json};

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::components::panel::PanelId;
use crate::components::toast::Severity;

/// Where making the layout stands.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum LayoutFlowStatus {
    #[default]
    Idle,
    Running {
        run_id: u64,
        /// `None` until the first step began.
        step: Option<LayoutStep>,
    },
    /// It ended; the results are in the report.
    Done,
    Stopped,
    Failed(String),
}

/// What the host said about its layout tools.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LayoutToolsFound {
    /// What to install, when no layout can be made.
    pub missing: Option<String>,
    /// LibreLane's container is used.
    pub container: bool,
    pub pdks: Vec<String>,
}

/// The layout part of the Digital panel.
#[derive(Debug, Clone, Default)]
pub struct LayoutFlowState {
    pub open: bool,
    /// `None` takes the module that no other uses.
    pub top: Option<String>,
    /// Empty takes the input that is named like a clock.
    pub clock_port: String,
    /// In nanoseconds; empty for the project's, or 20.
    pub clock_period: String,
    /// In percent; empty for the project's, or 45.
    pub utilization: String,
    pub status: LayoutFlowStatus,
    pub report: Option<LayoutReport>,
    /// The folder with the results.
    pub out_dir: String,
    pub tools: Option<LayoutToolsFound>,
    next_run_id: u64,
    /// The folder where an earlier report was looked for.
    looked: Option<String>,
}

impl LayoutFlowState {
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.status, LayoutFlowStatus::Running { .. })
    }
}

impl FerroSchemUi {
    /// The folder that results go to: `layout` in the project, or beside the sources.
    fn layouts_folder(&self) -> Option<String> {
        let folder = self.session.digital_folder().or_else(|| {
            let path = self
                .digital
                .files
                .iter()
                .find_map(|f| f.disk_path.as_ref())?;
            let cut = path.rfind(['/', '\\'])?;
            path.get(..cut).map(str::to_owned)
        })?;
        Some(format!("{folder}/layout"))
    }

    fn layout_flow_params(&self) -> Result<Value, String> {
        let flow = &self.digital.layout;
        let mut params = json!({
            "files": self.digital.files_param(),
            "trusted": self.digital.trusted,
        });
        if let Some(top) = &flow.top {
            params["top"] = json!(top);
        }
        if !flow.clock_port.trim().is_empty() {
            params["clock_port"] = json!(flow.clock_port.trim());
        }
        for (key, what, value) in [
            ("clock_period_ns", "The clock period", &flow.clock_period),
            ("utilization", "The utilization", &flow.utilization),
        ] {
            let value = value.trim();
            if !value.is_empty() {
                let number: f64 = value
                    .parse()
                    .map_err(|_| format!("{what} must be a number, not `{value}`"))?;
                params[key] = json!(number);
            }
        }
        self.name_pdk(&mut params);
        // Named fully once the module is known.
        params["out_dir"] = json!(
            self.layouts_folder()
                .ok_or("Save the sources first: the layout goes to a folder beside them")?
        );
        Ok(params)
    }

    /// Make a layout from the sources as they are on screen.
    pub fn make_layout(&mut self) {
        if self.digital.layout.is_running() {
            return;
        }
        self.digital.layout.open = true;
        self.lend_layout_tool_host();
        self.find_layout_flow_tools();
        let missing = self.digital.layout.tools.as_ref();
        let request = match missing.and_then(|tools| tools.missing.clone()) {
            Some(missing) => Err(missing),
            None => self.layout_flow_params().and_then(|params| {
                let mut request = self
                    .session
                    .hdl_layout_prepare(&params)
                    .map_err(|e| e.to_string())?;
                request.out_dir = format!("{}/{}", request.out_dir, request.top());
                Ok(request)
            }),
        };
        let flow = &mut self.digital.layout;
        let request = match request {
            Ok(request) => request,
            Err(message) => {
                flow.status = LayoutFlowStatus::Failed(message);
                return;
            }
        };
        flow.next_run_id = flow.next_run_id.wrapping_add(1);
        let run_id = flow.next_run_id;
        flow.status = LayoutFlowStatus::Running { run_id, step: None };
        flow.out_dir.clone_from(&request.out_dir);
        self.platform_requests.push(PlatformRequest::RunLayoutFlow {
            run_id,
            request: Box::new(request),
        });
    }

    pub fn stop_layout_flow(&mut self) {
        if let LayoutFlowStatus::Running { run_id, .. } = self.digital.layout.status {
            self.platform_requests
                .push(PlatformRequest::CancelLayoutFlow { run_id });
            self.digital.layout.status = LayoutFlowStatus::Stopped;
        }
    }

    /// How far the run started with [`PlatformRequest::RunLayoutFlow`] is.
    pub fn deliver_layout_flow_step(&mut self, id: u64, now: LayoutStep) {
        if let LayoutFlowStatus::Running { run_id, step } = &mut self.digital.layout.status
            && *run_id == id
        {
            *step = Some(now);
        }
    }

    /// What a run started with [`PlatformRequest::RunLayoutFlow`] came to. A layout opens in its
    /// tab.
    pub fn deliver_layout_flow(&mut self, id: u64, answer: Result<LayoutReport, String>) {
        let flow = &mut self.digital.layout;
        if !matches!(flow.status, LayoutFlowStatus::Running { run_id, .. } if run_id == id) {
            return;
        }
        let report = match answer {
            Ok(report) => report,
            Err(message) => {
                flow.status = LayoutFlowStatus::Failed(message);
                return;
            }
        };
        flow.status = LayoutFlowStatus::Done;
        let (top, made) = (report.top.clone(), report.files.contains_key("gds"));
        let ok = report.ok;
        if !report.diagnostics.is_empty() {
            self.digital.diagnostics.clone_from(&report.diagnostics);
        }
        flow.looked = Some(flow.out_dir.clone());
        flow.report = Some(report);
        if made {
            // It is a cell to place in other layouts now.
            self.every_layout_view(ferrolayout_egui::LayoutViewState::forget_libraries);
            self.open_made_layout();
        }
        self.open_panel(PanelId::Digital);
        let (severity, message) = if ok {
            (Severity::Success, format!("The layout of {top} is ready"))
        } else if made {
            (
                Severity::Warning,
                format!("The layout of {top} has problems"),
            )
        } else {
            (Severity::Error, format!("No layout of {top} was made"))
        };
        self.toasts.push(severity, message);
    }

    /// The module of the last run and the path of its layout.
    pub(crate) fn made_layout(&self) -> Option<(String, String)> {
        let flow = &self.digital.layout;
        let report = flow.report.as_ref()?;
        let file = report.files.get("gds")?;
        Some((report.top.clone(), format!("{}/{file}", flow.out_dir)))
    }

    /// Show the layout of the last run in its tab.
    pub fn open_made_layout(&mut self) {
        if let Some((_, path)) = self.made_layout() {
            self.open_layout_path(&path);
        }
    }

    /// Ask what the host has to make layouts with. A tool can be installed meanwhile, so it is asked
    /// again for each run.
    pub(crate) fn find_layout_flow_tools(&mut self) {
        self.lend_layout_tool_host();
        let mut params = json!({});
        self.name_pdk(&mut params);
        let status = self.session.execute("hdl.layout.status", &params);
        let status = status.unwrap_or_default();
        let missing = (status["available"] != true).then(|| {
            let error = status["error"].as_str();
            error.unwrap_or("Layouts cannot be made here").to_owned()
        });
        let pdks = status["pdks"].as_array().into_iter().flatten();
        self.digital.layout.tools = Some(LayoutToolsFound {
            missing,
            container: status["container"] == true,
            pdks: pdks
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
        });
    }

    /// Show the results that are in the project already, for the module chosen or the only one there
    /// can be, with the settings they were made with.
    pub(crate) fn recall_layout_report(&mut self) {
        let digital = &self.digital;
        let top = digital.layout.top.as_ref().or(digital.design_top.as_ref());
        let Some(top) = top.cloned() else {
            return;
        };
        let Some(out_dir) = self.layouts_folder().map(|dir| format!("{dir}/{top}")) else {
            return;
        };
        let flow = &mut self.digital.layout;
        if flow.is_running() || flow.looked.as_ref() == Some(&out_dir) {
            return;
        }
        flow.looked = Some(out_dir.clone());
        let params = json!({ "out_dir": out_dir });
        let read = self.session.execute("hdl.layout.report", &params).ok();
        let report: Option<LayoutReport> = read.and_then(|r| serde_json::from_value(r).ok());
        let flow = &mut self.digital.layout;
        if let Some(clock) = report.as_ref().map(|r| &r.clock) {
            if flow.clock_port.is_empty() {
                flow.clock_port = clock.port.clone().unwrap_or_default();
            }
            if flow.clock_period.is_empty() && clock.period_ns > 0.0 {
                flow.clock_period = clock.period_ns.to_string();
            }
        }
        let known = report.is_some();
        flow.status = if known {
            LayoutFlowStatus::Done
        } else {
            LayoutFlowStatus::Idle
        };
        flow.open |= known;
        flow.report = report;
        flow.out_dir = out_dir;
    }
}
