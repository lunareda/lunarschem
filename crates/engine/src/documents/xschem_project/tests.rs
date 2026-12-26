// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use lunarschem_format::parse_document;

const CELL_SYM: &str = "(lunarschem_sym (version 1)
  (prop \"type\" \"subcircuit\") (prop \"format\" \"@name @pinlist @symname\") (prop \"template\" \"name=x1\")
  (pin \"a\" (dir inout) (at 0 0) (size 5 5)))";
const CELL_SCH: &str = "(lunarschem_sch (version 1)
  (wire (from 0 0) (to 50 0) (prop \"lab\" \"inner\"))
  (instance \"devices/res.sym\" (at 50 30) (rot 0) (prop \"name\" \"R1\") (prop \"value\" \"1k\")))";
const TOP: &str = "(lunarschem_sch (version 1)
  (wire (from 0 0) (to 50 0) (prop \"lab\" \"OUT\"))
  (wire (from 50 0) (to 50 40) (prop \"lab\" \"OUT\"))
  (wire (from 200 0) (to 250 0) (prop \"lab\" \"IN\"))
  (instance \"devices/lab_pin.sym\" (at 200 0) (rot 0) (prop \"name\" \"l1\") (prop \"lab\" \"IN\"))
  (instance \"cells/amp.lsym\" (at 0 0) (rot 0) (prop \"name\" \"x1\"))
  (instance \"other/amp.lsym\" (at 90 0) (rot 0) (prop \"name\" \"x2\"))
  (instance \"ghost.sym\" (at 300 0) (rot 0) (prop \"name\" \"x3\"))
  (instance \"empty.lsym\" (at 400 0) (rot 0) (prop \"name\" \"x4\")))";

fn sheet(out: &Value, name: &str) -> Result<Schematic, String> {
    let text = out["files"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|f| f["name"] == name)
        .and_then(|f| f["text"].as_str())
        .ok_or_else(|| format!("no file {name}"))?;
    match parse_document(text).map_err(|e| e.to_string())? {
        Document::Schematic(s) => Ok(s),
        Document::Symbol(_) => Err(format!("{name} is a symbol")),
    }
}

/// xschem reads a wire's name as a remark and knows none of our symbols, so the folder has to
/// hold every sheet and symbol, with labels on the nets and references into the folder.
#[test]
fn the_folder_holds_everything_the_design_uses() -> Result<(), String> {
    let mut s = Session::new();
    let run = |s: &mut Session, id: &str, params: Value| {
        s.execute(id, &params).map_err(|e| e.to_string())
    };
    run(
        &mut s,
        "lib.register_symbol",
        json!({ "name": "empty.lsym", "text": CELL_SYM }),
    )?;
    for folder in ["cells", "other"] {
        run(
            &mut s,
            "lib.register_symbol",
            json!({ "name": format!("{folder}/amp.lsym"), "text": CELL_SYM }),
        )?;
        run(
            &mut s,
            "lib.register_schematic",
            json!({ "name": format!("{folder}/amp.lsch"), "text": CELL_SCH }),
        )?;
    }
    run(
        &mut s,
        "doc.load",
        json!({ "name": "tb.lsch", "text": TOP }),
    )?;
    // An edit in a child sheet that is still open counts too.
    run(&mut s, "hier.descend", json!({ "instance": "x1" }))?;
    run(
        &mut s,
        "sch.instance.place",
        json!({ "symbol": "devices/capa.sym", "pos": [200, 0], "props": { "name": "C9" } }),
    )?;
    let out = run(&mut s, "doc.export_xschem", json!({}))?;

    assert_eq!(out["top"], json!("tb.sch"));
    let top = sheet(&out, "tb.sch")?;
    let refs: Vec<&str> = top.instances.iter().map(|i| i.symbol.as_str()).collect();
    // One new label: `IN` has one already, and both `OUT` wires are one net.
    assert_eq!(
        refs,
        [
            "./lab_pin.sym",
            "./amp.sym",
            "./amp_2.sym",
            "ghost.sym",
            "./empty.sym",
            "./lab_wire.sym"
        ]
    );
    let has_c9 = |s: &Schematic| s.instances.iter().any(|i| i.instance_name() == Some("C9"));
    assert!(has_c9(&sheet(&out, "amp.sch")?) && !has_c9(&sheet(&out, "amp_2.sch")?));
    let names: Vec<&str> = out["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f["name"].as_str())
        .collect();
    for used in ["res.sym", "capa.sym", "amp.sym", "lab_wire.sym"] {
        assert!(names.contains(&used), "{names:?}");
    }
    let notes = out["notes"].to_string();
    assert!(
        notes.contains("ghost.sym") && notes.contains("`empty.lsym`") && !notes.contains("amp"),
        "{notes}"
    );
    Ok(())
}
