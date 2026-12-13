// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn the_summary_counts_ready_tools_and_names_the_missing_ones() {
    let ready = ToolProbeStatus::Ready {
        detail: String::new(),
    };
    let gone = ToolProbeStatus::Unavailable {
        detail: String::new(),
    };
    let list = vec![
        ("ngspice", ready.clone()),
        ("OpenVAF", gone.clone()),
        ("Lua", ready),
    ];
    assert_eq!(
        summary(&list, false),
        "2 of 3 tools ready · OpenVAF missing"
    );
    assert_eq!(summary(&list, true), "Checking tools...");
}
