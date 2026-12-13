// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const COUNTER: &str = "module counter(input clk, output reg [1:0] q);\n\
                       initial q = 0;\n\
                       always @(posedge clk) q <= q + 1;\n\
                       endmodule\n";

fn bridge(trust_hdl: bool) -> HdlBridge {
    HdlBridge {
        backends: ferroschem_hdl::native::native_backends(),
        trust_hdl,
        timeout_ms: 5_000,
    }
}

fn request(path: &str, text: &str) -> Value {
    json!({ "request": {
        "simulator": "icarus",
        "files": [{ "path": path, "text": text }],
        "sources": [path],
    } })
}

fn post(b: &HdlBridge, body: &Value, lint: bool) -> Reply {
    b.handle(body.to_string().as_bytes(), lint)
}

#[test]
fn paths_outside_the_project_and_bad_bodies_are_refused() {
    let b = bridge(false);
    for path in ["../up.v", "/etc/abs.v", "c:/win.v", "a\\b.v"] {
        let (status, _, body) = post(&b, &request(path, COUNTER), true);
        assert_eq!(status, 400, "{path}: {body}");
    }
    assert_eq!(b.handle(b"not json", true).0, 400);
    assert_eq!(b.handle(b"{}", true).0, 400);
}

#[test]
fn code_that_runs_commands_needs_trust_hdl() {
    let tb = "module tb; initial $system(\"rm -rf x\"); endmodule\n";
    let (status, _, body) = post(&bridge(false), &request("tb.v", tb), true);
    assert_eq!(status, 400, "{body}");
    let mut trusted = request("tb.v", tb);
    trusted["request"]["trusted"] = json!(true);
    let (status, _, body) = post(&bridge(false), &trusted, true);
    assert_eq!(status, 400, "{body}");
    assert!(body["error"].as_str().unwrap_or("").contains("--trust-hdl"));
}

#[test]
fn the_bridge_time_limit_caps_every_run() -> Result<(), HdlError> {
    let b = bridge(false);
    let mut req: HdlRequest = serde_json::from_value(request("a.v", COUNTER)["request"].clone())
        .map_err(|e| HdlError::Invalid(e.to_string()))?;
    req.timeout_ms = 10 * 60_000;
    b.admit(&mut req)?;
    assert_eq!(req.timeout_ms, 5_000);
    req.timeout_ms = 0;
    b.admit(&mut req)?;
    assert_eq!(req.timeout_ms, 5_000);
    Ok(())
}

#[test]
fn a_mixed_run_with_too_many_blocks_is_refused() {
    let b = bridge(false);
    let job = json!({ "module": "counter", "language": "verilog", "request": {
        "simulator": "icarus", "files": [], "sources": [] } });
    let plan = json!({ "jobs": vec![job; MAX_BLOCKS + 1], "digital_nodes": [] });
    let mut req = SimRequest {
        deck: "* empty\n.end\n".into(),
        timeout_ms: 1_000,
        working_dir: None,
        extra_files: Vec::new(),
        cosim: Default::default(),
        spiceinit: None,
    };
    assert!(matches!(b.build_blocks(&mut req, &plan), Err((413, _, _))));
    // No jobs: nothing is built and the deck is left alone.
    let none = b.build_blocks(&mut req, &json!({ "jobs": [] }));
    assert_eq!(none.ok().as_deref(), Some(""));
    assert_eq!(req.deck, "* empty\n.end\n");
}

/// A lint and a run through the bridge, when Icarus Verilog is installed.
#[test]
fn icarus_lints_and_runs_through_the_bridge() {
    let b = bridge(false);
    if backend_for(&b.backends, Simulator::Icarus).is_none_or(|x| x.version().is_err()) {
        eprintln!("skipped: Icarus Verilog is not installed");
        return;
    }
    let (status, _, body) = post(&b, &request("counter.v", COUNTER), true);
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["ok"], json!(true), "{body}");

    let tb = "`timescale 1ns/1ps\nmodule tb; reg clk = 0; wire [1:0] q;\n\
              counter u(.clk(clk), .q(q)); always #5 clk = ~clk;\n\
              initial #50 $finish; endmodule\n";
    let mut run = request("counter.v", COUNTER);
    if let Some(files) = run["request"]["files"].as_array_mut() {
        files.push(json!({ "path": "tb.v", "text": tb }));
    }
    run["request"]["sources"] = json!(["counter.v", "tb.v"]);
    run["request"]["top"] = json!("tb");
    let (status, _, body) = post(&b, &run, false);
    assert_eq!(status, 200, "{body}");
    let dump = body["dump_base64"].as_str().unwrap_or("");
    assert!(!dump.is_empty(), "{body}");
    let health = b.health();
    assert!(
        health["simulators"]["icarus"]["version"].is_string(),
        "{health}"
    );
}
