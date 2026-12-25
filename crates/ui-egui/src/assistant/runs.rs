// SPDX-License-Identifier: GPL-3.0-or-later
//! Programs that the built-in assistant starts, such as a simulation. The host runs them away from the
//! window, and the assistant's turn goes on with what came of them.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use ferroschem_engine::{LongDone, LongRun};

use crate::{FerroSchemUi, PlatformRequest};

/// A prepared run, handed to the host in [`PlatformRequest::AssistantRun`]. The host takes it out once; a
/// request that is cloned shares it.
#[derive(Clone)]
pub struct PreparedRun(Arc<Mutex<Option<LongRun>>>);

impl PreparedRun {
    fn new(run: LongRun) -> Self {
        Self(Arc::new(Mutex::new(Some(run))))
    }

    /// The run, the first time it is asked for.
    #[must_use]
    pub fn take(&self) -> Option<LongRun> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl fmt::Debug for PreparedRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PreparedRun")
    }
}

impl PartialEq for PreparedRun {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl FerroSchemUi {
    /// Ask the host to run what the assistant started.
    pub(crate) fn start_assistant_run(&mut self, command_id: &str, run: LongRun) {
        let request_id = self.assistant.allocate_request_id();
        self.assistant.in_flight_request_id = Some(request_id);
        self.assistant.last_error = None;
        self.assistant.status_note = Some(format!("Running {command_id}..."));
        self.platform_requests.push(PlatformRequest::AssistantRun {
            request_id,
            run: PreparedRun::new(run),
        });
    }

    /// Have the host end the program that the turn waits for, if there is one.
    pub(crate) fn stop_assistant_run(&mut self) {
        if self.assistant.session.is_awaiting_run() {
            self.platform_requests
                .push(PlatformRequest::AssistantRunStop);
        }
    }

    /// Go on with the assistant's turn after an earlier [`PlatformRequest::AssistantRun`]. The results of a
    /// turn that was stopped are dropped.
    pub fn handle_assistant_run(&mut self, request_id: u64, done: LongDone) {
        if !self.show_ai_features || self.assistant.in_flight_request_id != Some(request_id) {
            return;
        }
        self.assistant.in_flight_request_id = None;
        let step = self.on_turn_document(|ui| {
            let step =
                ui.assistant
                    .session
                    .resume_after_run(done, &mut ui.session, &ui.assistant.secrets);
            ui.sync_from_revision();
            step
        });
        if let Some(step) = step {
            self.apply_assistant_step(step);
        }
    }
}
