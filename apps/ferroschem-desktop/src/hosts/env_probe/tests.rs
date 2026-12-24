// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `hosts::env_probe`.

use super::*;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

#[test]
fn desktop_env_probe_runs_async_and_updates_ui() {
    let woken = Arc::new(AtomicBool::new(false));
    let woken_cb = Arc::clone(&woken);
    let host = DesktopEnvProbeHost::new(move || {
        woken_cb.store(true, Ordering::SeqCst);
    });
    let mut ui = FerroSchemUi::new();
    let cfg = DesktopProbeConfig::from_paths(None, None, "Test probe");
    host.trigger_probe(cfg);

    let deadline = Instant::now() + Duration::from_secs(60);
    while !woken.load(Ordering::SeqCst) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(host.pump(&mut ui), 1);
    assert_eq!(ui.env_status.runtime, HostRuntimeKind::Desktop);
    assert!(!ui.env_status.probing);
    assert_eq!(
        ui.env_status.last_checked_label.as_deref(),
        Some("Test probe")
    );
    assert_eq!(ui.env_status.lua_sandbox.slug(), "ready");
    assert_eq!(ui.env_status.control_channel.slug(), "disabled");
}
