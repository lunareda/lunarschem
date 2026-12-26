// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::assistant::{assistant_param_refusal, is_assistant_allowed_command};

fn register_res_symbol(s: &mut Session) -> Result<(), EngineError> {
    s.execute(
        "lib.register_symbol",
        &json!({
            "name": "devices/res.sym",
            "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
        }),
    )?;
    Ok(())
}

#[test]
fn stage_list_approve_and_single_undo_round_trip() -> Result<(), EngineError> {
    let mut s = Session::new();
    register_res_symbol(&mut s)?;

    // Default config has review_before_apply enabled.
    let cfg = s.execute("ai.config.get", &Value::Null)?;
    assert_eq!(cfg["review_before_apply"], json!(true));
    assert!(!s.is_enabled("ai.proposal.approve"));
    assert!(!s.is_enabled("ai.proposal.reject"));

    let doc_rev_before = s.document_revision();
    let hist_len_before = s.history().len();

    // Stage a 2-step edit: schematic must remain completely untouched until approved.
    let staged = s.execute(
        "ai.proposal.stage",
        &json!({
            "label": "Add input resistor",
            "summary": "Places R1 (10k) and connects VIN wire",
            "commands": [
                { "id": "sch.instance.place", "params": { "symbol": "devices/res.sym", "pos": [80.0, 0.0], "props": { "value": "10k" } } },
                { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [80.0, 0.0], "lab": "VIN" } }
            ]
        }),
    )?;
    assert_eq!(staged["staged"], json!(true));
    assert_eq!(staged["proposal"]["id"], json!(1));
    assert_eq!(staged["proposal"]["stale"], json!(false));
    // The wire's `lab` adds a net label part, as the Net Label tool does.
    assert_eq!(
        staged["proposal"]["diff_summary"],
        json!("+2 instances, +1 wire")
    );
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
    assert_eq!(s.document_revision(), doc_rev_before);
    assert_eq!(s.history().len(), hist_len_before);
    assert!(s.is_enabled("ai.proposal.approve"));
    assert!(s.is_enabled("ai.proposal.reject"));

    // Staging a second proposal does NOT mark proposal #1 stale.
    let staged2 = s.execute(
        "ai.proposal.stage",
        &json!({
            "label": "Add ground wire",
            "commands": [
                { "id": "sch.wire.add", "params": { "a": [0.0, 40.0], "b": [80.0, 40.0], "lab": "0" } }
            ]
        }),
    )?;
    assert_eq!(staged2["proposal"]["id"], json!(2));

    let listed = s.execute("ai.proposal.list", &Value::Null)?;
    assert_eq!(listed["pending_count"], json!(2));
    assert_eq!(listed["proposals"][0]["stale"], json!(false));
    assert_eq!(listed["proposals"][1]["stale"], json!(false));

    // Approve proposal #1: applies atomically as one grouped undo step.
    let approved = s.execute("ai.proposal.approve", &json!({ "id": 1 }))?;
    assert_eq!(approved["approved"], json!(true));
    assert_eq!(approved["steps"], json!(2));
    assert_eq!(approved["pending_count"], json!(1));
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(2)
    );
    assert_eq!(s.history().len(), hist_len_before + 1);

    // History records one grouped step attributed to ai.proposal.approve.
    let hist = s.execute("edit.history.list", &Value::Null)?;
    assert_eq!(hist["entries"][1]["is_group"], json!(true));
    assert_eq!(hist["entries"][1]["step_count"], json!(2));
    assert_eq!(
        hist["entries"][1]["command_id"],
        json!("ai.proposal.approve")
    );

    // Proposal #2 is now marked stale because document_revision advanced.
    let listed_after = s.execute("ai.proposal.list", &Value::Null)?;
    assert_eq!(listed_after["proposals"][0]["id"], json!(2));
    assert_eq!(listed_after["proposals"][0]["stale"], json!(true));

    // Approving stale proposal #2 without force fails safely; force: true applies it.
    assert!(matches!(
        s.execute("ai.proposal.approve", &json!({ "id": 2 })),
        Err(EngineError::InvalidParams(_))
    ));
    let forced = s.execute("ai.proposal.approve", &json!({ "id": 2, "force": true }))?;
    assert_eq!(forced["approved"], json!(true));
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(2));

    // Two undos revert both approved proposals cleanly.
    s.execute("edit.undo", &Value::Null)?;
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
    s.execute("edit.undo", &Value::Null)?;
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
    assert_eq!(
        s.document.as_schematic().map(|d| d.instances.len()),
        Some(0)
    );
    Ok(())
}

#[test]
fn edit_batch_with_ai_source_respects_review_before_apply_toggle() -> Result<(), EngineError> {
    let mut s = Session::new();

    // With review_before_apply = true (default), source="ai" stages instead of applying.
    let res = s.execute(
        "edit.batch",
        &json!({
            "label": "Agent wire",
            "source": "ai",
            "commands": [
                { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0] } }
            ]
        }),
    )?;
    assert_eq!(res["staged"], json!(true));
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
    assert_eq!(s.proposals().len(), 1);

    // Reject removes it cleanly without mutating history.
    let rej = s.execute("ai.proposal.reject", &json!({ "id": 1 }))?;
    assert_eq!(rej["rejected"], json!(1));
    assert_eq!(s.proposals().len(), 0);

    // Turn review_before_apply off: source="ai" now applies immediately as 1 grouped step.
    let cfg = s.execute("ai.config.set", &json!({ "review_before_apply": false }))?;
    assert_eq!(cfg["review_before_apply"], json!(false));

    let applied = s.execute(
        "edit.batch",
        &json!({
            "label": "Direct agent wire",
            "source": "ai",
            "commands": [
                { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0] } }
            ]
        }),
    )?;
    assert_eq!(applied["steps"], json!(1));
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1));
    assert!(s.proposals().is_empty());
    Ok(())
}

#[test]
fn dry_run_failure_leaves_session_clean_and_queue_cap_is_enforced() -> Result<(), EngineError> {
    let mut s = Session::new();
    let rev_before = s.revision();

    // Failing step inside proposal dry-run rolls back completely and does not enqueue.
    let bad = s.execute(
        "ai.proposal.stage",
        &json!({
            "label": "Broken batch",
            "commands": [
                { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0] } },
                { "id": "sch.wire.add", "params": { "a": [10.0, 10.0], "b": [10.0, 10.0] } }
            ]
        }),
    );
    assert!(matches!(bad, Err(EngineError::InvalidParams(_))));
    assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(0));
    assert!(s.proposals().is_empty());
    assert_eq!(s.revision(), rev_before);

    // Forbidden nested AI command inside proposal is rejected.
    let forbidden = s.execute(
        "ai.proposal.stage",
        &json!({
            "commands": [
                { "id": "ai.config.set", "params": { "review_before_apply": false } }
            ]
        }),
    );
    assert!(matches!(forbidden, Err(EngineError::InvalidParams(_))));

    // Fill queue to MAX_STAGED_PROPOSALS and verify overflow is rejected cleanly.
    for _ in 0..MAX_STAGED_PROPOSALS {
        s.execute(
            "ai.proposal.stage",
            &json!({
                "commands": [
                    { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [20.0, 0.0] } }
                ]
            }),
        )?;
    }
    assert!(matches!(
        s.execute(
            "ai.proposal.stage",
            &json!({
                "commands": [
                    { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [20.0, 0.0] } }
                ]
            }),
        ),
        Err(EngineError::InvalidParams(_))
    ));

    // Reject all clears queue cleanly.
    let cleared = s.execute("ai.proposal.reject", &json!({ "all": true }))?;
    assert_eq!(cleared["rejected"], json!(MAX_STAGED_PROPOSALS));
    assert!(s.proposals().is_empty());
    Ok(())
}

#[test]
fn doc_load_clears_pending_proposals() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.execute(
        "ai.proposal.stage",
        &json!({
            "commands": [
                { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0] } }
            ]
        }),
    )?;
    assert_eq!(s.proposals().len(), 1);
    s.execute(
        "doc.load",
        &json!({ "name": "fresh.sch", "text": "v {xschem version=3.4.8}\n" }),
    )?;
    assert!(s.proposals().is_empty());
    Ok(())
}

#[test]
fn rejects_cross_sheet_approval_even_with_force() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.execute(
        "lib.register_symbol",
        &json!({ "name": "sub.sym", "text": "v {xschem version=3.4.8}\nK {type=subcircuit}\n" }),
    )?;
    s.execute(
        "lib.register_schematic",
        &json!({ "name": "sub.sch", "text": "v {xschem version=3.4.8}\n" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "sub.sym", "pos": [0.0, 0.0], "props": { "name": "X1" } }),
    )?;
    s.execute(
        "ai.proposal.stage",
        &json!({
            "commands": [
                { "id": "sch.wire.add", "params": { "a": [0.0, 0.0], "b": [40.0, 0.0] } }
            ]
        }),
    )?;
    s.execute("hier.descend", &json!({ "instance": "X1" }))?;
    assert!(matches!(
        s.execute("ai.proposal.approve", &json!({ "id": 1, "force": true })),
        Err(EngineError::InvalidParams(_))
    ));
    Ok(())
}

/// A session with a new layout and one shape in it.
fn with_layout() -> Result<Session, EngineError> {
    let mut s = Session::new();
    s.execute("layout.new", &json!({ "name": "inv", "cell": "inv" }))?;
    s.execute("layout.shape.add", &shape(0))?;
    Ok(s)
}

fn shape(x: i32) -> Value {
    json!({ "layer": "68/20", "rect": [x, 0, x + 1, 1] })
}

fn shapes(s: &Session) -> usize {
    let cell = s.loaded_layout().and_then(|l| l.editor.open_cell());
    cell.map_or(0, |c| c.shapes.len())
}

#[test]
fn a_batch_edits_schematic_and_layout_as_one_step_each_or_not_at_all() -> Result<(), EngineError> {
    let mut s = with_layout()?;
    let text = json!({ "id": "gfx.text.add", "params": { "text": "hi", "pos": [0, 0] } });
    let add = |x| json!({ "id": "layout.shape.add", "params": shape(x) });
    let undo = json!({ "id": "layout.undo", "params": {} });
    assert!(
        s.execute("edit.batch", &json!({ "commands": [undo] }))
            .is_err()
    );
    let bad = json!({ "id": "layout.edit.delete", "params": { "ids": [99] } });
    let failed = s.execute("edit.batch", &json!({ "commands": [add(5), bad] }));
    assert!(failed.is_err());
    assert_eq!(shapes(&s), 1);

    let commands = json!({ "label": "Both", "commands": [text, add(5), add(7)] });
    s.execute("edit.batch", &commands)?;
    assert_eq!(shapes(&s), 3);
    let undone = s
        .loaded_layout()
        .and_then(|l| l.editor.undo_label().map(str::to_owned));
    assert_eq!(undone.as_deref(), Some("Both"));
    s.execute("layout.undo", &json!({}))?;
    assert_eq!(shapes(&s), 1);
    let sheet = |s: &Session| {
        s.document
            .as_schematic()
            .map_or(0, |d| d.graphics.texts.len())
    };
    assert_eq!(sheet(&s), 1, "the schematic has a history of its own");
    s.execute("edit.undo", &json!({}))?;
    assert_eq!(sheet(&s), 0);
    Ok(())
}

#[test]
fn an_assistants_layout_edit_waits_for_a_yes_and_acts_on_what_was_selected()
-> Result<(), EngineError> {
    let mut s = with_layout()?;
    s.execute("layout.shape.add", &shape(5))?;
    s.execute("layout.select.set", &json!({ "ids": [0] }))?;
    let delete =
        json!({ "source": "ai", "commands": [{ "id": "layout.edit.delete", "params": {} }] });
    let staged = s.execute("edit.batch", &delete)?;
    assert_eq!(shapes(&s), 2, "nothing is done before the user says yes");
    assert_eq!(
        staged["proposal"]["diff_summary"],
        "Layout inv: cell inv: 1 shape removed"
    );
    // The user selects the other shape meanwhile.
    s.execute("layout.select.set", &json!({ "ids": [1] }))?;
    let id = staged["proposal"]["id"].clone();
    s.execute("ai.proposal.approve", &json!({ "id": id }))?;
    let cell = s.loaded_layout().and_then(|l| l.editor.open_cell());
    let left: Vec<u32> = cell.map_or_else(Vec::new, |c| c.shapes.iter().map(|x| x.id.0).collect());
    assert_eq!(left, [1]);

    let script = json!({ "source": "ai", "code": "lunarschem.layout('shape.add', { layer = '68/20', rect = {0, 0, 1, 1} })" });
    let staged = s.execute("script.eval", &script)?;
    assert_eq!((staged["staged"].as_bool(), shapes(&s)), (Some(true), 1));
    let id = staged["proposal"]["id"].clone();
    s.execute("layout.shape.add", &shape(9))?;
    let approve = |force: bool| json!({ "id": id, "force": force });
    let stale = s.execute("ai.proposal.approve", &approve(false));
    assert!(stale.is_err_and(|e| e.to_string().contains("layout was changed")));
    s.execute("layout.new", &json!({ "name": "other", "discard": true }))?;
    let other = s.execute("ai.proposal.approve", &approve(true));
    assert!(other.is_err_and(|e| e.to_string().contains("not the open one")));

    let file = json!({ "of": "x", "from": "/home/me/secret.gds", "at": [0, 0] });
    assert!(assistant_param_refusal("layout.instance.add", &file).is_some());
    let step = json!({ "steps": [{ "id": "layout.instance.add", "params": file }] });
    assert!(assistant_param_refusal("layout.batch", &step).is_some());
    Ok(())
}

/// Each way in had a list of its own, and what one refused went through another.
#[test]
fn an_assistant_gets_the_same_answer_by_every_way_in() -> Result<(), EngineError> {
    let mut s = with_layout()?;
    for id in [
        "workspace.load",
        "workspace.trust_tools",
        "lib.register_symbol",
        "project.config.load_toml",
        "doc.sheets.mark_saved",
        "edit.history.clear",
        "edit.history.import",
        "model.convert",
        "model.fetch.approve",
        "model.sources.set",
        "app.update.install",
    ] {
        assert!(!is_assistant_allowed_command(id), "{id}");
        let steps = json!({ "source": "ai", "commands": [{ "id": id, "params": {} }] });
        assert!(assistant_param_refusal("edit.batch", &steps).is_some());
        for command in ["edit.batch", "ai.proposal.stage"] {
            let refused = s.execute(command, &steps);
            assert!(refused.is_err_and(|e| e.to_string().contains(id)), "{id}");
        }
        let script = json!({ "source": "ai", "code": format!("lunarschem.exec('{id}', {{}})") });
        let refused = s.execute("script.eval", &script);
        assert!(refused.is_err_and(|e| e.to_string().contains(id)), "{id}");
    }
    let file = |key: &str| json!({ key: "/etc/hosts", "text": ".include /etc/hosts" });
    for (id, key) in [
        ("model.validate", "allow_paths"),
        ("model.validate", "search_dirs"),
        ("model.inspect", "base_dir"),
        ("wave.load", "path"),
        ("sim.run", "working_dir"),
        ("sim.veriloga.inspect", "osdi_path"),
    ] {
        assert!(is_assistant_allowed_command(id), "{id}");
        assert!(assistant_param_refusal(id, &file(key)).is_some(), "{key}");
    }
    // A place in the hierarchy and a shape are no files.
    assert!(assistant_param_refusal("hier.navigate", &json!({ "path": "x1.x2" })).is_none());
    Ok(())
}
