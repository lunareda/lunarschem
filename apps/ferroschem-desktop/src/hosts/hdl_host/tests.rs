// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `hosts::hdl_host`: the Digital panel's runs on worker threads.

use super::*;
use ferroschem_hdl::{Diagnostic, DumpFormat, HdlError, Severity, Simulator};
use ferroschem_ui_egui::{DigitalRunStatus, PlatformRequest};
use std::time::{Duration, Instant};

const TESTBENCH: &str = "module tb;\n  reg clk = 0;\n  initial #10 $finish;\nendmodule\n";

const DUMP: &str = "$timescale 1ns $end\n$scope module tb $end\n$var reg 1 ! clk $end\n$upscope $end\n$enddefinitions $end\n#0\n0!\n#5\n1!\n#10\n0!\n";

/// Answers at once, or waits for Stop when `hang` is set.
#[derive(Debug)]
struct MockIcarus {
    hang: bool,
}

impl HdlBackend for MockIcarus {
    fn simulator(&self) -> Simulator {
        Simulator::Icarus
    }

    fn version(&self) -> Result<String, HdlError> {
        Ok("mock 1.0".to_owned())
    }

    fn lint(&self, _request: &HdlRequest, _cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        Ok(HdlOutput {
            ok: false,
            diagnostics: vec![Diagnostic {
                file: Some("tb.v".to_owned()),
                line: Some(3),
                column: None,
                severity: Severity::Error,
                message: "syntax error".to_owned(),
                code: None,
            }],
            ..HdlOutput::default()
        })
    }

    fn run(&self, _request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        if self.hang {
            while !cancel.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(5));
            }
            return Err(HdlError::Run("stopped".to_owned()));
        }
        Ok(HdlOutput {
            ok: true,
            dump_bytes: DUMP.as_bytes().to_vec(),
            dump_format: Some(DumpFormat::Vcd),
            log: "VCD info: dumpfile opened\n".to_owned(),
            duration_ms: 3,
            ..HdlOutput::default()
        })
    }
}

fn host(hang: bool) -> DesktopHdlHost {
    let wake: Wake = Arc::new(Mutex::new(Box::new(|| {})));
    DesktopHdlHost::with_backends(vec![Arc::new(MockIcarus { hang })], wake)
}

fn ui_with_testbench() -> FerroSchemUi {
    let mut ui = FerroSchemUi::new();
    ui.set_digital_runs_available(true);
    ui.deliver_hdl_files(vec![ferroschem_ui_egui::OpenedHdlFile {
        path: "tb.v".to_owned(),
        text: TESTBENCH.to_owned(),
        disk_path: None,
    }]);
    let _ = ui.drain_platform_requests();
    ui
}

/// Hand the queued run to the host.
fn dispatch(ui: &mut FerroSchemUi, host: &DesktopHdlHost) {
    for request in ui.drain_platform_requests() {
        match request {
            PlatformRequest::RunHdl {
                run_id,
                tab_id,
                lint,
                request,
            } => host.dispatch(run_id, tab_id, lint, *request),
            PlatformRequest::CancelHdl { run_id } => host.cancel(run_id),
            _ => {}
        }
    }
}

fn pump_until_done(ui: &mut FerroSchemUi, host: &DesktopHdlHost) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while ui.digital.is_running() && Instant::now() < deadline {
        host.pump(ui);
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_run_loads_its_waveform_and_a_check_lists_its_errors() {
    let host = host(false);
    let mut ui = ui_with_testbench();

    ui.run_hdl(false);
    dispatch(&mut ui, &host);
    pump_until_done(&mut ui, &host);
    assert!(
        matches!(
            ui.digital.status,
            DigitalRunStatus::Finished { ok: true, .. }
        ),
        "{:?}",
        ui.digital.status
    );
    // In a tab of its own, which would close without results.
    let tab = ui.active_file_tab().map(|tab| tab.name().to_owned());
    assert!(tab.is_some_and(|name| name.ends_with(".vcd")));

    ui.run_hdl(true);
    dispatch(&mut ui, &host);
    pump_until_done(&mut ui, &host);
    assert_eq!(ui.digital.counts(), (1, 0));
    assert!(matches!(
        ui.digital.status,
        DigitalRunStatus::Finished { ok: false, .. }
    ));
}

#[test]
fn stop_ends_the_simulator_and_drops_its_answer() {
    let host = host(true);
    let mut ui = ui_with_testbench();
    ui.run_hdl(false);
    dispatch(&mut ui, &host);
    assert!(ui.digital.is_running());

    ui.stop_hdl();
    dispatch(&mut ui, &host);
    let deadline = Instant::now() + Duration::from_secs(5);
    while host.stops.lock().is_ok_and(|s| !s.is_empty()) && Instant::now() < deadline {
        host.pump(&mut ui);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(host.stops.lock().is_ok_and(|s| s.is_empty()));
    assert_eq!(
        ui.digital.status,
        DigitalRunStatus::Finished {
            summary: "Stopped".to_owned(),
            ok: false
        }
    );
}

#[test]
fn a_file_changed_on_disk_reloads_unless_it_has_edits() -> Result<(), String> {
    use crate::hosts::hdl_watch::HdlFileWatch;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("ferroschem_hdl_watch_{nanos}"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("tb.v");
    std::fs::write(&path, TESTBENCH).map_err(|e| e.to_string())?;
    let disk = path.to_string_lossy().into_owned();
    let mut ui = FerroSchemUi::new();
    ui.deliver_hdl_files(vec![ferroschem_ui_egui::OpenedHdlFile {
        path: "tb.v".to_owned(),
        text: TESTBENCH.to_owned(),
        disk_path: Some(disk.clone()),
    }]);
    let watch = HdlFileWatch::default();
    assert_eq!(
        watch.poll_now(&mut ui),
        0,
        "the first look only records the time"
    );

    let touch = |text: &str, secs: u64| -> Result<(), String> {
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        let file = std::fs::File::options()
            .write(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        let when = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        file.set_modified(when).map_err(|e| e.to_string())
    };
    touch("module tb; endmodule\n", 1_000)?;
    assert_eq!(watch.poll_now(&mut ui), 1);
    let file = ui.digital.files.first().ok_or("no file")?;
    assert_eq!(file.text, "module tb; endmodule\n");
    assert!(!file.is_dirty());

    if let Some(file) = ui.digital.active_file_mut() {
        file.text.push_str("// mine\n");
    }
    touch("module tb2; endmodule\n", 2_000)?;
    assert_eq!(watch.poll_now(&mut ui), 1);
    let file = ui.digital.files.first().ok_or("no file")?;
    assert!(file.text.ends_with("// mine\n"), "edits are kept");
    assert_eq!(file.disk_text.as_deref(), Some("module tb2; endmodule\n"));
    ui.digital.reload_from_disk();
    assert_eq!(
        ui.digital.files.first().map(|f| f.text.as_str()),
        Some("module tb2; endmodule\n")
    );
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
