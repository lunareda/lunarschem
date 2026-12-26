// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_assistant::transport` through the public API.

use lunarschem_assistant::transport::HttpHeader;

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
