// SPDX-License-Identifier: GPL-3.0-or-later
//! The provider list in Preferences > AI and the chat panel that uses it:
//! found tools join the list, "Show in chat" decides what the panel's picker
//! offers, picking a provider and model sets up the chat, and the panel's own
//! extras (auto mode, Retry, Enter to send, starters, compact) work. Runner and
//! assistant names here are made up; the real list lives in the assistant
//! crate's data file.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use lunarschem_assistant::local::{
    AssistantFound, AssistantState, LocalDetection, LocalModel, RunnerState, RunnerStatus, Runs,
};
use lunarschem_ui_egui::{LunarSchemUi, PlatformRequest};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn run_frame(app: &mut LunarSchemUi, ctx: &egui::Context, input: RawInput) {
    let _ = ctx.run(input, |ctx| app.ui(ctx));
}

fn input() -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(1280.0, 800.0))),
        ..RawInput::default()
    }
}

fn click(app: &mut LunarSchemUi, ctx: &egui::Context, id: &str) -> TestResult {
    let pos = app
        .last_layout
        .control_rects
        .get(id)
        .copied()
        .ok_or_else(|| format!("missing control `{id}`"))?
        .center();
    for pressed in [true, false] {
        let mut frame = input();
        frame.events.push(Event::PointerMoved(pos));
        frame.events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        run_frame(app, ctx, frame);
    }
    run_frame(app, ctx, input());
    Ok(())
}

fn runner(id: &str, status: RunnerStatus, models: &[&str]) -> RunnerState {
    RunnerState {
        id: id.to_owned(),
        name: format!("Runner {id}"),
        status,
        installed: true,
        models: models
            .iter()
            .map(|m| LocalModel {
                id: (*m).to_owned(),
                online: false,
                limits: lunarschem_assistant::ModelLimits::default(),
            })
            .collect(),
        endpoint: format!("http://127.0.0.1:9{}/v1", id.len()),
        start_hint: None,
    }
}

/// AI features on, a host that runs assistants, and one look-up that found a
/// ready runner `alpha`, a runner `beta` with no models, and a ready assistant
/// `helper`.
fn app_after_detect() -> Result<LunarSchemUi, Box<dyn std::error::Error>> {
    let mut app = LunarSchemUi::new();
    app.set_show_ai_features(true);
    app.assistant.agent.supported = true;
    assert!(
        app.local_detection_summary().starts_with("Looks for"),
        "before a look-up the summary says how to start one: {}",
        app.local_detection_summary()
    );
    let request_id = app.detect_local_ai_tools().ok_or("detect was refused")?;
    assert!(app.local_detection_summary().starts_with("Looking"));
    app.drain_platform_requests();
    let detection = LocalDetection {
        runners: vec![
            runner("alpha", RunnerStatus::Ready, &["tiny", "big"]),
            runner("beta", RunnerStatus::NoModels, &[]),
            runner("gamma", RunnerStatus::NotFound, &[]),
        ],
        assistants: vec![AssistantState {
            id: "helper".to_owned(),
            name: "Helper".to_owned(),
            runs: Runs::Either,
            found: AssistantFound::Ready {
                program_path: "/opt/helper".to_owned(),
            },
        }],
    };
    app.handle_local_detection(request_id, Ok(detection));
    Ok(app)
}

#[test]
fn a_look_up_adds_found_tools_and_says_what_it_found() -> TestResult {
    let app = app_after_detect()?;
    let summary = app.local_detection_summary();
    assert!(
        summary.contains("Found 2 model runners and 1 coding assistant"),
        "{summary}"
    );
    assert!(
        summary.contains("Nothing was started or installed."),
        "{summary}"
    );

    let settings = &app.assistant.settings;
    let ids: Vec<&str> = settings.providers.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["runner.alpha", "runner.beta", "assistant.helper"]);
    // Only what is ready to use shows in the chat at first.
    let chat: Vec<&str> = settings.chat_providers().map(|p| p.id.as_str()).collect();
    assert_eq!(chat, ["runner.alpha", "assistant.helper"]);
    Ok(())
}

/// A runner saved from an earlier launch with no models (it asked for its
/// key) used to leave the panel at "Add a model" until Detect was pressed in
/// Preferences. The panel now looks once by itself and the models appear.
#[test]
fn a_runner_in_chat_with_no_models_looks_for_them_once() -> TestResult {
    let mut app = LunarSchemUi::new();
    app.set_show_ai_features(true);
    let keyed = |models: &[&str]| LocalDetection {
        runners: vec![runner("keyed", RunnerStatus::NeedsKey, models)],
        assistants: Vec::new(),
    };
    app.assistant.settings.merge_detection(&keyed(&[]));
    let provider = app
        .assistant
        .settings
        .provider_mut("runner.keyed")
        .ok_or("runner not added")?;
    provider.show_in_chat = true;
    app.assistant.settings.active = Some("runner.keyed".to_owned());
    app.toggle_assistant_panel();
    let ctx = egui::Context::default();
    let detects = |app: &mut LunarSchemUi| -> Vec<u64> {
        app.drain_platform_requests()
            .iter()
            .filter_map(|r| match r {
                PlatformRequest::AssistantDetectLocal { request_id } => Some(*request_id),
                _ => None,
            })
            .collect()
    };
    run_frame(&mut app, &ctx, input());
    run_frame(&mut app, &ctx, input());
    let asked = detects(&mut app);
    assert_eq!(asked.len(), 1, "one look-up, not one per frame");

    app.handle_local_detection(asked[0], Ok(keyed(&["coder-7b"])));
    run_frame(&mut app, &ctx, input());
    assert!(detects(&mut app).is_empty(), "once per launch");
    let provider = app
        .assistant
        .settings
        .active_provider()
        .ok_or("no provider")?;
    assert_eq!(provider.model, "coder-7b");
    Ok(())
}

#[test]
fn picking_a_provider_and_model_sets_up_the_chat() -> TestResult {
    let mut app = app_after_detect()?;
    assert!(app.select_ai_provider("runner.alpha"));
    assert!(app.select_ai_model("big"));
    let config = &app.assistant.session.config;
    assert_eq!(config.model, "big");
    assert!(config.endpoint_url.starts_with("http://127.0.0.1:"));

    // A provider that is off in the chat cannot be picked.
    assert!(!app.select_ai_provider("runner.beta"));

    // Switching the active one off moves the chat to the next one shown.
    app.set_ai_provider_in_chat("runner.alpha", false);
    assert_ne!(
        app.assistant.settings.active.as_deref(),
        Some("runner.alpha")
    );
    app.set_ai_provider_in_chat("runner.alpha", true);

    // Picking the coding assistant starts it; picking a runner ends it again.
    app.drain_platform_requests();
    assert!(app.select_ai_provider("assistant.helper"));
    assert!(app.drain_platform_requests().iter().any(|r| matches!(
        r,
        PlatformRequest::AssistantAgentStart { assistant_id, .. } if assistant_id == "helper"
    )));
    assert!(
        !app.select_ai_model("big"),
        "a coding assistant takes no model"
    );
    assert!(app.select_ai_provider("runner.alpha"));
    assert!(!app.coding_assistant_open());
    assert_eq!(
        app.assistant.session.config.model, "big",
        "the picked model is kept"
    );

    // A second look-up keeps the user's choices.
    let request_id = app.detect_local_ai_tools().ok_or("detect")?;
    app.set_ai_provider_in_chat("assistant.helper", false);
    app.handle_local_detection(
        request_id,
        Ok(LocalDetection {
            runners: vec![runner("alpha", RunnerStatus::Ready, &["tiny", "big"])],
            assistants: vec![AssistantState {
                id: "helper".to_owned(),
                name: "Helper".to_owned(),
                runs: Runs::Either,
                found: AssistantFound::Ready {
                    program_path: "/opt/helper".to_owned(),
                },
            }],
        }),
    );
    let helper = app
        .assistant
        .settings
        .provider("assistant.helper")
        .ok_or("helper")?;
    assert!(!helper.show_in_chat);
    assert_eq!(app.assistant.session.config.model, "big");
    Ok(())
}

#[test]
fn the_panel_shows_only_the_pickers_and_the_chat() -> TestResult {
    let ctx = egui::Context::default();
    let mut app = app_after_detect()?;
    assert!(app.select_ai_provider("runner.alpha"));
    app.toggle_assistant_panel();
    run_frame(&mut app, &ctx, input());
    run_frame(&mut app, &ctx, input());
    let controls = &app.last_layout.registered_controls;
    for id in [
        "ai.chat.provider",
        "ai.chat.model",
        "ai.mode",
        "ai.compact",
        "ai.chat.new",
        "ai.settings.open",
        "ai.starter.0",
        "ai.composer.input",
        "ai.composer.send",
    ] {
        assert!(controls.contains(id), "missing panel control `{id}`");
    }
    // Setup fields live in Preferences, not in the panel.
    assert!(!controls.iter().any(|c| c.starts_with("prefs.ai.")));

    click(&mut app, &ctx, "ai.settings.open")?;
    run_frame(&mut app, &ctx, input());
    for id in [
        "prefs.ai.detect",
        "prefs.ai.show.runner.alpha",
        "prefs.ai.show.runner.beta",
        "prefs.ai.show.assistant.helper",
        "prefs.ai.add_endpoint",
        "prefs.ai.compact",
    ] {
        assert!(
            app.last_layout.registered_controls.contains(id),
            "missing preferences control `{id}`"
        );
    }
    Ok(())
}

#[test]
fn with_no_provider_the_panel_offers_setup() -> TestResult {
    let ctx = egui::Context::default();
    let mut app = LunarSchemUi::new();
    app.set_show_ai_features(true);
    app.toggle_assistant_panel();
    run_frame(&mut app, &ctx, input());
    run_frame(&mut app, &ctx, input());
    assert!(app.last_layout.registered_controls.contains("ai.setup"));
    assert!(
        !app.last_layout
            .registered_controls
            .contains("ai.chat.provider")
    );
    Ok(())
}

#[test]
fn auto_mode_retry_enter_and_starters() -> TestResult {
    let ctx = egui::Context::default();
    let mut app = app_after_detect()?;
    assert!(app.select_ai_provider("runner.alpha"));
    app.toggle_assistant_panel();
    run_frame(&mut app, &ctx, input());
    // The local runner's empty key slot is read once; answer it.
    let slot = app.assistant.session.config.api_key_slot.clone();
    app.drain_platform_requests();
    app.set_assistant_secret_loaded(&slot, None);

    // Auto mode is off by default and is the review setting turned off.
    assert!(!app.ai_auto_mode());
    app.set_ai_auto_mode(true)?;
    assert!(app.ai_auto_mode());
    assert!(!app.session.ai_review_before_apply());
    app.set_ai_auto_mode(false)?;
    assert!(app.session.ai_review_before_apply());

    // Retry with nothing sent yet is refused.
    assert!(app.retry_assistant_prompt().is_err());

    // A starter prompt is sent as it is.
    run_frame(&mut app, &ctx, input());
    click(&mut app, &ctx, "ai.starter.0")?;
    let sent = app.drain_platform_requests();
    assert!(
        sent.iter()
            .any(|r| matches!(r, PlatformRequest::AssistantHttp { .. })),
        "the starter was not sent: {sent:?} {:?}",
        app.assistant.last_error
    );
    let first = app.assistant.last_prompt.clone().ok_or("no last prompt")?;
    app.stop_assistant_turn();

    // Retry sends the same prompt again.
    app.retry_assistant_prompt()?;
    assert_eq!(app.assistant.last_prompt.as_deref(), Some(first.as_str()));
    app.stop_assistant_turn();
    app.drain_platform_requests();

    // Enter in the composer sends; the draft is cleared.
    run_frame(&mut app, &ctx, input());
    click(&mut app, &ctx, "ai.composer.input")?;
    let enter = |modifiers| {
        let mut frame = input();
        frame.modifiers = modifiers;
        frame.events.push(Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        });
        frame
    };
    // With Shift it starts a new line instead.
    app.assistant.prompt_draft = "List the nets".to_owned();
    run_frame(&mut app, &ctx, enter(Modifiers::SHIFT));
    assert!(app.assistant.prompt_draft.contains('\n'));
    assert_eq!(app.assistant.last_prompt.as_deref(), Some(first.as_str()));
    app.assistant.prompt_draft = "List the nets".to_owned();
    run_frame(&mut app, &ctx, enter(Modifiers::NONE));
    run_frame(&mut app, &ctx, input());
    assert_eq!(app.assistant.last_prompt.as_deref(), Some("List the nets"));
    assert!(app.assistant.prompt_draft.is_empty());
    assert!(
        app.drain_platform_requests()
            .iter()
            .any(|r| matches!(r, PlatformRequest::AssistantHttp { .. }))
    );

    // The next message can be typed while the answer is on its way. The words go
    // in the box, not to the canvas, where "r" would rotate the selection.
    assert!(app.assistant.is_busy());
    let mut typed = input();
    typed.events.push(Event::Text("r".to_owned()));
    run_frame(&mut app, &ctx, typed);
    assert_eq!(app.assistant.prompt_draft, "r");
    run_frame(&mut app, &ctx, enter(Modifiers::NONE));
    assert_eq!(
        app.assistant.prompt_draft, "r",
        "kept until the answer is in"
    );
    app.stop_assistant_turn();

    // Compact is a saved setting the panel follows.
    run_frame(&mut app, &ctx, input());
    click(&mut app, &ctx, "ai.compact")?;
    assert!(app.assistant.settings.compact);
    Ok(())
}
