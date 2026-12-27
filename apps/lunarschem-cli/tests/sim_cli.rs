// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end live `ngspice` integration tests for `lunarschem-cli sim`,
//! `lunarschem-cli exec --cmd sim.run`, and `lunarschem-cli sim-bridge`.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use lunarschem_engine::base64;
use lunarschem_sim::{NativeNgspiceBackend, parse_raw_bytes};
use lunarwave::{SignalData, analyze_bode};
use serde_json::{Value, json};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lunarschem_sim_cli_{prefix}_{}_{}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir)?;
        Ok(Self { path: dir })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct ChildGuard {
    child: Child,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lunarschem-cli")
}

fn ngspice_available() -> bool {
    NativeNgspiceBackend::default().probe_version().is_ok()
}

fn send_http_request(
    addr: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<(u16, String, Vec<u8>), Box<dyn std::error::Error>> {
    let mut stream = TcpStream::connect(addr)?;
    // Verilator compiles C++ for a Verilog block before the answer comes.
    stream.set_read_timeout(Some(Duration::from_secs(300)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;

    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    for &(k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes())?;
    if let Some(b) = body {
        stream.write_all(b)?;
    }
    stream.flush()?;

    let mut raw_resp = Vec::new();
    stream.read_to_end(&mut raw_resp)?;
    let split = raw_resp
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("missing HTTP header terminator")?;
    let head = std::str::from_utf8(raw_resp.get(..split).unwrap_or(&[]))?.to_owned();
    let resp_body = raw_resp.get(split + 4..).unwrap_or(&[]).to_vec();

    let status_line = head.lines().next().ok_or("empty status line")?;
    let code_str = status_line
        .split_ascii_whitespace()
        .nth(1)
        .ok_or("missing status code")?;
    let status = code_str.parse::<u16>()?;
    Ok((status, head, resp_body))
}

#[test]
fn cli_sim_runs_live_ngspice_on_deck_schematic_and_exec() -> Result<(), Box<dyn std::error::Error>>
{
    if !ngspice_available() {
        return Ok(());
    }
    let tmp = TempDirGuard::new("sim")?;

    // 1. Direct .cir deck with AC + PNG plot + measurements + raw-out
    let cir_path = tmp.path().join("rc.cir");
    let png_path = tmp.path().join("bode.png");
    let raw_path = tmp.path().join("rc.raw");
    let deck_out = tmp.path().join("prepared.cir");
    fs::write(
        &cir_path,
        "\
* RC Test
V1 in 0 DC 1 AC 1
R1 in out 1k
C1 out 0 1n
.control
ac dec 20 1k 10Meg
plot vdb(out)
.endc
.end
",
    )?;

    let out = Command::new(cli_bin())
        .args([
            "sim",
            &cir_path.to_string_lossy(),
            "--deck-out",
            &deck_out.to_string_lossy(),
            "--raw-out",
            &raw_path.to_string_lossy(),
            "--plot",
            &png_path.to_string_lossy(),
            "--signal",
            "v(out)",
            "--measure",
            "v(out)",
            "--json",
        ])
        .output()?;
    assert!(
        out.status.success(),
        "cli sim failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json_out: Value = serde_json::from_slice(&out.stdout)?;
    let f3db = json_out["measurements"][0]["bode"]["cutoff_3db_hz"]
        .as_f64()
        .ok_or("missing cutoff_3db_hz")?;
    assert!((f3db - 159_154.94).abs() / 159_154.94 < 0.03);
    assert!(fs::read(&png_path)?.starts_with(b"\x89PNG\r\n\x1a\n"));
    // The testbench's own block runs as written.
    assert!(fs::read_to_string(&deck_out)?.contains(".control"));
    assert!(parse_raw_bytes(&fs::read(&raw_path)?)?.plots.len() == 1);

    // 2. Real schematic + symbol library -> netlist -> ngspice -> SVG plot & OP summary
    let lib_dir = tmp.path().join("sym");
    fs::create_dir_all(&lib_dir)?;
    fs::write(
        lib_dir.join("res.sym"),
        "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value\" template=\"name=R1 value=1k\"}\nB 5 -2.5 -22.5 2.5 -17.5 {name=P dir=inout}\nB 5 -2.5 17.5 2.5 22.5 {name=M dir=inout}\n",
    )?;
    fs::write(
        lib_dir.join("vsource.sym"),
        "v {xschem version=3.4.8}\nK {type=vsource format=\"@name @pinlist @value\" template=\"name=V1 value=5\"}\nB 5 -2.5 -22.5 2.5 -17.5 {name=P dir=inout}\nB 5 -2.5 17.5 2.5 22.5 {name=M dir=inout}\n",
    )?;
    fs::write(
        lib_dir.join("gnd.sym"),
        "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=g1 lab=0\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
    )?;
    fs::write(
        lib_dir.join("code_shown.sym"),
        "v {xschem version=3.4.8}\nK {type=netlist_commands format=\"@value\" template=\"name=CODE1 value=\\\".op\\\"\"}\n",
    )?;
    let sch_path = tmp.path().join("divider.sch");
    fs::write(
        &sch_path,
        "\
v {xschem version=3.4.8}
N 0 20 100 20 {lab=VIN}
N 100 60 100 80 {lab=VOUT}
N 100 120 100 140 {}
N 0 60 0 140 {}
N 0 140 100 140 {}
C {vsource.sym} 0 40 0 0 {name=V1 value=\"DC 5\"}
C {res.sym} 100 40 0 0 {name=R1 value=1k}
C {res.sym} 100 100 0 0 {name=R2 value=1k}
C {gnd.sym} 0 140 0 0 {name=g1}
C {code_shown.sym} 200 0 0 0 {name=CODE1 value=\".op\"}
",
    )?;
    let sch_out = Command::new(cli_bin())
        .args([
            "sim",
            &sch_path.to_string_lossy(),
            "--lib",
            &lib_dir.to_string_lossy(),
            "--op-summary",
            "--json",
        ])
        .output()?;
    assert!(
        sch_out.status.success(),
        "schematic sim failed: {}",
        String::from_utf8_lossy(&sch_out.stderr)
    );
    let sch_json: Value = serde_json::from_slice(&sch_out.stdout)?;
    let voltages = sch_json["op_summary"]["node_voltages"]
        .as_array()
        .ok_or("missing OP voltages")?;
    let vout_op = voltages
        .iter()
        .find(|v| {
            v["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case("v(vout)"))
        })
        .and_then(|v| v["value"].as_f64())
        .ok_or("missing v(vout) OP voltage")?;
    assert!(
        (vout_op - 2.5).abs() < 1e-6,
        "expected 2.5V divider, got {vout_op}"
    );

    // 3. `lunarschem-cli exec` drives `sim.run` natively
    let exec_out = Command::new(cli_bin())
        .args([
            "exec",
            "--new",
            "--cmd",
            "sim.run",
            r#"{"deck":"* exec test\nV1 a 0 3.3\nR1 a b 1k\nR2 b 0 2k\n.op\n.end\n"}"#,
            "--cmd",
            "sim.op.summary",
            "{}",
            "--json",
        ])
        .output()?;
    assert!(
        exec_out.status.success(),
        "cli exec sim.run failed: {}",
        String::from_utf8_lossy(&exec_out.stderr)
    );
    let exec_json: Value = serde_json::from_slice(&exec_out.stdout)?;
    let op_v = exec_json["steps"][1]["result"]["node_voltages"]
        .as_array()
        .ok_or("missing exec OP voltages")?;
    let vb = op_v
        .iter()
        .find(|v| {
            v["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case("v(b)"))
        })
        .and_then(|v| v["value"].as_f64())
        .ok_or("missing v(b)")?;
    assert!((vb - 2.2).abs() < 1e-4, "expected 2.2V, got {vb}");
    Ok(())
}

#[test]
fn cli_sim_bridge_serves_health_cors_auth_safety_and_live_ngspice()
-> Result<(), Box<dyn std::error::Error>> {
    if !ngspice_available() {
        return Ok(());
    }

    let mut child = Command::new(cli_bin())
        .args(["sim-bridge", "--port", "0", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let stdout = child.stdout.take().ok_or("missing child stdout")?;
    let guard = ChildGuard { child };
    let mut reader = BufReader::new(stdout);
    let mut first_line = String::new();
    reader.read_line(&mut first_line)?;
    let startup: Value = serde_json::from_str(first_line.trim())?;
    let addr = startup["addr"].as_str().ok_or("missing addr")?;
    let token = startup["token"].as_str().ok_or("missing token")?;

    // 1. Allowed Origin health check
    let (status, head, body) = send_http_request(
        addr,
        "GET",
        "/health",
        &[("Origin", "http://localhost:5173")],
        None,
    )?;
    assert_eq!(status, 200);
    assert!(head.contains("Access-Control-Allow-Origin: http://localhost:5173"));
    let health: Value = serde_json::from_slice(&body)?;
    assert_eq!(health["status"], json!("ok"));

    // A token sent along is checked.
    let right = format!("Bearer {token}");
    for (sent, want) in [(right.as_str(), 200), ("Bearer wrong-token", 401)] {
        let (status, _, _) =
            send_http_request(addr, "GET", "/health", &[("Authorization", sent)], None)?;
        assert_eq!(status, want);
    }

    // 2. Disallowed Origin rejected with 403 and no ACAO header
    let (status_bad_origin, head_bad_origin, _) = send_http_request(
        addr,
        "GET",
        "/health",
        &[("Origin", "https://evil.example.com")],
        None,
    )?;
    assert_eq!(status_bad_origin, 403);
    assert!(!head_bad_origin.contains("Access-Control-Allow-Origin"));

    // 3. Unauthorized POST rejected with 401
    let sim_payload = serde_json::to_vec(&json!({
        "deck": "* bridge RC\nV1 in 0 DC 1 AC 1\nR1 in out 1k\nC1 out 0 1n\n.op\n.ac dec 20 1k 10Meg\n.end\n"
    }))?;
    let (status_unauth, _, _) = send_http_request(
        addr,
        "POST",
        "/v1/sim/run",
        &[("Authorization", "Bearer wrong-token")],
        Some(&sim_payload),
    )?;
    assert_eq!(status_unauth, 401);

    // 4. Dangerous `.control shell` rejected with 400
    let auth_hdr = format!("Bearer {token}");
    let evil_payload = serde_json::to_vec(&json!({
        "deck": "* evil\n.control\nshell id\n.endc\n.end\n"
    }))?;
    let (status_evil, _, _) = send_http_request(
        addr,
        "POST",
        "/v1/sim/run",
        &[("Authorization", &auth_hdr)],
        Some(&evil_payload),
    )?;
    assert_eq!(status_evil, 400);

    // 5. Valid authorized simulation succeeds and returns parseable `.raw`
    let (status_ok, _, body_ok) = send_http_request(
        addr,
        "POST",
        "/v1/sim/run",
        &[
            ("Authorization", &auth_hdr),
            ("Origin", "https://schem.lunareda.org"),
        ],
        Some(&sim_payload),
    )?;
    assert_eq!(status_ok, 200);
    let resp_json: Value = serde_json::from_slice(&body_ok)?;
    let raw_b64 = resp_json["raw_base64"]
        .as_str()
        .ok_or("missing raw_base64")?;
    let ds = parse_raw_bytes(&base64::decode(raw_b64)?)?;
    assert_eq!(ds.plots.len(), 2);

    let ac = ds
        .plots
        .iter()
        .find(|p| p.plot_name.to_ascii_lowercase().contains("ac"))
        .ok_or("missing AC plot")?;
    let freqs = ac.x_values().ok_or("missing AC freqs")?;
    let (_, sig) = ac.signal_by_name("v(out)").ok_or("missing v(out)")?;
    let SignalData::Complex(vals) = &sig.data else {
        return Err("expected complex AC samples".into());
    };
    let bode = analyze_bode(&freqs, vals).ok_or("bode failed")?;
    let f3db = bode.cutoff_3db_hz.ok_or("missing cutoff")?;
    assert!((f3db - 159_154.94).abs() / 159_154.94 < 0.03);

    // 6. Web Local Power Mode forwarding imported `.lib` files via `model_files`
    let model_payload = serde_json::to_vec(&json!({
        "deck": "* bridge with web model_files\n.include qa_models.lib\nV1 in 0 2.0\nD1 in 0 DQA\n.op\n.end\n",
        "model_files": [
            ["qa-m8-pdk/qa_models.lib", ".model DQA D\n"]
        ],
    }))?;
    let (status_model_ok, _, body_model_ok) = send_http_request(
        addr,
        "POST",
        "/v1/sim/run",
        &[
            ("Authorization", &auth_hdr),
            ("Origin", "http://127.0.0.1:8765"),
        ],
        Some(&model_payload),
    )?;
    assert_eq!(status_model_ok, 200);
    let model_json: Value = serde_json::from_slice(&body_model_ok)?;
    let model_b64 = model_json["raw_base64"]
        .as_str()
        .ok_or("missing raw_base64 for model_files")?;
    let model_ds = parse_raw_bytes(&base64::decode(model_b64)?)?;
    assert_eq!(model_ds.plots.len(), 1);

    // 7. Safe sanitized `spiceinit` succeeds over sim-bridge, while unsafe directive returns HTTP 400.
    let safe_init_payload = serde_json::to_vec(&json!({
        "deck": "* bridge safe spiceinit\nV1 in 0 1.5\nR1 in 0 1k\n.op\n.end\n",
        "spiceinit": "set ngbehavior=hsa ; safe\noption klu\n",
    }))?;
    let (status_safe_init, _, _) = send_http_request(
        addr,
        "POST",
        "/v1/sim/run",
        &[
            ("Authorization", &auth_hdr),
            ("Origin", "http://127.0.0.1:8765"),
        ],
        Some(&safe_init_payload),
    )?;
    assert_eq!(status_safe_init, 200);

    let unsafe_init_payload = serde_json::to_vec(&json!({
        "deck": "* bridge unsafe spiceinit\nV1 in 0 1.5\nR1 in 0 1k\n.op\n.end\n",
        "spiceinit": "shell whoami\n",
    }))?;
    let (status_unsafe_init, _, _) = send_http_request(
        addr,
        "POST",
        "/v1/sim/run",
        &[
            ("Authorization", &auth_hdr),
            ("Origin", "http://127.0.0.1:8765"),
        ],
        Some(&unsafe_init_payload),
    )?;
    assert_eq!(status_unsafe_init, 400);

    let loop_payload = serde_json::to_vec(&json!({
        "deck": "* bridge control loop\nV1 in 0 1.5\nR1 in 0 1k\n.control\nwhile true\nop\nend\n.endc\n.end\n",
    }))?;
    let (status_loop, _, _) = send_http_request(
        addr,
        "POST",
        "/v1/sim/run",
        &[
            ("Authorization", &auth_hdr),
            ("Origin", "http://127.0.0.1:8765"),
        ],
        Some(&loop_payload),
    )?;
    assert_eq!(status_loop, 400);

    drop(guard);
    Ok(())
}

#[test]
fn cli_lib_lists_searches_and_inspects_with_png() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("lib")?;
    let custom_dir = tmp.path().join("custom_lib");
    fs::create_dir_all(&custom_dir)?;
    fs::write(
        custom_dir.join("my_cap.lsym"),
        "(lunarschem_sym (version 1) (prop \"type\" \"capacitor\") (prop \"description\" \"Custom MOM cap\") (pin \"P\" (dir inout) (at 0 -20)))\n",
    )?;
    let out_png = tmp.path().join("opamp.png");

    let list_out = Command::new(cli_bin())
        .args([
            "lib",
            "list",
            "--lib",
            custom_dir.to_str().ok_or("utf8")?,
            "--json",
        ])
        .output()?;
    assert!(list_out.status.success());
    let list_json: Value = serde_json::from_slice(&list_out.stdout)?;
    assert!(list_json["total"].as_u64().unwrap_or(0) >= 29);

    let search_out = Command::new(cli_bin())
        .args(["lib", "search", "opamp", "--json"])
        .output()?;
    assert!(search_out.status.success());
    let search_json: Value = serde_json::from_slice(&search_out.stdout)?;
    assert_eq!(
        search_json["items"][0]["id"].as_str(),
        Some("devices/opamp_ideal.sym")
    );

    let inspect_out = Command::new(cli_bin())
        .args([
            "lib",
            "inspect",
            "devices/opamp_ideal.sym",
            "--png",
            out_png.to_str().ok_or("utf8")?,
            "--json",
        ])
        .output()?;
    assert!(inspect_out.status.success());
    assert!(out_png.is_file());
    assert!(fs::metadata(&out_png)?.len() > 100);
    Ok(())
}

#[test]
fn cli_sim_streams_raw_overlays_multi_corner_svg_and_measures()
-> Result<(), Box<dyn std::error::Error>> {
    use std::fmt::Write as _;

    let tmp = TempDirGuard::new("raw_overlay")?;
    let tt_raw = tmp.path().join("tt.raw");
    let ff_raw = tmp.path().join("ff.raw");
    let svg_out = tmp.path().join("overlay.svg");

    let build_tran = |npts: usize, v_scale: f64, dt: f64| -> String {
        let mut s = format!(
            "Title: * Stream CLI\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 3\nNo. Points: {npts}\nVariables:\n\t0\ttime\ttime\n\t1\tv(in)\tvoltage\n\t2\tv(out)\tvoltage\nValues:\n"
        );
        for i in 0..npts {
            let t = (i as f64) * dt;
            let vin = 3.3;
            let vout = v_scale * (1.0 - (-t / 1.5e-3).exp());
            let _ = writeln!(s, "{i}\t{t:.6e}\n\t{vin:.6e}\n\t{vout:.6e}");
        }
        s
    };

    fs::write(&tt_raw, build_tran(64, 3.0, 1e-4))?;
    fs::write(&ff_raw, build_tran(48, 3.8, 1.2e-4))?;

    let out = Command::new(cli_bin())
        .args([
            "sim",
            "--raw",
            tt_raw.to_str().ok_or("utf8")?,
            "--max-points",
            "16",
            "--signals",
            "v(out)",
            "--overlay-raw",
            ff_raw.to_str().ok_or("utf8")?,
            "--plot",
            svg_out.to_str().ok_or("utf8")?,
            "--measure",
            "v(out)",
            "--json",
        ])
        .output()?;
    assert!(
        out.status.success(),
        "cli sim --raw overlay failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let json_out: Value = serde_json::from_slice(&out.stdout)?;
    let plots = json_out["signals"]["plots"]
        .as_array()
        .ok_or("missing signals.plots")?;
    assert_eq!(plots.len(), 2);
    assert_eq!(plots[0]["corner"], json!("tt"));
    assert_eq!(plots[0]["downsampled"], json!(true));
    assert_eq!(plots[0]["source_points"], json!(64));
    assert!(plots[0]["point_count"].as_u64().is_some_and(|n| n <= 16));
    assert_eq!(plots[0]["signals"].as_array().map(Vec::len), Some(2));

    assert_eq!(plots[1]["corner"], json!("ff"));
    assert_eq!(plots[1]["downsampled"], json!(true));
    assert_eq!(plots[1]["source_points"], json!(48));
    assert!(plots[1]["point_count"].as_u64().is_some_and(|n| n <= 16));
    assert_eq!(plots[1]["signals"].as_array().map(Vec::len), Some(2));

    let corners_meas = json_out["measurements"][0]["corners"]
        .as_array()
        .ok_or("missing multi-corner measurements")?;
    assert_eq!(corners_meas.len(), 2);
    assert_eq!(corners_meas[0]["corner"], json!("tt"));
    assert_eq!(corners_meas[1]["corner"], json!("ff"));

    let svg_text = fs::read_to_string(&svg_out)?;
    assert!(svg_text.starts_with("<svg"));
    assert!(svg_text.contains("[tt, ff]"));
    assert!(svg_text.contains("v(out) [tt]"));
    assert!(svg_text.contains("v(out) [ff]"));

    // The measurements used to be printed only with `--json`.
    let text = Command::new(cli_bin())
        .args(["sim", "--measure", "v(out)", "--raw"])
        .arg(&tt_raw)
        .output()?;
    let text = String::from_utf8(text.stdout)?;
    let max = text.lines().find(|l| l.trim_start().starts_with("max "));
    assert!(max.is_some_and(|l| l.ends_with(" V")), "{text}");

    // Verify `--corner` combined with `--raw` exits with a clean validation error.
    let bad_corner = Command::new(cli_bin())
        .args([
            "sim",
            "--raw",
            tt_raw.to_str().ok_or("utf8")?,
            "--corner",
            "tt:27:tt",
        ])
        .output()?;
    assert!(!bad_corner.status.success());
    Ok(())
}

#[test]
fn cli_sim_corners_write_per_corner_deck_and_raw_outputs_and_overlay_merge()
-> Result<(), Box<dyn std::error::Error>> {
    if !ngspice_available() {
        return Ok(());
    }
    let tmp = TempDirGuard::new("corner_outputs")?;
    let cir_path = tmp.path().join("rc.cir");
    fs::write(
        &cir_path,
        "\
* RC Corner Output Test
V1 in 0 PULSE(0 1 0 1n 1n 5u 10u)
R1 in out 1k
C1 out 0 1n
.tran 50n 5u
.end
",
    )?;

    let deck_base = tmp.path().join("deck.cir");
    let raw_base = tmp.path().join("out.raw");
    let out = Command::new(cli_bin())
        .args([
            "sim",
            &cir_path.to_string_lossy(),
            "--corner",
            "tt:27",
            "--corner",
            "ff:-40",
            "--corner",
            "ss:125",
            "--deck-out",
            &deck_base.to_string_lossy(),
            "--raw-out",
            &raw_base.to_string_lossy(),
            "--measure",
            "v(out)",
            "--json",
        ])
        .output()?;
    assert!(
        out.status.success(),
        "cli sim multi-corner failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let json_out: Value = serde_json::from_slice(&out.stdout)?;
    let corner_reports = json_out["run"]["corners"]
        .as_array()
        .ok_or("missing run.corners")?;
    assert_eq!(corner_reports.len(), 3);
    for label in ["tt", "ff", "ss"] {
        let d = tmp.path().join(format!("deck_{label}.cir"));
        let r = tmp.path().join(format!("out_{label}.raw"));
        assert!(d.exists(), "missing per-corner deck {}", d.display());
        assert!(r.exists(), "missing per-corner raw {}", r.display());
    }
    assert_eq!(
        corner_reports[0]["deck_out"].as_str(),
        Some(tmp.path().join("deck_tt.cir").to_string_lossy().as_ref())
    );
    assert_eq!(
        corner_reports[2]["raw_out"].as_str(),
        Some(tmp.path().join("out_ss.raw").to_string_lossy().as_ref())
    );

    // Overlay merge of the 3 per-corner .raw files (`RQ-009` parity check).
    let svg_out = tmp.path().join("merged.svg");
    let overlay = Command::new(cli_bin())
        .args([
            "sim",
            "--raw",
            &tmp.path().join("out_tt.raw").to_string_lossy(),
            "--overlay-raw",
            &tmp.path().join("out_ff.raw").to_string_lossy(),
            "--overlay-raw",
            &tmp.path().join("out_ss.raw").to_string_lossy(),
            "--plot",
            &svg_out.to_string_lossy(),
            "--measure",
            "v(out)",
            "--json",
        ])
        .output()?;
    assert!(
        overlay.status.success(),
        "overlay merge failed: {}",
        String::from_utf8_lossy(&overlay.stderr)
    );
    let ov_json: Value = serde_json::from_slice(&overlay.stdout)?;
    let ov_plots = ov_json["signals"]["plots"]
        .as_array()
        .ok_or("missing overlay plots")?;
    assert_eq!(ov_plots.len(), 3);
    let svg_text = fs::read_to_string(&svg_out)?;
    assert!(svg_text.contains("[out_tt, out_ff, out_ss]"));

    // Directory targets + 1-corner exact path test.
    let dir_decks = tmp.path().join("dir_decks");
    let dir_raws = tmp.path().join("dir_raws");
    fs::create_dir_all(&dir_decks)?;
    fs::create_dir_all(&dir_raws)?;
    let single_out = Command::new(cli_bin())
        .args([
            "sim",
            &cir_path.to_string_lossy(),
            "--corner",
            "tt:27",
            "--deck-out",
            &dir_decks.to_string_lossy(),
            "--raw-out",
            &dir_raws.to_string_lossy(),
            "--json",
        ])
        .output()?;
    assert!(single_out.status.success());
    assert!(dir_decks.join("tt.cir").exists());
    assert!(dir_raws.join("tt.raw").exists());

    Ok(())
}

/// A design with a Verilog block runs through the Local Bridge: the bridge builds the block
/// with this machine's simulators and returns the digital waveform beside the `.raw` file.
/// Skips when ngspice or a simulator that builds blocks is missing.
#[test]
fn cli_sim_bridge_runs_a_design_with_a_verilog_block() -> Result<(), Box<dyn std::error::Error>> {
    if !ngspice_available() {
        return Ok(());
    }
    let mut child = Command::new(cli_bin())
        .args(["sim-bridge", "--port", "0", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().ok_or("missing child stdout")?;
    let guard = ChildGuard { child };
    let mut reader = BufReader::new(stdout);
    let mut first_line = String::new();
    reader.read_line(&mut first_line)?;
    let startup: Value = serde_json::from_str(first_line.trim())?;
    let addr = startup["addr"].as_str().ok_or("missing addr")?;
    let auth = format!(
        "Bearer {}",
        startup["token"].as_str().ok_or("missing token")?
    );
    let sims = &startup["hdl"]["simulators"];
    let can_build = ["icarus", "verilator"]
        .iter()
        .any(|s| sims[*s]["blocks"].get("Ok").is_some());
    if !can_build {
        eprintln!("skipped: no simulator here builds blocks ({sims})");
        return Ok(());
    }

    let counter = "module counter(input clk, output reg [1:0] q);\n\
                   initial q = 0;\n\
                   always @(posedge clk) q <= q + 1;\n\
                   endmodule\n";
    let deck = "* bridge mixed counter\n\
                Vclk clk 0 PULSE(0 1.8 2n 0.1n 0.1n 5n 10n)\n\
                Aclk [clk] [clk_d] lunar_adc_default\n\
                .model lunar_adc_default adc_bridge(in_low=0.9 in_high=0.9)\n\
                AU1 [clk_d] [q_1 q_0] null lunar_cosim_counter\n\
                .model lunar_cosim_counter d_cosim simulation=\"lunar-cosim:counter\"\n\
                .tran 0.1n 100n\n\
                .end\n";
    let payload = serde_json::to_vec(&json!({
        "deck": deck,
        "timeout_ms": 60_000,
        "cosim": {
            "jobs": [{
                "module": "counter",
                "language": "verilog",
                "request": {
                    "simulator": "icarus",
                    "files": [{ "path": "counter.v", "text": counter }],
                    "sources": ["counter.v"],
                    "top": "counter",
                },
            }],
            "digital_nodes": ["clk_d", "q_1", "q_0"],
        },
    }))?;
    let headers = [
        ("Authorization", auth.as_str()),
        ("Origin", "http://localhost:5173"),
    ];
    let (status, _, body) =
        send_http_request(addr, "POST", "/v1/sim/run", &headers, Some(&payload))?;
    let out: Value = serde_json::from_slice(&body)?;
    assert_eq!(status, 200, "{out}");
    assert!(
        out["log"]
            .as_str()
            .unwrap_or("")
            .contains("Digital block counter built with"),
        "{out}"
    );
    let vcd = lunarschem_engine::base64::decode(out["digital_vcd_base64"].as_str().unwrap_or(""))?;
    let text = String::from_utf8_lossy(&vcd);
    assert!(
        text.contains("q_1") && text.contains("$enddefinitions"),
        "{text}"
    );

    // A block whose source sits outside the project is refused before anything is built.
    let mut outside: Value = serde_json::from_slice(&payload)?;
    outside["cosim"]["jobs"][0]["request"]["files"][0]["path"] = json!("../counter.v");
    outside["cosim"]["jobs"][0]["request"]["sources"] = json!(["../counter.v"]);
    let (status, _, _) = send_http_request(
        addr,
        "POST",
        "/v1/sim/run",
        &headers,
        Some(&serde_json::to_vec(&outside)?),
    )?;
    assert_eq!(status, 400);
    drop(guard);
    Ok(())
}
