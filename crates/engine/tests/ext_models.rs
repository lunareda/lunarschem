// SPDX-License-Identifier: GPL-3.0-or-later
//! External model import end to end: inspect, test circuit, import as a symbol,
//! place it, netlist it and simulate the schematic.
use ferroschem_engine::Session;
use ferroschem_sim::NativeNgspiceBackend;
use serde_json::{Value, json};

type R = Result<(), Box<dyn std::error::Error>>;

const OPAMP: &str = include_str!("../../sim/tests/fixtures/extmodel/vendor_opamp.lib");
const BUNDLE: &[u8] = include_bytes!("../../sim/tests/fixtures/extmodel/bundle.zip");

fn session() -> (Session, bool) {
    let mut s = Session::new();
    let backend = NativeNgspiceBackend::default();
    let have = backend.probe_version().is_ok();
    if have {
        s.set_sim_backend(Some(Box::new(backend)));
    }
    (s, have)
}

#[test]
fn inspect_reads_text_and_zips() -> R {
    let (mut s, _) = session();
    let r = s.execute(
        "model.inspect",
        &json!({ "text": OPAMP, "file_name": "amp.lib" }),
    )?;
    let file = &r["files"][0];
    assert_eq!(file["usable"], json!(true));
    assert_eq!(file["entries"][0]["part_kind"], json!("op_amp"));
    assert_eq!(file["entries"][0]["symbol"], json!("drawn"));
    assert_eq!(file["needs_approval"], json!(false));

    let b64 = b64(BUNDLE);
    let z = s.execute("model.inspect", &json!({ "archive_base64": b64 }))?;
    let names: Vec<&str> = z["files"]
        .as_array()
        .ok_or("files")?
        .iter()
        .filter_map(|f| f["file_name"].as_str())
        .collect();
    assert!(names.contains(&"models/diode_bjt.mod"), "{names:?}");
    assert!(
        z["skipped"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x["path"] == "datasheet.pdf"))
    );
    Ok(())
}

#[test]
fn validate_runs_the_follower_or_returns_the_bench() -> R {
    let (mut s, have) = session();
    let r = s.execute("model.validate", &json!({ "text": OPAMP }))?;
    if have {
        assert_eq!(r["verdict"]["passed"], json!(true), "{r:#}");
    } else {
        assert_eq!(r["ran"], json!(false));
    }
    // Async hosts: the bench comes back and is judged later.
    let bench = s.execute("model.validate", &json!({ "text": OPAMP, "run": false }))?;
    let judged = s.execute(
        "model.validate.judge",
        &json!({ "bench": bench["bench"], "log": "" }),
    )?;
    assert_eq!(judged["verdict"]["passed"], json!(false));
    Ok(())
}

#[test]
fn imported_opamp_is_placed_netlisted_and_simulated() -> R {
    let (mut s, have) = session();
    let source = json!({ "url": "https://example.org/amp.lib", "requested_by": "user" });
    let preview = s.execute(
        "model.import",
        &json!({ "text": OPAMP, "file_name": "amp.lib", "source": source }),
    )?;
    assert_eq!(preview["applied"], json!(false));
    assert!(!s.is_enabled("model.remove"));
    s.execute(
        "model.import",
        &json!({ "text": OPAMP, "file_name": "amp.lib", "source": source, "apply": true }),
    )?;
    let id = "downloaded/amp/GENOPA.sym";
    let found = s.execute("lib.search", &json!({ "query": "GENOPA" }))?;
    assert!(found.to_string().contains("\"downloaded\""), "{found}");
    let list = s.execute("model.list", &Value::Null)?;
    assert_eq!(
        list["imports"][0]["source_url"],
        json!("https://example.org/amp.lib")
    );

    // Place it as a follower: pins land on labelled wires, sources in a netlist block.
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": id, "pos": [0.0, 0.0], "name": "X1", "snap": false }),
    )?;
    let info = s.execute("lib.inspect", &json!({ "id": id }))?;
    for pin in info["pins"].as_array().ok_or("pins")? {
        let (x, y) = (
            pin["pos"]["x"].as_f64().unwrap_or(0.0),
            pin["pos"]["y"].as_f64().unwrap_or(0.0),
        );
        let net = match pin["name"].as_str().unwrap_or("") {
            "1" => "inp",
            "99" => "vcc",
            "50" => "vee",
            _ => "out",
        };
        // A short labelled stub pointing away from the body.
        let (dx, dy) = if x.abs() >= y.abs() {
            (10.0 * x.signum(), 0.0)
        } else {
            (0.0, 10.0 * y.signum())
        };
        s.execute(
            "sch.wire.add",
            &json!({ "a": [x, y], "b": [x + dx, y + dy], "lab": net }),
        )?;
    }
    s.execute("doc.netlist_block.set", &json!({ "key": "spice", "value": "VCC vcc 0 5\nVEE vee 0 -5\nVIN inp 0 1.5\nRL out 0 10k" }))?;
    let spice = s.execute("netlist.spice", &json!({ "top_name": "follower" }))?;
    let deck = spice["spice"].as_str().unwrap_or("");
    assert!(deck.contains(".SUBCKT GENOPA"), "{deck}");
    assert!(
        deck.contains("((V(11) > 0) ? (V(11)*1) : (V(11)*0.98))"),
        "model text changed in the netlist:\n{deck}"
    );
    if have {
        s.execute("sim.config.set", &json!({ "mode": "op" }))?;
        s.execute("sim.run", &json!({}))?;
        let out = s.execute("sim.op.summary", &json!({}))?;
        let v_out = out["node_voltages"]
            .as_array()
            .and_then(|a| a.iter().find(|v| v["name"] == "v(out)"))
            .and_then(|v| v["value"].as_f64())
            .ok_or("v(out) missing")?;
        assert!((v_out - 1.5).abs() < 1e-3, "follower output {v_out}");
    }
    s.execute("model.remove", &json!({ "library": "amp" }))?;
    assert_eq!(s.execute("model.list", &Value::Null)?["imports"], json!([]));
    Ok(())
}

fn b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(T[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}
