// SPDX-License-Identifier: GPL-3.0-or-later
//! Requests for whatever shows the session (ADR 0014).
//!
//! The engine keeps no window or panel layout, yet agents may ask for layout
//! work through [`Session::execute`]. Such a command leaves a request here, and
//! a host with a layout takes it on its next frame. A host without one (the
//! CLI, the MCP server) leaves the requests unread: each kind is kept once.

use serde_json::{Value, json};

use crate::Session;

/// Work that only the host can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostRequest {
    /// Put the panels and docks back to their defaults (`ui.layout.reset`).
    ResetLayout,
    /// Fetch an approved model download (`model.fetch.approve`); the host
    /// calls [`Session::start_model_download`] with this id.
    ModelFetch { id: u64 },
}

impl Session {
    /// The requests left since the last call, oldest first.
    pub fn take_host_requests(&mut self) -> Vec<HostRequest> {
        std::mem::take(&mut self.host_requests)
    }

    pub(crate) fn request_host(&mut self, request: HostRequest) {
        if !self.host_requests.contains(&request) {
            self.host_requests.push(request);
        }
    }

    pub(crate) fn cmd_ui_layout_reset(&mut self) -> Value {
        self.request_host(HostRequest::ResetLayout);
        json!({ "requested": true })
    }
}

#[cfg(test)]
mod tests;
