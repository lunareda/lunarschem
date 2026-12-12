// SPDX-License-Identifier: GPL-3.0-or-later
//! What the hosts report and run: environment status, the simulator bridge
//! check and Python scripts.

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::{
    HostEnvironmentStatus, PythonRunStatus, PythonScriptDelivery, WebBridgeHealth, WebSimConfig,
};

impl FerroSchemUi {
    /// Enable Web-specific simulation backend preferences (`ngspice-wasm` / `sim-bridge` / `.raw`).
    ///
    /// Called by `apps/ferroschem-web`; native desktop keeps `web_sim` as `None`.
    pub fn enable_web_sim(&mut self) {
        self.web_sim.get_or_insert_with(WebSimConfig::default);
        self.env_status = HostEnvironmentStatus::web_initial();
    }

    /// Update the host-projected [`HostEnvironmentStatus`] snapshot.
    pub fn set_environment_status(&mut self, status: HostEnvironmentStatus) {
        self.env_status = status;
    }

    /// Ask the host runner to refresh live toolchain & connection telemetry asynchronously.
    pub fn request_refresh_environment_status(&mut self) {
        self.env_status.probing = true;
        self.platform_requests
            .push(PlatformRequest::RefreshEnvironmentStatus);
    }

    /// Enqueue [`PlatformRequest::TestSimBridge`] for the configured Web `sim-bridge` URL.
    pub fn request_test_sim_bridge(&mut self) {
        let Some(cfg) = self.web_sim.as_mut() else {
            return;
        };
        let url = cfg.bridge_url.trim().to_owned();
        cfg.bridge_health = WebBridgeHealth::Checking;
        self.platform_requests
            .push(PlatformRequest::TestSimBridge { url });
    }

    /// Deliver the asynchronous `/health` probe result from [`PlatformRequest::TestSimBridge`].
    pub fn deliver_sim_bridge_health(&mut self, result: Result<String, String>) {
        let Some(cfg) = self.web_sim.as_mut() else {
            return;
        };
        cfg.bridge_health = match result {
            Ok(version) => WebBridgeHealth::Connected { version },
            Err(message) => WebBridgeHealth::Failed { message },
        };
    }

    /// Request the host to run an opt-in local Python script (`path: None` prompts on Desktop).
    pub fn request_run_python_script(&mut self, path: Option<String>, timeout_ms: u64) -> u64 {
        if let Some(prev_id) = self.python_runner.active_run_id.take() {
            self.platform_requests
                .push(PlatformRequest::CancelPythonScript { run_id: prev_id });
        }
        let run_id = self.python_runner.next_run_id;
        self.python_runner.next_run_id = self.python_runner.next_run_id.saturating_add(1);
        self.python_runner.active_run_id = Some(run_id);
        let script_name = path
            .as_deref()
            .map(crate::app::tabs::file_name_from_path)
            .unwrap_or("script.py")
            .to_owned();
        self.python_runner.status = PythonRunStatus::Running {
            run_id,
            script_name,
        };
        self.platform_requests
            .push(PlatformRequest::RunPythonScript {
                run_id,
                path,
                timeout_ms,
            });
        run_id
    }

    /// Update the displayed script name once the host OS file dialog picks a `.py` file.
    pub fn update_python_run_script_name(&mut self, run_id: u64, name: &str) {
        if let PythonRunStatus::Running {
            run_id: active_id,
            script_name,
        } = &mut self.python_runner.status
            && *active_id == run_id
        {
            *script_name = name.to_owned();
        }
    }

    /// Reset Python runner state back to `Idle` when the user cancels the OS file picker.
    pub fn cancel_python_script_selection(&mut self, run_id: u64) {
        if self.python_runner.active_run_id == Some(run_id) {
            self.python_runner.active_run_id = None;
            self.python_runner.status = PythonRunStatus::Idle;
        }
    }

    /// Cancel an in-flight Desktop `.py` script run, if any.
    pub fn request_cancel_python_script(&mut self) {
        if let Some(run_id) = self.python_runner.active_run_id.take() {
            self.platform_requests
                .push(PlatformRequest::CancelPythonScript { run_id });
            self.python_runner.status = PythonRunStatus::Idle;
        }
    }

    /// Deliver the asynchronous result of [`PlatformRequest::RunPythonScript`].
    pub fn deliver_python_script_result(
        &mut self,
        run_id: u64,
        outcome: Result<PythonScriptDelivery, String>,
    ) {
        if self.python_runner.active_run_id != Some(run_id) {
            return;
        }
        self.python_runner.active_run_id = None;
        self.script_console.log_python_outcome(run_id, &outcome);
        self.python_runner.status = match outcome {
            Ok(delivery) => PythonRunStatus::Completed(delivery),
            Err(message) => PythonRunStatus::Failed { message },
        };
    }
}
