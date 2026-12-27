// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::sync::Mutex;

use crate::verify::tests::FakeTools;

const METAL: &[(u8, u8)] = &[(68, 20)];

/// A GDSII file with a cell `top` of one shape on each of `layers` (number and datatype).
pub(crate) fn gds_with_layers(layers: &[(u8, u8)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut record = |kind: u8, data: u8, body: &[u8]| {
        let len = u16::try_from(body.len() + 4).unwrap_or(4);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&[kind, data]);
        out.extend_from_slice(body);
    };
    record(0x00, 2, &[2, 88]);
    record(0x01, 2, &[0; 24]);
    record(0x02, 6, b"lib\0");
    // 0.001 user units and 1e-9 m per database unit.
    record(
        0x03,
        5,
        &[
            0x3e, 0x41, 0x89, 0x37, 0x4b, 0xc6, 0xa7, 0xf0, 0x39, 0x44, 0xb8, 0x2f, 0xa0, 0x9b,
            0x5a, 0x54,
        ],
    );
    record(0x05, 2, &[0; 24]);
    record(0x06, 6, b"top\0");
    let corners: Vec<u8> = [0, 0, 1000, 0, 1000, 2000, 0, 2000, 0, 0_i32]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    for (number, datatype) in layers {
        record(0x08, 0, &[]);
        record(0x0d, 2, &[0, *number]);
        record(0x0e, 2, &[0, *datatype]);
        record(0x10, 3, &corners);
        record(0x11, 0, &[]);
    }
    record(0x07, 0, &[]);
    record(0x04, 0, &[]);
    out
}

/// The other computer: its folder is a list of files.
fn bridge(request: &str, stored: &Mutex<Vec<(String, String)>>) -> String {
    let store = |name: &str, bytes: &[u8]| {
        if let Ok(mut files) = stored.lock() {
            files.push((name.to_owned(), String::from_utf8_lossy(bytes).into_owned()));
        }
        Ok(format!("/d/{name}"))
    };
    let host = Arc::new(FakeTools {
        layout: gds_with_layers(METAL),
        netlist: b".subckt top a b\nR1 a b rpoly w=1 l=2\n.ends\n".to_vec(),
        two_pdks: false,
        ..FakeTools::default()
    });
    answer_remote_check(host, request.as_bytes(), Some("/pdk"), &store)
}

fn opened() -> Result<Session, EngineError> {
    let mut s = Session::new();
    s.execute("doc.new", &json!({ "name": "top.sch" }))?;
    s.execute(
        "layout.load",
        &json!({ "data_base64": base64::encode(&gds_with_layers(METAL)), "name": "top.gds" }),
    )?;
    Ok(s)
}

#[test]
fn a_check_on_another_computer_ends_like_one_here() -> Result<(), EngineError> {
    let mut s = opened()?;
    let stored = Mutex::new(Vec::new());
    let mut run = s.verify_prepare_remote("verify.drc.magic", &json!({ "max_markers": 5 }))?;
    let reply = bridge(&run.take_request(), &stored);
    let report = s.verify_finish(run.answered(Ok(&reply)))?;
    assert_eq!(report.get("status"), Some(&json!("violations")));
    assert_eq!(report.get("pdk"), Some(&json!("sky130A")));
    assert!(report.pointer("/markers/0/at_um").is_some());
    assert_eq!(s.loaded_layout().map(|l| l.markers.len()), Some(1));

    // An answer that broke off is no result, and never a clean one.
    let run = s.verify_prepare_remote("verify.drc.magic", &json!({}))?;
    let half = reply.get(..reply.len() / 2).unwrap_or_default();
    assert!(s.verify_finish(run.answered(Ok(half))).is_err());
    Ok(())
}

#[test]
fn a_sent_check_cannot_name_files_of_the_other_computer() -> Result<(), EngineError> {
    let mut s = opened()?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [0, 0] }),
    )?;
    let mut run = s.verify_prepare_remote("verify.lvs.run", &json!({}))?;
    let mut request: Value =
        serde_json::from_str(&run.take_request()).map_err(|e| invalid(e.to_string()))?;
    let secret = ".subckt top a b\n .INCLUDE\n+ /etc/passwd\nR1 a b rpoly\n.ends\n.lib /x tt\n";
    request["schematic"] = json!({ "lvs_form": secret, "simulation_form": secret, "cell": "top" });
    request["params"]["includes"] = json!(["/etc/passwd"]);
    request["params"]["schematic_netlist"] = json!("/etc/passwd");
    request["params"]["layout"] = json!("/etc/passwd");
    let stored = Mutex::new(Vec::new());
    let reply = bridge(&request.to_string(), &stored);
    let files = stored.into_inner().unwrap_or_default();
    let netlist = files.iter().find(|(n, _)| n == NETLIST_FILE);
    assert_eq!(
        netlist.map(|(_, t)| t.as_str()),
        Some(".subckt top a b\nR1 a b rpoly\n.ends\n")
    );
    assert!(!reply.contains("/etc/passwd"), "{reply}");
    let report = s.verify_finish(run.answered(Ok(&reply)))?;
    assert!(report["notes"].to_string().contains("left out"), "{report}");
    Ok(())
}

#[test]
fn from_a_testbench_the_cell_of_the_layout_is_sent_to_be_compared() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.execute("doc.new", &json!({ "name": "tb.sch" }))?;
    let part = json!({ "symbol": "devices/res.sym", "pos": [0, 0], "props": { "name": "R1" } });
    s.execute("sch.instance.place", &part)?;
    s.execute(
        "sch.subcircuit.make",
        &json!({ "name": "top", "indices": [0] }),
    )?;
    s.execute(
        "layout.load",
        &json!({ "data_base64": base64::encode(&gds_with_layers(METAL)), "name": "top.gds" }),
    )?;
    let mut run = s.verify_prepare_remote("verify.lvs.run", &json!({}))?;
    let request: Value =
        serde_json::from_str(&run.take_request()).map_err(|e| invalid(e.to_string()))?;
    assert_eq!(request.pointer("/schematic/cell"), Some(&json!("top")));
    Ok(())
}
