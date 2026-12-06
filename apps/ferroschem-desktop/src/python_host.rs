// SPDX-License-Identifier: GPL-3.0-or-later
//! Opt-in non-blocking local Python script runner for `apps/ferroschem-desktop`.
//!
//! Spawns `python3` only when the user explicitly triggers
//! [`ferroschem_ui_egui::PlatformRequest::RunPythonScript`] (never on schematic open
//! and never callable by AI/MCP), injects `FERROSCHEM_SESSION_FILE` and `PYTHONPATH`
//! pointing at `python/ferroschem/`, streams bounded stdout/stderr without pipe
//! deadlocks, and supports cancellation and timeout reaping.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use ferroschem_ui_egui::{FerroSchemUi, PythonScriptDelivery};

const MAX_PYTHON_OUTPUT_BYTES: usize = 1024 * 1024;
const MIN_TIMEOUT_MS: u64 = 1_000;
const MAX_TIMEOUT_MS: u64 = 300_000;

struct PythonWorkerEvent {
    run_id: u64,
    outcome: Result<PythonScriptDelivery, String>,
}

/// Asynchronous desktop runner for user-triggered local `.py` scripts.
pub(crate) struct DesktopPythonHost {
    python_bin: PathBuf,
    sdk_dir: Option<PathBuf>,
    tx: mpsc::Sender<PythonWorkerEvent>,
    rx: mpsc::Receiver<PythonWorkerEvent>,
    cancel_flags: Arc<Mutex<BTreeMap<u64, Arc<AtomicBool>>>>,
    cancelled_runs: Arc<Mutex<BTreeSet<u64>>>,
    wake: Arc<Mutex<Box<dyn Fn() + Send + Sync>>>,
}

impl DesktopPythonHost {
    #[must_use]
    pub(crate) fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let python_bin = env::var_os("FERROSCHEM_PYTHON_BIN")
            .filter(|v| !v.is_empty())
            .map_or_else(|| PathBuf::from("python3"), PathBuf::from);
        let sdk_dir = discover_python_sdk_dir();
        let (tx, rx) = mpsc::channel();
        Self {
            python_bin,
            sdk_dir,
            tx,
            rx,
            cancel_flags: Arc::new(Mutex::new(BTreeMap::new())),
            cancelled_runs: Arc::new(Mutex::new(BTreeSet::new())),
            wake: Arc::new(Mutex::new(Box::new(wake))),
        }
    }

    pub(crate) fn set_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut guard) = self.wake.lock() {
            *guard = Box::new(wake);
        }
    }

    pub(crate) fn dispatch_run(
        &self,
        run_id: u64,
        script_path: PathBuf,
        session_file: Option<PathBuf>,
        timeout_ms: u64,
    ) {
        let Some(disc_path) = session_file else {
            let _ = self.tx.send(PythonWorkerEvent {
                run_id,
                outcome: Err(
                    "desktop control channel is disabled (`--no-control`); cannot attach Python SDK"
                        .to_owned(),
                ),
            });
            self.notify_wake();
            return;
        };

        if !script_path.is_file() {
            let _ = self.tx.send(PythonWorkerEvent {
                run_id,
                outcome: Err(format!(
                    "Python script `{}` was not found",
                    script_path.display()
                )),
            });
            self.notify_wake();
            return;
        }
        let resolved_script = fs::canonicalize(&script_path).unwrap_or_else(|_| {
            if script_path.is_relative() {
                env::current_dir()
                    .map_or_else(|_| script_path.clone(), |cwd| cwd.join(&script_path))
            } else {
                script_path.clone()
            }
        });

        let cancel_flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.cancel_flags.lock() {
            guard.insert(run_id, Arc::clone(&cancel_flag));
        }

        let python_bin = self.python_bin.clone();
        let sdk_dir = self.sdk_dir.clone();
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        let cancel_flags = Arc::clone(&self.cancel_flags);
        let timeout = Duration::from_millis(timeout_ms.clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS));

        thread::spawn(move || {
            let outcome = run_python_subprocess(
                &python_bin,
                sdk_dir.as_deref(),
                &resolved_script,
                &disc_path,
                timeout,
                &cancel_flag,
            );
            if let Ok(mut guard) = cancel_flags.lock() {
                guard.remove(&run_id);
            }
            let _ = tx.send(PythonWorkerEvent { run_id, outcome });
            if let Ok(cb) = wake.lock() {
                cb();
            }
        });
    }

    pub(crate) fn cancel(&self, run_id: u64) {
        if let Ok(mut guard) = self.cancelled_runs.lock() {
            guard.insert(run_id);
        }
        if let Ok(guard) = self.cancel_flags.lock()
            && let Some(flag) = guard.get(&run_id)
        {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub(crate) fn pump(&mut self, ui: &mut FerroSchemUi) -> usize {
        let mut count = 0usize;
        while let Ok(ev) = self.rx.try_recv() {
            let is_cancelled = self
                .cancelled_runs
                .lock()
                .is_ok_and(|mut g| g.remove(&ev.run_id));
            if is_cancelled {
                continue;
            }
            ui.deliver_python_script_result(ev.run_id, ev.outcome);
            count = count.saturating_add(1);
        }
        count
    }

    fn notify_wake(&self) {
        if let Ok(cb) = self.wake.lock() {
            cb();
        }
    }
}

impl Drop for DesktopPythonHost {
    fn drop(&mut self) {
        if let Ok(guard) = self.cancel_flags.lock() {
            for flag in guard.values() {
                flag.store(true, Ordering::SeqCst);
            }
        }
    }
}

fn discover_python_sdk_dir() -> Option<PathBuf> {
    if let Some(env_dir) = env::var_os("FERROSCHEM_PYTHON_SDK").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(env_dir);
        if p.join("ferroschem").is_dir() {
            return Some(p);
        }
    }
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for ancestor in [dir, dir.parent().unwrap_or(dir)] {
            let cand = ancestor.join("python");
            if cand.join("ferroschem").is_dir() {
                return Some(cand);
            }
        }
    }
    #[cfg(debug_assertions)]
    {
        let manifest_sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../python");
        if manifest_sdk.join("ferroschem").is_dir() {
            return Some(manifest_sdk);
        }
    }
    None
}

fn build_pythonpath(sdk_dir: Option<&Path>, existing: Option<&OsStr>) -> Option<OsString> {
    let mut parts: Vec<PathBuf> = Vec::new();
    if let Some(sdk) = sdk_dir {
        parts.push(sdk.to_path_buf());
    }
    if let Some(prev) = existing
        && !prev.is_empty()
    {
        parts.extend(env::split_paths(prev));
    }
    if parts.is_empty() {
        None
    } else {
        env::join_paths(parts).ok()
    }
}

fn run_python_subprocess(
    python_bin: &Path,
    sdk_dir: Option<&Path>,
    script_path: &Path,
    session_file: &Path,
    timeout: Duration,
    cancel_flag: &AtomicBool,
) -> Result<PythonScriptDelivery, String> {
    let mut cmd = Command::new(python_bin);
    cmd.arg(script_path)
        .env("FERROSCHEM_SESSION_FILE", session_file)
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if let Some(parent) = script_path.parent()
        && !parent.as_os_str().is_empty()
    {
        cmd.current_dir(parent);
    }
    if let Some(pp) = build_pythonpath(sdk_dir, env::var_os("PYTHONPATH").as_deref()) {
        cmd.env("PYTHONPATH", pp);
    }

    let started = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to launch `{}`: {e}", python_bin.display()))?;

    let (out_tx, out_rx) = mpsc::channel();
    let (err_tx, err_rx) = mpsc::channel();
    let stdout_handle = child.stdout.take().map(|p| {
        thread::spawn(move || {
            let _ = out_tx.send(read_bounded_pipe(p, MAX_PYTHON_OUTPUT_BYTES));
        })
    });
    let stderr_handle = child.stderr.take().map(|p| {
        thread::spawn(move || {
            let _ = err_tx.send(read_bounded_pipe(p, MAX_PYTHON_OUTPUT_BYTES));
        })
    });

    let status = loop {
        if cancel_flag.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let stdout = if stdout_handle.is_some() {
                out_rx
                    .recv_timeout(Duration::from_millis(250))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let stderr = if stderr_handle.is_some() {
                err_rx
                    .recv_timeout(Duration::from_millis(250))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            drop(stdout_handle);
            drop(stderr_handle);
            return Ok(PythonScriptDelivery {
                exit_code: None,
                stdout,
                stderr,
                duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                cancelled: true,
            });
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_rx.recv_timeout(Duration::from_millis(250));
                    let _ = err_rx.recv_timeout(Duration::from_millis(250));
                    drop(stdout_handle);
                    drop(stderr_handle);
                    return Err(format!(
                        "Python script exceeded {} ms timeout",
                        timeout.as_millis()
                    ));
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_rx.recv_timeout(Duration::from_millis(250));
                let _ = err_rx.recv_timeout(Duration::from_millis(250));
                drop(stdout_handle);
                drop(stderr_handle);
                return Err(format!("failed waiting on python3: {e}"));
            }
        }
    };

    let stdout = if stdout_handle.is_some() {
        out_rx
            .recv_timeout(Duration::from_millis(500))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let stderr = if stderr_handle.is_some() {
        err_rx
            .recv_timeout(Duration::from_millis(500))
            .unwrap_or_default()
    } else {
        String::new()
    };
    if let Some(h) = stdout_handle {
        let _ = h.join();
    }
    if let Some(h) = stderr_handle {
        let _ = h.join();
    }
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

    Ok(PythonScriptDelivery {
        exit_code: status.code(),
        stdout,
        stderr,
        duration_ms,
        cancelled: false,
    })
}

fn read_bounded_pipe<R: Read>(mut reader: R, max_bytes: usize) -> String {
    let mut buf = Vec::new();
    let _ = (&mut reader)
        .take(max_bytes.saturating_add(1) as u64)
        .read_to_end(&mut buf);
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
        // Drain excess bytes so the child process does not receive SIGPIPE.
        let _ = io::copy(&mut reader, &mut io::sink());
    }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if truncated {
        text.push_str("\n[output truncated at 1 MiB]");
    }
    text
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use ferroschem_mcp::ControlServer;
    use ferroschem_ui_egui::PythonRunStatus;
    use serde_json::json;

    use super::*;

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
        let r1 =
            ui.request_run_python_script(Some(sleep_script.to_string_lossy().into_owned()), 5_000);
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
}
