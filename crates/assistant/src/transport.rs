// SPDX-License-Identifier: GPL-3.0-or-later
//! Transport-agnostic HTTP envelope and [`ChatTransport`] trait.
//!
//! Keeping HTTP I/O behind [`ChatTransport`] ensures `ferroschem-assistant`
//! stays 100% `wasm32`-clean and unit-testable with mock transports while
//! desktop (native HTTP) and web (`fetch`) plug in cleanly in Phase 4.

use std::fmt;

use crate::AssistantError;

/// One HTTP header with automatic credential redaction in [`fmt::Debug`].
#[derive(Clone, PartialEq, Eq)]
pub struct HttpHeader {
    pub name: String,
    pub value: String,
}

impl HttpHeader {
    #[must_use]
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }

    fn is_sensitive(&self) -> bool {
        let lower = self.name.to_ascii_lowercase();
        matches!(lower.as_str(), "authorization" | "x-api-key" | "api-key")
    }
}

impl fmt::Debug for HttpHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = if self.is_sensitive() {
            "[REDACTED]"
        } else {
            self.value.as_str()
        };
        f.debug_struct("HttpHeader")
            .field("name", &self.name)
            .field("value", &shown)
            .finish()
    }
}

/// Outgoing HTTP POST request built by a provider protocol adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub url: String,
    pub headers: Vec<HttpHeader>,
    pub body: String,
}

/// Raw HTTP response returned by a [`ChatTransport`] implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

/// Synchronous HTTP transport trait implemented by host runners or mock tests.
pub trait ChatTransport {
    fn send(&mut self, request: HttpRequest) -> Result<HttpResponse, AssistantError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_header_redacts_auth_headers_in_debug() {
        let auth = HttpHeader::new("Authorization", "Bearer sk-secret-999");
        let api = HttpHeader::new("x-api-key", "ant-secret-999");
        let ct = HttpHeader::new("Content-Type", "application/json");

        assert!(!format!("{auth:?}").contains("sk-secret"));
        assert!(format!("{auth:?}").contains("[REDACTED]"));
        assert!(!format!("{api:?}").contains("ant-secret"));
        assert!(format!("{ct:?}").contains("application/json"));
    }
}
