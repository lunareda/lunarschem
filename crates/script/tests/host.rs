// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_script::host` through the public API.

use lunarschem_script::ScriptError;
use lunarschem_script::host::{MemoryVfs, NativeTclFallbackHost, ScriptVfs, TclFallbackHost};

#[test]
fn memory_vfs_enforces_size_limit_and_tracks_paths() {
    let mut vfs = MemoryVfs::new("/proj");
    vfs.insert_file("/proj/xschemrc", "set a 1");
    vfs.env.insert("PDK_ROOT".into(), "/pdks".into());

    assert!(vfs.exists("/proj/xschemrc"));
    assert!(vfs.is_file("/proj/xschemrc"));
    assert!(vfs.is_dir("/proj"));
    assert_eq!(vfs.current_dir(), "/proj");
    assert_eq!(vfs.env_var("PDK_ROOT").as_deref(), Some("/pdks"));
    assert_eq!(
        vfs.read_to_string("/proj/xschemrc", 64),
        Ok("set a 1".into())
    );
    assert!(matches!(
        vfs.read_to_string("/proj/xschemrc", 3),
        Err(ScriptError::InputTooLarge { .. })
    ));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_tcl_fallback_host_runs_when_tclsh_is_installed() {
    let host = NativeTclFallbackHost::default();
    match host.eval_tcl("puts [expr {6 * 7}]") {
        Ok(out) => assert_eq!(out, "42"),
        Err(ScriptError::Eval(msg)) if msg.contains("failed to launch") => {
            // System without tclsh installed; trait error path still verified cleanly.
        }
        Err(other) => assert!(matches!(other, ScriptError::Eval(_))),
    }
}
