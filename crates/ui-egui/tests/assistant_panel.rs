// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 headless `egui::Context` tests for M6 Phase 3: `show_ai_features`
//! master gating, floating BYOA Assistant Panel, inline Proposal Diff review
//! cards, Sans-I/O tool loop integration, stale warnings, and single-step undo.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_assistant::{DEFAULT_API_KEY_SLOT, HttpResponse, ProviderKind, SecretString};
use lunarschem_ui_egui::{LunarSchemUi, PlatformRequest};
use serde_json::json;

fn run_frame(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    input: RawInput,
) -> egui::FullOutput {
    ctx.run(input, |ctx| {
        ui_state.ui(ctx);
    })
}

fn default_input(width: f32, height: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height))),
        ..RawInput::default()
    }
}

fn click_at(ui_state: &mut LunarSchemUi, ctx: &egui::Context, pos: Pos2) {
    let mut down = default_input(1280.0, 800.0);
    down.events.push(Event::PointerMoved(pos));
    down.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, down);

    let mut up = default_input(1280.0, 800.0);
    up.events.push(Event::PointerMoved(pos));
    up.events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    run_frame(ui_state, ctx, up);
    run_frame(ui_state, ctx, default_input(1280.0, 800.0));
}

#[test]
fn ai_panel_and_secret_requests_stay_absent_when_disabled() {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();

    assert!(!app.show_ai_features);
    app.toggle_assistant_panel();
    assert!(!app.panels.assistant.open);

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        !app.last_layout
            .registered_controls
            .iter()
            .any(|id| id.starts_with("ai.") || id == "top.ai_assistant"),
        "AI controls leaked when show_ai_features=false: {:?}",
        app.last_layout.registered_controls
    );
    assert!(app.drain_platform_requests().is_empty());

    // Turning AI on, opening panel, then turning AI off hides everything and clears drafts.
    app.set_show_ai_features(true);
    app.toggle_assistant_panel();
    app.assistant.api_key_draft = "sk-temporary-draft".to_owned();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.last_layout.registered_controls.contains("ai.panel"));

    app.set_show_ai_features(false);
    assert!(!app.panels.assistant.open);
    assert!(app.assistant.api_key_draft.is_empty());
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!app.last_layout.registered_controls.contains("ai.panel"));
    assert!(
        !app.last_layout
            .registered_controls
            .contains("top.ai_assistant")
    );
}

#[test]
fn assistant_panel_settings_review_toggle_and_secret_intents() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.set_show_ai_features(true);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    // Click the Top App Bar `AI Assistant` toggle to open the floating panel.
    let top_ai_rect = app
        .last_layout
        .control_rects
        .get("top.ai_assistant")
        .copied()
        .ok_or("missing top.ai_assistant rect")?;
    click_at(&mut app, &ctx, top_ai_rect.center());
    assert!(app.panels.assistant.open);
    assert!(app.last_layout.registered_controls.contains("ai.panel"));
    assert!(app.last_layout.registered_controls.contains("ai.mode"));

    // Opening the panel emits AssistantSecretLoad at most once.
    let reqs = app.drain_platform_requests();
    assert_eq!(reqs.len(), 1);
    assert!(matches!(
        reqs.first(),
        Some(PlatformRequest::AssistantSecretLoad { slot }) if slot == DEFAULT_API_KEY_SLOT
    ));

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(app.drain_platform_requests().is_empty());

    // Setup lives in Preferences > AI; the panel's Settings button opens it.
    app.add_ai_endpoint();
    app.open_ai_preferences();
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    for control in [
        "prefs.show_ai_features",
        "prefs.ai.detect",
        "prefs.ai.add_endpoint",
        "prefs.ai.show.endpoint.1",
        "prefs.ai.protocol.endpoint.1",
        "prefs.ai.url.endpoint.1",
        "prefs.ai.models.endpoint.1",
        "prefs.ai.key_save.endpoint.1",
        "prefs.ai.key_clear.endpoint.1",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(control),
            "missing settings control `{control}`"
        );
    }
    // The first endpoint keeps the old key slot, which was already read once.
    assert!(app.drain_platform_requests().is_empty());

    // Saving a key emits a redacted PlatformRequest::AssistantSecretSave.
    app.save_assistant_api_key(SecretString::new("sk-top-secret-key-9876"));
    assert!(app.assistant.has_api_key());
    let save_reqs = app.drain_platform_requests();
    assert_eq!(save_reqs.len(), 1);
    let debug_dump = format!("{save_reqs:?}");
    assert!(!debug_dump.contains("sk-top-secret"));
    assert!(debug_dump.contains("[REDACTED]"));

    // Toggle `Review before apply` through engine `ai.config.set`.
    assert!(app.session.ai_review_before_apply());
    app.set_ai_review_before_apply(false)?;
    assert!(!app.session.ai_review_before_apply());
    app.set_ai_review_before_apply(true)?;
    assert!(app.session.ai_review_before_apply());

    // Deleting the key clears memory cache and emits AssistantSecretDelete.
    app.delete_assistant_api_key();
    assert!(!app.assistant.has_api_key());
    let del_reqs = app.drain_platform_requests();
    assert!(matches!(
        del_reqs.first(),
        Some(PlatformRequest::AssistantSecretDelete { .. })
    ));
    Ok(())
}

#[test]
fn a_prompt_waits_for_the_stored_key_and_then_goes_out() -> Result<(), String> {
    let mut app = LunarSchemUi::new();
    app.set_show_ai_features(true);
    app.toggle_assistant_panel(); // queues AssistantSecretLoad; the key is not loaded yet
    app.assistant.prompt_draft = "List nets".to_owned();

    let err = app
        .send_assistant_prompt()
        .err()
        .ok_or("send must fail while the key loads")?;
    assert!(err.contains("still loading"), "{err}");
    let reqs = app.drain_platform_requests();
    assert!(
        matches!(
            reqs.as_slice(),
            [PlatformRequest::AssistantSecretLoad { .. }]
        ),
        "no AssistantHttp may be queued: {reqs:?}"
    );
    assert_eq!(app.assistant.prompt_draft, "List nets");

    // Pressing Send waits for the key, then the prompt goes out by itself, once.
    let waiting = || -> Result<(LunarSchemUi, String), String> {
        let mut app = LunarSchemUi::new();
        app.set_show_ai_features(true);
        app.toggle_assistant_panel();
        let config = &mut app.assistant.session.config;
        config.provider = ProviderKind::OpenAiCompatible;
        config.model = "some-model".to_owned();
        config.endpoint_url = "http://localhost:11434/v1/chat".to_owned();
        let slot = config.api_key_slot.clone();
        app.assistant.prompt_draft = "List nets".to_owned();
        app.submit_assistant_prompt()?;
        let _ = app.drain_platform_requests();
        Ok((app, slot))
    };
    let (mut app, slot) = waiting()?;
    for _ in 0..2 {
        app.set_assistant_secret_loaded(&slot, Some(SecretString::new("key")));
    }
    let sent = app.drain_platform_requests();
    assert!(
        matches!(sent.as_slice(), [PlatformRequest::AssistantHttp { .. }]),
        "{sent:?}"
    );

    // The Stop button ends the wait at once, and a new prompt can be sent.
    let ctx = egui::Context::default();
    for _ in 0..3 {
        run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    }
    let stop = app
        .last_layout
        .control_rects
        .get("ai.composer.stop")
        .copied();
    click_at(&mut app, &ctx, stop.ok_or("no Stop button")?.center());
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(!app.assistant.is_busy());
    assert!(
        app.last_layout
            .control_rects
            .contains_key("ai.composer.send")
    );

    // Without a keychain a provider that takes a key keeps the prompt and says why.
    let (mut app, slot) = waiting()?;
    app.set_assistant_secret_failed(&slot, "no keychain".to_owned());
    assert_eq!(app.assistant.last_error.as_deref(), Some("no keychain"));
    assert_eq!(app.assistant.prompt_draft, "List nets");
    assert!(app.drain_platform_requests().is_empty());
    Ok(())
}

#[test]
fn end_to_end_sans_io_tool_loop_stages_diff_card_approves_and_undoes_in_one_step()
-> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.set_show_ai_features(true);
    app.toggle_assistant_panel();
    let _ = app.drain_platform_requests(); // drain initial AssistantSecretLoad

    app.assistant.session.config.provider = ProviderKind::OpenAiCompatible;
    app.assistant.session.config.endpoint_url =
        "http://localhost:11434/v1/chat/completions".to_owned();
    app.assistant.session.config.model = "qwen2.5-coder".to_owned();

    let (orig_insts, orig_wires) = {
        let sch = app
            .session
            .document
            .as_schematic()
            .ok_or("expected schematic")?;
        (sch.instances.len(), sch.wires.len())
    };

    // 1. User sends a prompt via the Sans-I/O controller.
    app.assistant.prompt_draft = "Add a resistor and wire it to the right".to_owned();
    let req_id_1 = app.send_assistant_prompt()?;
    assert!(app.assistant.is_busy());

    let reqs_1 = app.drain_platform_requests();
    assert_eq!(reqs_1.len(), 1);
    let Some(PlatformRequest::AssistantHttp {
        request_id,
        request,
    }) = reqs_1.first()
    else {
        return Err(format!("expected AssistantHttp, got {reqs_1:?}"));
    };
    assert_eq!(*request_id, req_id_1);
    assert!(request.body.contains("Add a resistor"));
    assert!(!request.body.contains("ai_proposal_approve"));
    assert!(!request.body.contains("ai_config_set"));

    // 2. Mock model replies with two mutating tool calls in one turn.
    let tool_call_body = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "",
                "tool_calls": [
                    {
                        "id": "call_1",
                        "type": "function",
                        "function": {
                            "name": "sch_instance_place",
                            "arguments": json!({
                                "symbol": "res.sym",
                                "pos": [240.0, -40.0],
                                "rot": 0,
                                "flip": false
                            }).to_string()
                        }
                    },
                    {
                        "id": "call_2",
                        "type": "function",
                        "function": {
                            "name": "sch_wire_add",
                            "arguments": json!({
                                "a": [240.0, -40.0],
                                "b": [280.0, -40.0],
                                "route": "direct"
                            }).to_string()
                        }
                    }
                ]
            }
        }]
    })
    .to_string();

    // The user went to another document meanwhile: the answer still goes to this one.
    app.open_new_tab();
    app.handle_assistant_http_response(
        req_id_1,
        Ok(HttpResponse {
            status: 200,
            body: tool_call_body,
        }),
    );
    assert!(app.session.proposals().is_empty());
    assert!(app.switch_tab(0));

    // Coalesced into 1 staged proposal; live schematic stays completely untouched!
    assert_eq!(app.session.proposals().len(), 1);
    {
        let sch = app
            .session
            .document
            .as_schematic()
            .ok_or("expected schematic")?;
        assert_eq!(sch.instances.len(), orig_insts);
        assert_eq!(sch.wires.len(), orig_wires);
    }

    // 3. Second HTTP request carries the tool results back to the model; deliver final reply.
    let reqs_2 = app.drain_platform_requests();
    let Some(PlatformRequest::AssistantHttp {
        request_id: req_id_2,
        ..
    }) = reqs_2.first()
    else {
        return Err(format!("expected follow-up AssistantHttp, got {reqs_2:?}"));
    };
    let final_reply_body = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "I staged a proposal adding a resistor and connecting wire for your review."
            }
        }]
    })
    .to_string();
    app.handle_assistant_http_response(
        *req_id_2,
        Ok(HttpResponse {
            status: 200,
            body: final_reply_body,
        }),
    );
    assert!(!app.assistant.is_busy());

    // 4. Render headless UI frames (2 passes so egui Area bounds settle) and inspect diff card.
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    for control in [
        "ai.panel",
        "ai.proposals.list",
        "ai.proposal.card.1",
        "ai.proposal.approve.1",
        "ai.proposal.reject.1",
        "ai.chat.messages",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(control),
            "missing expected proposal UI control `{control}`"
        );
    }
    if let (Some(insp), Some(ai_rect)) = (
        app.last_layout.inspector_rect,
        app.last_layout.assistant_panel_rect,
    ) {
        assert!(
            ai_rect.right() <= insp.left() + 1.0,
            "Assistant Panel ({ai_rect:?}) overlapped Inspector ({insp:?})"
        );
    }

    // 5. Click `Approve` on proposal #1 and verify single-step atomic apply + undo!
    let approve_rect = app
        .last_layout
        .control_rects
        .get("ai.proposal.approve.1")
        .copied()
        .ok_or("missing ai.proposal.approve.1 rect")?;
    click_at(&mut app, &ctx, approve_rect.center());

    assert!(app.session.proposals().is_empty());
    {
        let sch = app
            .session
            .document
            .as_schematic()
            .ok_or("expected schematic")?;
        assert_eq!(sch.instances.len(), orig_insts + 1);
        assert_eq!(sch.wires.len(), orig_wires + 1);
    }

    // One undo reverts both the resistor placement AND the wire segment together.
    app.undo()?;
    {
        let sch = app
            .session
            .document
            .as_schematic()
            .ok_or("expected schematic")?;
        assert_eq!(sch.instances.len(), orig_insts);
        assert_eq!(sch.wires.len(), orig_wires);
    }
    Ok(())
}

#[test]
fn stale_proposal_shows_warning_and_reject_discards_without_mutating() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.set_show_ai_features(true);
    app.toggle_assistant_panel();

    // Stage a proposal via engine command.
    app.session
        .execute(
            "ai.proposal.stage",
            &json!({
                "label": "Add bypass wire",
                "commands": [{
                    "id": "sch.wire.add",
                    "params": { "a": [100.0, 20.0], "b": [140.0, 20.0], "route": "direct" }
                }]
            }),
        )
        .map_err(|e| e.to_string())?;

    // Mutate the schematic manually so `document_revision()` advances -> proposal becomes stale.
    app.session
        .execute(
            "sch.wire.add",
            &json!({ "a": [200.0, 0.0], "b": [240.0, 0.0], "route": "direct" }),
        )
        .map_err(|e| e.to_string())?;
    let wires_before_reject = app
        .session
        .document
        .as_schematic()
        .map_or(0, |s| s.wires.len());
    let cursor_before_reject = app.session.history().cursor();

    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    assert!(
        app.last_layout
            .registered_controls
            .contains("ai.proposal.stale.1")
    );

    let reject_rect = app
        .last_layout
        .control_rects
        .get("ai.proposal.reject.1")
        .copied()
        .ok_or("missing ai.proposal.reject.1 rect")?;
    click_at(&mut app, &ctx, reject_rect.center());

    assert!(app.session.proposals().is_empty());
    assert_eq!(
        app.session
            .document
            .as_schematic()
            .map_or(0, |s| s.wires.len()),
        wires_before_reject
    );
    assert_eq!(app.session.history().cursor(), cursor_before_reject);
    Ok(())
}

/// An agent can be connected without a single AI feature on, and its edits must not wait unseen.
#[test]
fn a_waiting_edit_shows_and_can_be_approved_with_ai_features_off() -> Result<(), String> {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    let wire = json!({ "id": "sch.wire.add", "params": { "a": [100.0, 20.0], "b": [140.0, 20.0], "route": "direct" } });
    app.session
        .execute(
            "ai.proposal.stage",
            &json!({ "label": "Add wire", "commands": [wire] }),
        )
        .map_err(|e| e.to_string())?;
    let wires = |app: &LunarSchemUi| {
        app.session
            .document
            .as_schematic()
            .map_or(0, |s| s.wires.len())
    };
    let before = wires(&app);
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));

    for control in ["top.ai_assistant", "ai.proposal.approve.1"] {
        let rect = app.last_layout.control_rects.get(control).copied();
        click_at(
            &mut app,
            &ctx,
            rect.ok_or(format!("missing {control}"))?.center(),
        );
    }
    assert_eq!(wires(&app), before + 1);

    // Nothing waits any more, so nothing of it is left, and no key was asked for on the way.
    run_frame(&mut app, &ctx, default_input(1280.0, 800.0));
    let left = &app.last_layout.registered_controls;
    assert!(!app.panels.assistant.open);
    assert!(
        !left
            .iter()
            .any(|id| id.starts_with("ai.") || id == "top.ai_assistant"),
        "{left:?}"
    );
    assert!(
        !app.drain_platform_requests()
            .iter()
            .any(|r| matches!(r, PlatformRequest::AssistantSecretLoad { .. }))
    );
    Ok(())
}
