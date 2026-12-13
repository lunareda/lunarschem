// SPDX-License-Identifier: GPL-3.0-or-later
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
