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
}

impl Session {
    /// The requests left since the last call, oldest first.
    pub fn take_host_requests(&mut self) -> Vec<HostRequest> {
        std::mem::take(&mut self.host_requests)
    }

    fn request_host(&mut self, request: HostRequest) {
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
mod tests {
    use serde_json::Value;

    use super::HostRequest;
    use crate::Session;

    #[test]
    fn layout_reset_waits_once_for_the_host() -> Result<(), crate::EngineError> {
        let mut s = Session::new();
        assert!(s.is_enabled("ui.layout.reset"));
        s.execute("ui.layout.reset", &Value::Null)?;
        s.execute("ui.layout.reset", &Value::Null)?;
        assert_eq!(s.take_host_requests(), vec![HostRequest::ResetLayout]);
        assert!(s.take_host_requests().is_empty());
        Ok(())
    }
}
