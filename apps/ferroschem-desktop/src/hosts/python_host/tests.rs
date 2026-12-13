// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `hosts::python_host`.

use super::*;
use ferroschem_mcp::ControlServer;
use ferroschem_ui_egui::PythonRunStatus;
use serde_json::json;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(prefix: &str) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = env::temp_dir().join(format!("{prefix}_{nanos}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

#[test]
fn runs_python_script_against_live_control_server_and_mutates_session() -> Result<(), String> {
    let dir = temp_dir("ferroschem_py_host")?;
    let disc_path = dir.join("session.json");
    let script_path = dir.join("gen.py");
    fs::write(
        &script_path,
        r#"import ferroschem
with ferroschem.connect() as s:
    s.add_wire((0, 0), (40, 0), lab="PY_NET")
    print("py_ok", s.wire_count())
"#,
    )
    .map_err(|e| e.to_string())?;

    let woken = Arc::new(AtomicBool::new(false));
    let woken_cb = Arc::clone(&woken);
    let mut host = DesktopPythonHost::new(move || {
        woken_cb.store(true, Ordering::SeqCst);
    });

    let server = ControlServer::start(Some(disc_path.clone()), || {})?;
    let mut ui = FerroSchemUi::new();
    ui.new_schematic();

    let run_id =
        ui.request_run_python_script(Some(script_path.to_string_lossy().into_owned()), 10_000);
    host.dispatch_run(run_id, script_path, Some(disc_path), 10_000);

    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        server.drain_into_session(&mut ui.session);
        if host.pump(&mut ui) > 0 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    let _ = fs::remove_dir_all(&dir);
    assert!(woken.load(Ordering::SeqCst));
    match &ui.python_runner.status {
        PythonRunStatus::Completed(delivery) => {
            assert_eq!(delivery.exit_code, Some(0), "stderr: {}", delivery.stderr);
            assert!(
                delivery.stdout.contains("py_ok 1"),
                "stdout: {}",
                delivery.stdout
            );
            assert!(!delivery.cancelled);
        }
        other => return Err(format!("unexpected python runner status: {other:?}")),
    }
    assert_eq!(
        ui.session
            .execute("sch.wire.count", &json!({}))
            .map_err(|e| e.to_string())?,
        json!(1)
    );
    Ok(())
}

#[test]
fn cancels_running_python_script_and_handles_missing_control_or_file() -> Result<(), String> {
    let dir = temp_dir("ferroschem_py_cancel")?;
    let sleep_script = dir.join("sleep.py");
    fs::write(&sleep_script, "import time\ntime.sleep(30)\n").map_err(|e| e.to_string())?;
    let dummy_disc = dir.join("session.json");
    fs::write(&dummy_disc, "{}").map_err(|e| e.to_string())?;

    let mut host = DesktopPythonHost::new(|| {});
    let mut ui = FerroSchemUi::new();

    // Missing control channel -> clean Failed status.
    let r1 = ui.request_run_python_script(Some(sleep_script.to_string_lossy().into_owned()), 5_000);
    host.dispatch_run(r1, sleep_script.clone(), None, 5_000);
    thread::sleep(Duration::from_millis(20));
    assert_eq!(host.pump(&mut ui), 1);
    assert!(matches!(
        ui.python_runner.status,
        PythonRunStatus::Failed { .. }
    ));

    // Real cancellation kills sleeping python3 promptly.
    let r2 =
        ui.request_run_python_script(Some(sleep_script.to_string_lossy().into_owned()), 30_000);
    host.dispatch_run(r2, sleep_script, Some(dummy_disc), 30_000);
    thread::sleep(Duration::from_millis(100));
    let t0 = Instant::now();
    ui.request_cancel_python_script();
    host.cancel(r2);

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if host.cancel_flags.lock().is_ok_and(|g| !g.contains_key(&r2)) {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let elapsed = t0.elapsed();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        elapsed < Duration::from_secs(3),
        "cancel took too long: {elapsed:?}"
    );
    assert!(matches!(ui.python_runner.status, PythonRunStatus::Idle));
    Ok(())
}
