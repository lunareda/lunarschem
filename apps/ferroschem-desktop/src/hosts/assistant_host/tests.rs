// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `hosts::assistant_host`.

use super::*;
use crate::platform_io::{FileDialogProvider, process_platform_requests};
use crate::python_host::DesktopPythonHost;
use crate::sim_host::DesktopSimHost;
use ferroschem_assistant::{MemorySecretStore, ProviderKind};
use ferroschem_sim::{SimBackend, SimError, SimOutput, SimRequest};
use ferroschem_ui_egui::PlatformRequest;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::time::Instant;

struct NoopDialogs;

impl FileDialogProvider for NoopDialogs {
    fn pick_open_file(&self) -> Option<std::path::PathBuf> {
        None
    }

    fn pick_library_folder(&self) -> Option<std::path::PathBuf> {
        None
    }

    fn pick_save_file(
        &self,
        _suggested_name: &str,
        _is_symbol: bool,
    ) -> Option<std::path::PathBuf> {
        None
    }

    fn pick_export_netlist(
        &self,
        _format: ferroschem_ui_egui::NetlistExportFormat,
        _suggested_name: &str,
    ) -> Option<std::path::PathBuf> {
        None
    }

    fn pick_open_raw(&self) -> Option<std::path::PathBuf> {
        None
    }

    fn pick_save_raw(&self, _suggested_name: &str) -> Option<std::path::PathBuf> {
        None
    }

    fn pick_save_plot(&self, _suggested_name: &str, _mime: &str) -> Option<std::path::PathBuf> {
        None
    }

    fn pick_open_python_script(&self) -> Option<std::path::PathBuf> {
        None
    }

    fn pick_open_script_file(&self) -> Option<std::path::PathBuf> {
        None
    }
}

struct CapturedRequest {
    headers_lower: Vec<(String, String)>,
    body: String,
}

type MockServerHandle = thread::JoinHandle<Result<Vec<CapturedRequest>, String>>;

/// Minimal loopback HTTP/1.1 mock server handling a fixed list of `(status, json_body)` replies.
fn spawn_mock_http_server(
    responses: Vec<(u16, String)>,
) -> Result<(String, MockServerHandle), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let url = format!("http://{addr}/v1/chat/completions");

    let handle = thread::spawn(move || -> Result<Vec<CapturedRequest>, String> {
        let mut captured = Vec::with_capacity(responses.len());
        for (status, resp_body) in responses {
            let (mut stream, _) = listener.accept().map_err(|e| e.to_string())?;
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .map_err(|e| e.to_string())?;

            let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
            let mut request_line = String::new();
            reader
                .read_line(&mut request_line)
                .map_err(|e| e.to_string())?;

            let mut headers_lower = Vec::new();
            let mut content_len = 0_usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).map_err(|e| e.to_string())?;
                let trimmed = line.trim_end_matches(['\r', '\n']);
                if trimmed.is_empty() {
                    break;
                }
                if let Some((name, val)) = trimmed.split_once(':') {
                    let lower_name = name.trim().to_ascii_lowercase();
                    let trimmed_val = val.trim().to_owned();
                    if lower_name == "content-length" {
                        content_len = trimmed_val.parse::<usize>().unwrap_or(0);
                    }
                    headers_lower.push((lower_name, trimmed_val));
                }
            }

            let mut body_buf = vec![0_u8; content_len];
            reader
                .read_exact(&mut body_buf)
                .map_err(|e| e.to_string())?;
            let body = String::from_utf8(body_buf).map_err(|e| e.to_string())?;
            captured.push(CapturedRequest {
                headers_lower,
                body,
            });

            let reason = match status {
                200 => "OK",
                401 => "Unauthorized",
                _ => "Error",
            };
            let raw = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                resp_body.len()
            );
            stream
                .write_all(raw.as_bytes())
                .map_err(|e| e.to_string())?;
            stream.flush().map_err(|e| e.to_string())?;
        }
        Ok(captured)
    });

    Ok((url, handle))
}

#[test]
fn ureq_transport_rejects_non_http_schemes_and_oversized_bodies() -> Result<(), String> {
    let mut transport = UreqTransport::with_max_response_bytes(32);
    let bad = transport.send(HttpRequest {
        url: "file:///etc/passwd".into(),
        headers: Vec::new(),
        body: "{}".into(),
    });
    assert!(bad.is_err());

    let (url, server) = spawn_mock_http_server(vec![(200, "x".repeat(64))])?;
    let oversized = transport.send(HttpRequest {
        url,
        headers: Vec::new(),
        body: "{}".into(),
    });
    let _ = server.join();
    assert!(oversized.is_err());
    Ok(())
}

#[test]
fn desktop_assistant_e2e_http_tool_loop_stages_approves_and_undoes_in_one_step()
-> Result<(), String> {
    let tool_round_body = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "",
                "tool_calls": [{
                    "id": "call_add_wire_1",
                    "type": "function",
                    "function": {
                        "name": "sch_wire_add",
                        "arguments": "{\"a\":[0,0],\"b\":[60,0],\"lab\":\"VOUT\"}"
                    }
                }]
            }
        }]
    })
    .to_string();

    let final_reply_body = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "Proposed adding wire VOUT for your review."
            }
        }]
    })
    .to_string();

    let (url, server) =
        spawn_mock_http_server(vec![(200, tool_round_body), (200, final_reply_body)])?;

    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_clone = Arc::clone(&wakes);
    let mut host =
        DesktopAssistantHost::with_secret_store(Box::new(MemorySecretStore::new()), move || {
            wakes_clone.fetch_add(1, Ordering::AcqRel);
        });

    let mut ui = FerroSchemUi::new();
    ui.new_schematic();
    assert!(!ui.show_ai_features);
    assert!(ui.pending_platform_requests().is_empty());

    // Enable AI features, configure BYOA loopback endpoint, and save API key through host store.
    ui.set_show_ai_features(true);
    ui.assistant.session.config.provider = ProviderKind::OpenAiCompatible;
    ui.assistant.session.config.endpoint_url = url;
    ui.assistant.session.config.model = "local-test-model".to_owned();
    ui.save_assistant_api_key(SecretString::new("sk-e2e-test-key"));
    assert!(matches!(
        ui.pending_platform_requests(),
        [PlatformRequest::AssistantSecretSave { .. }]
    ));
    let mut lib_dirs = Vec::new();
    let sim_host = DesktopSimHost::new(|| {});
    let python_host = DesktopPythonHost::new(|| {});
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &NoopDialogs,
            &mut host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );

    // Verify secret persists in host SecretStore across a fresh UI session (simulating restart).
    let mut fresh_ui = FerroSchemUi::new();
    fresh_ui.set_show_ai_features(true);
    fresh_ui.toggle_assistant_panel(); // emits AssistantSecretLoad
    assert!(matches!(
        fresh_ui.pending_platform_requests(),
        [PlatformRequest::AssistantSecretLoad { .. }]
    ));
    assert_eq!(
        process_platform_requests(
            &mut fresh_ui,
            &mut lib_dirs,
            &NoopDialogs,
            &mut host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );
    assert!(fresh_ui.assistant.has_api_key());

    // Send user prompt -> spawns real background ureq HTTP worker -> 2 rounds -> staged proposal.
    ui.assistant.prompt_draft = "Add a wire named VOUT from (0,0) to (60,0).".to_owned();
    let _req_id = ui.send_assistant_prompt()?;
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &NoopDialogs,
            &mut host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    while ui.assistant.is_busy() && Instant::now() < deadline {
        if host.pump_responses(&mut ui) > 0 {
            assert_eq!(
                process_platform_requests(
                    &mut ui,
                    &mut lib_dirs,
                    &NoopDialogs,
                    &mut host,
                    &sim_host,
                    &python_host,
                    None,
                ),
                None
            );
        }
        thread::sleep(Duration::from_millis(2));
    }

    assert!(
        !ui.assistant.is_busy(),
        "assistant turn timed out; error={:?}",
        ui.assistant.last_error
    );
    assert_eq!(ui.assistant.last_error, None);
    assert!(wakes.load(Ordering::Acquire) >= 2);

    // Verify HTTP requests received by the loopback server.
    let captured = server
        .join()
        .map_err(|_| "mock HTTP server thread panicked".to_owned())??;
    assert_eq!(captured.len(), 2);
    let auth_ok = captured[0]
        .headers_lower
        .iter()
        .any(|(k, v)| k == "authorization" && v == "Bearer sk-e2e-test-key");
    assert!(auth_ok, "expected Bearer token header on round 1");
    let round2_json: Value = serde_json::from_str(&captured[1].body).map_err(|e| e.to_string())?;
    assert!(
        round2_json.to_string().contains("\"staged\":true")
            || round2_json.to_string().contains("\\\"staged\\\":true"),
        "round 2 should include staged tool result: {}",
        captured[1].body
    );

    // Review-before-apply is true: schematic must still have 0 wires until explicitly approved!
    let wire_count_before = ui
        .session
        .execute("sch.wire.count", &Value::Null)
        .map_err(|e| e.to_string())?;
    assert_eq!(wire_count_before, json!(0));
    assert_eq!(ui.session.proposals().len(), 1);
    let proposal_id = ui.session.proposals()[0].id;
    assert_eq!(ui.session.proposals()[0].diff.added_wires.len(), 1);

    // Approve -> applies wire as 1 grouped undo step; single edit.undo reverts cleanly to 0 wires.
    ui.approve_proposal(proposal_id, false)?;
    assert!(ui.session.proposals().is_empty());
    let wire_count_after = ui
        .session
        .execute("sch.wire.count", &Value::Null)
        .map_err(|e| e.to_string())?;
    assert_eq!(wire_count_after, json!(1));

    ui.session
        .execute("edit.undo", &Value::Null)
        .map_err(|e| e.to_string())?;
    let wire_count_undone = ui
        .session
        .execute("sch.wire.count", &Value::Null)
        .map_err(|e| e.to_string())?;
    assert_eq!(wire_count_undone, json!(0));
    Ok(())
}

#[test]
fn desktop_assistant_surfaces_non_2xx_http_errors_without_leaking_key() -> Result<(), String> {
    let (url, server) = spawn_mock_http_server(vec![(
        401,
        r#"{"error":{"message":"invalid api key"}}"#.to_owned(),
    )])?;
    let mut host =
        DesktopAssistantHost::with_secret_store(Box::new(MemorySecretStore::new()), || {});

    let mut ui = FerroSchemUi::new();
    ui.set_show_ai_features(true);
    ui.assistant.session.config.endpoint_url = url;
    ui.assistant.session.config.model = "local-model".to_owned();
    ui.save_assistant_api_key(SecretString::new("sk-top-secret-never-log"));
    let mut lib_dirs = Vec::new();
    let sim_host = DesktopSimHost::new(|| {});
    let python_host = DesktopPythonHost::new(|| {});
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &NoopDialogs,
            &mut host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );

    ui.assistant.prompt_draft = "List nets".to_owned();
    let _ = ui.send_assistant_prompt()?;
    assert_eq!(
        process_platform_requests(
            &mut ui,
            &mut lib_dirs,
            &NoopDialogs,
            &mut host,
            &sim_host,
            &python_host,
            None,
        ),
        None
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    while ui.assistant.is_busy() && Instant::now() < deadline {
        let _ = host.pump_responses(&mut ui);
        thread::sleep(Duration::from_millis(2));
    }

    let _ = server.join();
    assert!(!ui.assistant.is_busy());
    let err = ui.assistant.last_error.as_deref().unwrap_or("");
    assert!(err.contains("401"), "expected HTTP 401 error, got `{err}`");
    assert!(!err.contains("sk-top-secret-never-log"));
    Ok(())
}

/// A simulator that runs until it is told to end, or stopped.
#[derive(Debug, Clone, Default)]
struct WaitingSimulator {
    end: Arc<AtomicBool>,
    was_stopped: Arc<AtomicBool>,
}

impl SimBackend for WaitingSimulator {
    fn name(&self) -> &'static str {
        "waiting"
    }

    fn run(&self, request: &SimRequest) -> Result<SimOutput, SimError> {
        self.run_until(request, &AtomicBool::new(false))
    }

    fn run_until(&self, _: &SimRequest, stop: &AtomicBool) -> Result<SimOutput, SimError> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.end.load(Ordering::SeqCst) && Instant::now() < deadline {
            if stop.load(Ordering::SeqCst) {
                self.was_stopped.store(true, Ordering::SeqCst);
                return Err(SimError::Stopped);
            }
            thread::sleep(Duration::from_millis(2));
        }
        Ok(SimOutput {
            raw_bytes: b"Title: t\nDate: d\nPlotname: Operating Point\nFlags: real\nNo. Variables: 1\nNo. Points: 1\nVariables:\n\t0\tv(out)\tvoltage\nValues:\n0\t1.5\n".to_vec(),
            log: String::new(),
            exit_code: 0,
            duration_ms: 1,
            simulator_version: None,
            digital_vcd: None,
        })
    }
}

/// A simulation that the assistant starts holds up neither the window nor the calls after it, and Stop
/// ends its program.
#[test]
fn an_assistants_simulation_runs_beside_the_window_and_can_be_stopped() -> Result<(), String> {
    let call = |id: &str, name: &str, arguments: &str| json!({ "id": id, "type": "function", "function": { "name": name, "arguments": arguments } });
    let calls = [
        call("wire", "sch_wire_add", r#"{"a":[0,0],"b":[60,0]}"#),
        call("sim", "sim_run", r#"{"analysis":"op"}"#),
        call("count", "sch_wire_count", "{}"),
    ];
    let asks = HttpResponse {
        status: 200,
        body: json!({ "choices": [{ "message": { "role": "assistant", "content": "", "tool_calls": calls } }] })
            .to_string(),
    };
    let simulator = WaitingSimulator::default();
    let mut host =
        DesktopAssistantHost::with_secret_store(Box::new(MemorySecretStore::new()), || {});
    let mut ui = FerroSchemUi::new();
    ui.new_schematic();
    ui.session
        .set_sim_backend(Some(Box::new(simulator.clone())));
    ui.set_show_ai_features(true);
    ui.assistant.session.config.provider = ProviderKind::OpenAiCompatible;
    ui.assistant.session.config.endpoint_url = "http://127.0.0.1:9/v1".to_owned();
    ui.assistant.session.config.model = "test".to_owned();
    ui.save_assistant_api_key(SecretString::new("key"));

    // Ask, and hand the program that the model wants to the host. This returns while it runs.
    let ask = |ui: &mut FerroSchemUi, host: &mut DesktopAssistantHost| -> Result<(), String> {
        ui.assistant.prompt_draft = "Simulate it".to_owned();
        let request = ui.send_assistant_prompt()?;
        ui.drain_platform_requests();
        ui.handle_assistant_http_response(request, Ok(asks.clone()));
        let requests = ui.drain_platform_requests();
        let [PlatformRequest::AssistantRun { request_id, run }] = requests.as_slice() else {
            return Err(format!(
                "expected a run, got {requests:?}; {:?}",
                ui.assistant.last_error
            ));
        };
        host.start_run(*request_id, run.take().ok_or("no run")?);
        Ok(())
    };
    ask(&mut ui, &mut host)?;
    assert_eq!(host.pump_responses(&mut ui), 0);
    assert!(ui.assistant.is_busy());

    simulator.end.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(10);
    while host.pump_responses(&mut ui) == 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(2));
    }
    // The model hears of all three calls, in their order, and the results are in the document.
    let answered = ui.assistant.session.messages().last().ok_or("no message")?;
    let names: Vec<(&str, bool)> = answered
        .tool_results
        .iter()
        .map(|r| (r.tool_call_id.as_str(), r.is_error))
        .collect();
    assert_eq!(names, [("wire", false), ("sim", false), ("count", false)]);
    assert!(ui.session.sim_dataset().is_some());
    ui.stop_assistant_turn();
    ui.drain_platform_requests();

    simulator.end.store(false, Ordering::SeqCst);
    ask(&mut ui, &mut host)?;
    ui.stop_assistant_turn();
    assert!(matches!(
        ui.drain_platform_requests().as_slice(),
        [PlatformRequest::AssistantRunStop]
    ));
    host.stop_runs();
    drop(host);
    assert!(simulator.was_stopped.load(Ordering::SeqCst));
    assert!(!ui.assistant.is_busy());
    Ok(())
}
