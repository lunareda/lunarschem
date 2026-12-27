// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for M10A Phase 3A: symbol & shared graphics editing (`sym.*`,
//! `gfx.*`, `doc.new`, `doc.netlist_block.*`), generalized selection/move/delete/diff,
//! and "Make Symbol from Schematic" (`sym.generate_from_schematic`).

use lunarschem_core::Document;
use lunarschem_engine::{EngineError, Session, compute_document_diff};
use serde_json::{Value, json};

#[test]
fn symbol_editor_commands_graphics_pins_diff_render_and_undo_round_trip()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();

    let created = s.execute("doc.new", &json!({ "kind": "symbol", "name": "amp.lsym" }))?;
    assert_eq!(created["kind"], json!("symbol"));
    assert!(s.is_enabled("sym.pin.add"));
    assert!(s.is_enabled("edit.batch"));
    assert!(!s.is_enabled("sch.wire.add"));
    assert!(!s.is_enabled("sym.generate_from_schematic"));

    // Draw body rectangle, input arc, polygon triangle, pin lead line, and @name text.
    s.execute(
        "gfx.rect.add",
        &json!({ "a": [-40.0, -40.0], "b": [40.0, 40.0], "layer": "symbol_body" }),
    )?;
    s.execute(
        "gfx.line.add",
        &json!({ "a": [-60.0, 0.0], "b": [-40.0, 0.0], "layer": "symbol_body" }),
    )?;
    s.execute(
        "gfx.arc.add",
        &json!({ "center": [45.0, 0.0], "radius": 5.0, "start_angle": 0.0, "arc_angle": 360.0 }),
    )?;
    s.execute(
        "gfx.polygon.add",
        &json!({ "points": [[-20.0, -20.0], [20.0, 0.0], [-20.0, 20.0]], "closed": true }),
    )?;
    s.execute(
        "gfx.text.add",
        &json!({ "text": "@name", "pos": [0.0, -50.0], "rot": 0, "xscale": 0.3, "yscale": 0.3 }),
    )?;

    // Verify closed polygon appended start point and updates work cleanly.
    s.execute(
        "gfx.line.update",
        &json!({ "index": 0, "a": [-80.0, 0.0], "layer": "custom:7" }),
    )?;
    s.execute("gfx.rect.update", &json!({ "index": 0, "b": [40.0, 60.0] }))?;
    s.execute(
        "gfx.arc.update",
        &json!({ "index": 0, "radius": 10.0, "arc_angle": 180.0 }),
    )?;
    s.execute(
        "gfx.polygon.update",
        &json!({ "index": 0, "points": [[-20.0, -20.0], [30.0, 0.0], [-20.0, 20.0]], "closed": false }),
    )?;
    s.execute(
        "gfx.text.update",
        &json!({ "index": 0, "text": "@symname", "rot": 90, "flip": true }),
    )?;

    let sym_ref = s.document.as_symbol().ok_or("expected symbol")?;
    assert_eq!(sym_ref.graphics.polygons[0].points.len(), 3);
    assert_eq!(sym_ref.graphics.texts[0].text, "@symname");
    assert_eq!(sym_ref.graphics.texts[0].rot.degrees(), 90);

    // Add, update, move, and reorder symbol pins.
    s.execute(
        "sym.pin.add",
        &json!({ "name": "OUT", "dir": "out", "pos": [60.0, 0.0] }),
    )?;
    s.execute(
        "sym.pin.add",
        &json!({ "name": "INP", "dir": "in", "pos": [-60.0, -20.0] }),
    )?;
    s.execute(
        "sym.pin.add",
        &json!({ "name": "INM", "dir": "in", "pos": [-60.0, 20.0] }),
    )?;
    s.execute(
        "sym.pin.update",
        &json!({ "index": 0, "name": "Y", "props": { "pinnumber": "3" } }),
    )?;
    s.execute(
        "sym.pin.move",
        &json!({ "indices": [0], "dx": 20.0, "dy": 0.0 }),
    )?;

    // Select pin 0 (Y) then reorder [1, 2, 0] -> INP, INM, Y; selection tracks moved pin to index 2.
    s.execute("sel.set", &json!({ "pins": [0] }))?;
    let reordered = s.execute("sym.pin.reorder", &json!({ "order": [1, 2, 0] }))?;
    assert_eq!(reordered["pins"], json!(["INP", "INM", "Y"]));
    assert_eq!(reordered["changed"], json!(true));
    assert_eq!(s.selection.pins, [2].into_iter().collect());

    // Set properties on document, pin, and graphic + netlist blocks.
    s.execute(
        "sch.prop.set",
        &json!({ "target": { "kind": "document" }, "key": "type", "value": "subcircuit" }),
    )?;
    s.execute(
        "sch.prop.set",
        &json!({ "target": { "kind": "document" }, "key": "format", "value": "@name @pinlist @symname" }),
    )?;
    s.execute(
        "sch.prop.set",
        &json!({ "target": { "kind": "line", "index": 0 }, "key": "dash", "value": "2" }),
    )?;
    s.execute(
        "doc.netlist_block.set",
        &json!({ "key": "spice", "value": "* ideal block" }),
    )?;
    assert_eq!(
        s.document
            .as_symbol()
            .and_then(|sym| sym.netlist_blocks.get("spice")),
        Some("* ideal block")
    );
    s.execute("doc.netlist_block.remove", &json!({ "key": "spice" }))?;

    // Box-select graphics & pins, move all together, then undo that move.
    let boxed = s.execute(
        "sel.box",
        &json!({ "min": [-100.0, -100.0], "max": [100.0, 100.0], "crossing": true }),
    )?;
    assert_eq!(boxed["pins"], json!([0, 1, 2]));
    assert_eq!(boxed["rects"], json!([0]));
    assert_eq!(boxed["lines"], json!([0]));
    assert_eq!(boxed["arcs"], json!([0]));
    assert_eq!(boxed["polygons"], json!([0]));
    assert_eq!(boxed["texts"], json!([0]));

    let before_move = s.document.clone();
    s.execute("edit.move", &json!({ "dx": 20.0, "dy": -20.0 }))?;
    assert_eq!(
        s.document.as_symbol().map(|sym| sym.pins[0].pos.x),
        Some(-40.0)
    );
    s.execute("edit.undo", &Value::Null)?;
    assert_eq!(s.document, before_move);

    // Export to both native (.lsym) and xschem (.sym) and re-parse cleanly.
    for fmt in ["native", "xschem"] {
        let exported = s.execute("doc.export", &json!({ "format": fmt }))?;
        let text = exported["text"].as_str().ok_or("missing exported text")?;
        let reparsed = lunarschem_format::parse_document(text)?;
        let reparsed_sym = reparsed.as_symbol().ok_or("expected symbol")?;
        assert_eq!(reparsed_sym.pins.len(), 3);
        assert_eq!(reparsed_sym.pins[2].name, "Y");
    }

    // Offscreen SVG + PNG render of edited symbol works cleanly.
    let rendered_svg = s.execute(
        "view.render",
        &json!({ "format": "svg", "width": 256, "height": 256 }),
    )?;
    assert!(
        rendered_svg["svg"]
            .as_str()
            .is_some_and(|svg| svg.contains("<svg"))
    );
    let rendered_png = s.execute(
        "view.render",
        &json!({ "format": "png", "width": 256, "height": 256 }),
    )?;
    assert!(
        rendered_png["png_base64"]
            .as_str()
            .is_some_and(|b64| !b64.is_empty())
    );

    // AI review-before-apply staging on Symbol produces graphic + pin + netlist_block diffs.
    s.execute("ai.config.set", &json!({ "review_before_apply": true }))?;
    let staged = s.execute(
        "edit.batch",
        &json!({
            "source": "ai",
            "label": "Add bias pin and border",
            "commands": [
                { "id": "sym.pin.add", "params": { "name": "IBIAS", "dir": "in", "pos": [0.0, 60.0] } },
                { "id": "gfx.line.add", "params": { "a": [0.0, 60.0], "b": [0.0, 40.0] } },
                { "id": "doc.netlist_block.set", "params": { "key": "verilog", "value": "// buf" } }
            ]
        }),
    )?;
    assert_eq!(staged["staged"], json!(true));
    let prop = s
        .session_first_proposal()
        .ok_or("missing staged proposal")?;
    assert_eq!(prop.diff.added_pins.len(), 1);
    assert_eq!(prop.diff.added_graphics.len(), 1);
    assert_eq!(prop.diff.netlist_block_changes.len(), 1);
    assert!(prop.diff.summary().contains("+1 pin"));
    assert!(prop.diff.summary().contains("+1 graphic"));
    assert!(prop.diff.summary().contains("~1 netlist block"));

    let doc_before_approve = s.document.clone();
    s.execute("ai.proposal.approve", &json!({ "id": prop.id }))?;
    let diff = compute_document_diff(&doc_before_approve, &s.document);
    assert_eq!(diff.added_pins.len(), 1);
    assert_eq!(diff.added_graphics.len(), 1);

    // Delete single selected graphic and pin via edit.delete.
    s.execute("sel.set", &json!({ "pins": [3], "lines": [1] }))?;
    let deleted = s.execute("edit.delete", &Value::Null)?;
    assert_eq!(deleted["deleted_pins"], json!(1));
    assert_eq!(deleted["deleted_lines"], json!(1));

    // Reject invalid inputs cleanly without panics.
    assert!(matches!(
        s.execute(
            "gfx.arc.add",
            &json!({ "center": [0.0, 0.0], "radius": 0.0 })
        ),
        Err(EngineError::InvalidParams(_))
    ));
    assert!(matches!(
        s.execute("sym.pin.reorder", &json!({ "order": [0, 0] })),
        Err(EngineError::InvalidParams(_))
    ));
    Ok(())
}

trait SessionTestExt {
    fn session_first_proposal(&self) -> Option<lunarschem_engine::StagedProposal>;
}

impl SessionTestExt for Session {
    fn session_first_proposal(&self) -> Option<lunarschem_engine::StagedProposal> {
        self.proposals().front().cloned()
    }
}

#[test]
fn shared_gfx_commands_work_on_schematics_too() -> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    s.execute(
        "doc.new",
        &json!({ "kind": "schematic", "name": "notes.lsch" }),
    )?;
    assert!(!s.is_enabled("sym.pin.add"));
    assert!(s.is_enabled("gfx.rect.add"));

    s.execute(
        "gfx.rect.add",
        &json!({ "a": [0.0, 0.0], "b": [200.0, 120.0], "layer": "text" }),
    )?;
    s.execute(
        "gfx.text.add",
        &json!({ "text": "Analog Core", "pos": [20.0, 20.0] }),
    )?;
    s.execute("sel.all", &Value::Null)?;
    assert_eq!(s.selection.rects.len(), 1);
    assert_eq!(s.selection.texts.len(), 1);

    s.execute("edit.move", &json!({ "dx": 40.0, "dy": 40.0 }))?;
    let sch = s.document.as_schematic().ok_or("expected schematic")?;
    assert_eq!(sch.graphics.rects[0].a.x, 40.0);
    assert_eq!(sch.graphics.texts[0].pos.y, 60.0);

    s.execute("gfx.rect.delete", &json!({ "index": 0 }))?;
    assert_eq!(
        s.document.as_schematic().map(|d| d.graphics.rects.len()),
        Some(0)
    );
    Ok(())
}

#[test]
fn make_symbol_from_schematic_layouts_preserves_props_and_netlists_cleanly()
-> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();

    let inv_sch = "(lunarschem_sch\n  (version 1)\n\
      (wire (from 0 0) (to 60 0) (prop \"lab\" \"IN\"))\n\
      (wire (from 120 0) (to 180 0) (prop \"lab\" \"OUT\"))\n\
      (wire (from 90 -60) (to 90 -30) (prop \"lab\" \"VDD\"))\n\
      (wire (from 90 30) (to 90 60) (prop \"lab\" \"VSS\"))\n\
      (instance \"ipin.lsym\" (at 0 0) (rot 0) (flip false) (prop \"name\" \"p1\") (prop \"lab\" \"IN\"))\n\
      (instance \"opin.lsym\" (at 180 0) (rot 0) (flip false) (prop \"name\" \"p2\") (prop \"lab\" \"OUT\"))\n\
      (instance \"iopin.lsym\" (at 90 -60) (rot 0) (flip false) (prop \"name\" \"p3\") (prop \"lab\" \"VDD\"))\n\
      (instance \"iopin.lsym\" (at 90 60) (rot 0) (flip false) (prop \"name\" \"p4\") (prop \"lab\" \"VSS\"))\n\
      (instance \"ipin.lsym\" (at 0 20) (rot 0) (flip false) (prop \"name\" \"p5\") (prop \"lab\" \"IN\"))\n\
      (instance \"opin.lsym\" (at 180 40) (rot 0) (flip false) (prop \"name\" \"p6\"))\n\
      (instance \"res.lsym\" (at 90 0) (rot 90) (flip false) (prop \"name\" \"R1\") (prop \"value\" \"1k\") (prop \"m\" \"1\"))\n\
      (wire (from 60 0) (to 120 0) (prop \"lab\" \"IN\"))\n\
    )";
    s.execute(
        "doc.load",
        &json!({ "text": inv_sch, "name": "inv_sub.lsch" }),
    )?;

    // Classic layout: IN left, VDD/OUT/VSS right sorted by Y, duplicate & unnamed warnings emitted.
    let classic = s.execute(
        "sym.generate_from_schematic",
        &json!({ "pin_layout": "classic" }),
    )?;
    assert_eq!(classic["symbol_name"], json!("inv_sub.lsym"));
    assert_eq!(classic["format"], json!("native"));
    assert_eq!(classic["pin_count"], json!(4));
    assert_eq!(classic["warnings"].as_array().map(Vec::len), Some(2));
    let classic_sym =
        lunarschem_format::parse_symbol(classic["text"].as_str().ok_or("missing classic text")?)?;
    assert!(classic_sym.pins.iter().all(|p| p.pos.x.abs() == 150.0));

    // A cell that is called like a built-in part takes nothing from that part.
    let nand2 = s.execute(
        "sym.generate_from_schematic",
        &json!({ "symbol_name": "nand2.lsym" }),
    )?;
    assert_eq!(nand2["preserved_existing_props"], json!(false));

    // Power top/bottom layout: VDD on top (y < body_top), VSS on bottom (y > body_bot), IN left, OUT right.
    let existing_sym = "v {xschem version=3.4.8}\n\
        K {type=subcircuit format=\"@name @pinlist @symname\" template=\"name=x1 W=2u\" custom_tag=keep_me}\n\
        S {* custom spice block}\n\
        B 5 -152.5 -2.5 -147.5 2.5 {name=OLD dir=in}\n";
    let power_tb = s.execute(
        "sym.generate_from_schematic",
        &json!({
            "symbol_name": "inv_sub.lsym",
            "pin_layout": "power_tb",
            "preserve_existing_props": true,
            "existing_symbol_text": existing_sym,
            "register": true
        }),
    )?;
    assert_eq!(power_tb["preserved_existing_props"], json!(true));
    assert_eq!(power_tb["registered"], json!(true));

    let gen_sym =
        lunarschem_format::parse_symbol(power_tb["text"].as_str().ok_or("missing power_tb text")?)?;
    assert_eq!(gen_sym.props.get("custom_tag"), Some("keep_me"));
    assert_eq!(
        gen_sym.netlist_blocks.get("spice"),
        Some("* custom spice block")
    );

    let find_pin = |name: &str| gen_sym.pins.iter().find(|p| p.name == name);
    let p_in = find_pin("IN").ok_or("missing IN")?;
    let p_out = find_pin("OUT").ok_or("missing OUT")?;
    let p_vdd = find_pin("VDD").ok_or("missing VDD")?;
    let p_vss = find_pin("VSS").ok_or("missing VSS")?;
    assert!(p_in.pos.x < 0.0);
    assert!(p_out.pos.x > 0.0);
    assert!(p_vdd.pos.y < p_in.pos.y);
    assert!(p_vss.pos.y > p_in.pos.y);
    // The labels of the two rails used to be written over each other.
    let label_y = |name: &str| {
        let texts = &gen_sym.graphics.texts;
        texts.iter().find(|t| t.text == name).map(|t| t.pos.y)
    };
    let (vdd_y, vss_y) = (label_y("VDD"), label_y("VSS"));
    assert!(
        vdd_y
            .zip(vss_y)
            .is_some_and(|(top, bottom)| bottom - top >= 20.0)
    );

    // Register subcircuit schematic and use the newly generated symbol in a parent schematic.
    let sub_clean_sch = "(lunarschem_sch\n  (version 1)\n\
      (wire (from 0 0) (to 60 0) (prop \"lab\" \"IN\"))\n\
      (wire (from 120 0) (to 180 0) (prop \"lab\" \"OUT\"))\n\
      (instance \"ipin.lsym\" (at 0 0) (rot 0) (flip false) (prop \"name\" \"p1\") (prop \"lab\" \"IN\"))\n\
      (instance \"opin.lsym\" (at 180 0) (rot 0) (flip false) (prop \"name\" \"p2\") (prop \"lab\" \"OUT\"))\n\
      (instance \"iopin.lsym\" (at 90 -60) (rot 0) (flip false) (prop \"name\" \"p3\") (prop \"lab\" \"VDD\"))\n\
      (instance \"iopin.lsym\" (at 90 60) (rot 0) (flip false) (prop \"name\" \"p4\") (prop \"lab\" \"VSS\"))\n\
      (instance \"res.lsym\" (at 90 0) (rot 90) (flip false) (prop \"name\" \"R1\") (prop \"value\" \"1k\") (prop \"m\" \"1\"))\n\
    )";
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "inv_sub.lsch", "text": sub_clean_sch }),
    )?;
    s.execute(
        "doc.new",
        &json!({ "kind": "schematic", "name": "top.lsch" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "inv_sub.lsym", "pos": [0.0, 0.0], "snap": false }),
    )?;
    let x_in = p_in.pos.x;
    let y_in = p_in.pos.y;
    let x_out = p_out.pos.x;
    let y_out = p_out.pos.y;
    let x_vdd = p_vdd.pos.x;
    let y_vdd = p_vdd.pos.y;
    let x_vss = p_vss.pos.x;
    let y_vss = p_vss.pos.y;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [x_in - 20.0, y_in], "b": [x_in, y_in], "lab": "A", "snap": false }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [x_out, y_out], "b": [x_out + 20.0, y_out], "lab": "Y", "snap": false }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [x_vdd, y_vdd - 20.0], "b": [x_vdd, y_vdd], "lab": "VDD", "snap": false }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [x_vss, y_vss], "b": [x_vss, y_vss + 20.0], "lab": "0", "snap": false }),
    )?;

    let spice = s.execute("netlist.spice", &json!({ "top_name": "top" }))?;
    let spice_text = spice["spice"].as_str().ok_or("missing spice")?;
    assert!(
        spice_text.contains("x1 "),
        "unexpected spice:\n{spice_text}"
    );
    assert!(
        spice_text.contains(".subckt inv_sub"),
        "unexpected spice:\n{spice_text}"
    );

    // Ensure generated symbol keeps only clean vendor-neutral format keys.
    assert_eq!(gen_sym.props.get("type"), Some("subcircuit"));
    assert_eq!(gen_sym.props.get("format"), Some("@name @pinlist @symname"));
    let _ = Document::Symbol(gen_sym);
    Ok(())
}
