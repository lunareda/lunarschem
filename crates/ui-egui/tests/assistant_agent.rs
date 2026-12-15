// SPDX-License-Identifier: GPL-3.0-or-later
//! Talking to a coding assistant found on this computer: the panel only sends
//! requests to the host and shows what comes back. Tool names here are made
//! up; the real list lives in the assistant crate's data file.

use egui::{Pos2, RawInput, Rect};
use ferroschem_assistant::acp::{AcpEvent, AgentModel, PermissionChoice};
use ferroschem_assistant::local::{AssistantFound, AssistantState, LocalDetection, Runs};
use ferroschem_ui_egui::assistant::agent::AgentLine;
use ferroschem_ui_egui::{FerroSchemUi, PlatformRequest};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A window with AI features on, a host that can run assistants, and one
/// found assistant called `helper`.
fn app_with_found_assistant() -> Result<FerroSchemUi, Box<dyn std::error::Error>> {
    let mut app = FerroSchemUi::new();
    app.set_show_ai_features(true);
    app.assistant.agent.supported = true;
    let request_id = app.detect_local_ai_tools().ok_or("detect was refused")?;
    app.drain_platform_requests();
    let detection = LocalDetection {
        runners: Vec::new(),
        assistants: vec![
            AssistantState {
                id: "helper".to_owned(),
                name: "Helper".to_owned(),
                runs: Runs::Either,
                found: AssistantFound::Ready {
                    program_path: "/opt/helper".to_owned(),
                },
            },
            AssistantState {
                id: "absent".to_owned(),
                name: "Absent".to_owned(),
                runs: Runs::Online,
                found: AssistantFound::NotFound,
            },
        ],
    };
    app.handle_local_detection(request_id, Ok(detection));
    Ok(app)
}

#[test]
fn start_asks_the_host_and_refuses_what_was_not_found() -> TestResult {
    let mut app = app_with_found_assistant()?;
    assert!(!app.start_coding_assistant("absent"));
    assert!(app.drain_platform_requests().is_empty());

    app.source_path = Some("/work/amp/top.sch".to_owned());
    assert!(app.start_coding_assistant("helper"));
    let requests = app.drain_platform_requests();
    assert!(requests.iter().any(|r| matches!(
        r,
        PlatformRequest::AssistantAgentStart { assistant_id, working_dir }
            if assistant_id == "helper" && working_dir.as_deref() == Some("/work/amp")
    )));

    // Without a host that can run them, nothing starts.
    app.end_coding_assistant();
    app.assistant.agent.supported = false;
    assert!(!app.start_coding_assistant("helper"));
    Ok(())
}

#[test]
fn prompt_and_answer_build_the_conversation() -> TestResult {
    let mut app = app_with_found_assistant()?;
    assert!(app.start_coding_assistant("helper"));
    app.handle_agent_events(vec![AcpEvent::SessionReady]);
    app.drain_platform_requests();

    app.assistant.prompt_draft = "Label the output net".to_owned();
    app.send_agent_prompt()?;
    assert!(app.assistant.agent.turn_active());
    assert!(app.send_agent_prompt().is_err(), "one turn at a time");
    let requests = app.drain_platform_requests();
    assert!(requests.iter().any(|r| matches!(
        r,
        PlatformRequest::AssistantAgentPrompt { text } if text == "Label the output net"
    )));

    app.handle_agent_events(vec![
        AcpEvent::AgentText("Adding ".to_owned()),
        AcpEvent::AgentText("a label.".to_owned()),
        AcpEvent::ToolCall {
            id: "t1".to_owned(),
            title: "ferroschem edit".to_owned(),
            status: "pending".to_owned(),
        },
        AcpEvent::ToolCallStatus {
            id: "t1".to_owned(),
            status: "completed".to_owned(),
        },
        AcpEvent::TurnEnded {
            stop_reason: "end_turn".to_owned(),
        },
    ]);
    assert!(!app.assistant.agent.turn_active());
    let session = app.assistant.agent.session.as_ref().ok_or("no session")?;
    assert!(
        session
            .transcript
            .contains(&AgentLine::Agent("Adding a label.".to_owned()))
    );
    assert!(session.transcript.iter().any(|l| matches!(
        l,
        AgentLine::Tool { id, status, .. } if id == "t1" && status == "completed"
    )));
    Ok(())
}

#[test]
fn permission_questions_are_answered_once_and_stop_ends_the_session() -> TestResult {
    let mut app = app_with_found_assistant()?;
    assert!(app.start_coding_assistant("helper"));
    app.drain_platform_requests();
    let choices = vec![
        PermissionChoice {
            option_id: "yes".to_owned(),
            name: "Allow".to_owned(),
            allows: true,
        },
        PermissionChoice {
            option_id: "no".to_owned(),
            name: "Reject".to_owned(),
            allows: false,
        },
    ];
    app.handle_agent_events(vec![AcpEvent::PermissionRequested {
        request_key: "7".to_owned(),
        title: "Run a shell command".to_owned(),
        choices,
    }]);
    app.answer_agent_permission(false);
    app.answer_agent_permission(true); // already answered: nothing more is sent
    let requests = app.drain_platform_requests();
    let answers: Vec<_> = requests
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::AssistantAgentPermission {
                request_key,
                option_id,
            } => Some((request_key.clone(), option_id.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(answers, vec![("7".to_owned(), Some("no".to_owned()))]);

    // Turning AI features off stops the assistant.
    app.set_show_ai_features(false);
    assert!(app.assistant.agent.session.is_none());
    assert!(
        app.drain_platform_requests()
            .iter()
            .any(|r| matches!(r, PlatformRequest::AssistantAgentStop))
    );
    Ok(())
}

#[test]
fn questions_asked_together_are_each_answered_in_order() -> TestResult {
    let mut app = app_with_found_assistant()?;
    assert!(app.start_coding_assistant("helper"));
    app.drain_platform_requests();
    let choices = vec![
        PermissionChoice {
            option_id: "yes".to_owned(),
            name: "Allow".to_owned(),
            allows: true,
        },
        PermissionChoice {
            option_id: "no".to_owned(),
            name: "Reject".to_owned(),
            allows: false,
        },
    ];
    let ask = |key: &str, title: &str| AcpEvent::PermissionRequested {
        request_key: key.to_owned(),
        title: title.to_owned(),
        choices: choices.clone(),
    };
    // Two questions in one batch, one repeated: neither is lost, none doubled.
    app.handle_agent_events(vec![
        ask("1", "Read a file"),
        ask("2", "Run a shell command"),
        ask("1", "Read a file"),
    ]);
    let waiting = app
        .assistant
        .agent
        .session
        .as_ref()
        .map_or(0, |s| s.permissions.len());
    assert_eq!(waiting, 2);

    app.answer_agent_permission(true);
    app.answer_agent_permission(false);
    app.answer_agent_permission(true); // nothing left to answer
    let answers: Vec<_> = app
        .drain_platform_requests()
        .into_iter()
        .filter_map(|r| match r {
            PlatformRequest::AssistantAgentPermission {
                request_key,
                option_id,
            } => Some((request_key, option_id)),
            _ => None,
        })
        .collect();
    assert_eq!(
        answers,
        vec![
            ("1".to_owned(), Some("yes".to_owned())),
            ("2".to_owned(), Some("no".to_owned())),
        ]
    );

    // A question still open when the turn ends is dropped with it.
    app.handle_agent_events(vec![
        ask("3", "Write a file"),
        AcpEvent::TurnEnded {
            stop_reason: "cancelled".to_owned(),
        },
    ]);
    let waiting = app
        .assistant
        .agent
        .session
        .as_ref()
        .map_or(1, |s| s.permissions.len());
    assert_eq!(waiting, 0);
    Ok(())
}

#[test]
fn the_panel_draws_the_conversation_and_the_start_button() -> TestResult {
    let mut app = app_with_found_assistant()?;
    app.toggle_assistant_panel();
    let ctx = egui::Context::default();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(1280.0, 800.0))),
        ..RawInput::default()
    };
    let _ = ctx.run(input.clone(), |ctx| app.ui(ctx));
    assert!(app.assistant.agent.session.is_none());

    assert!(app.start_coding_assistant("helper"));
    app.handle_agent_events(vec![
        AcpEvent::SessionReady,
        AcpEvent::Stopped("The assistant stopped (exit status: 1)".to_owned()),
    ]);
    let _ = ctx.run(input, |ctx| app.ui(ctx));
    let session = app.assistant.agent.session.as_ref().ok_or("no session")?;
    assert!(session.ended.is_some());
    assert!(app.send_agent_prompt().is_err());
    Ok(())
}

#[test]
fn offered_models_fill_the_provider_and_a_pick_waits_for_the_session() -> TestResult {
    let offered = |current: &str| AcpEvent::ModelsOffered {
        current: Some(current.to_owned()),
        models: ["big", "fast"]
            .iter()
            .map(|id| AgentModel {
                id: (*id).to_owned(),
                name: id.to_uppercase(),
            })
            .collect(),
    };
    let saved = |app: &FerroSchemUi| {
        app.assistant
            .settings
            .provider("assistant.helper")
            .map(|p| (p.models.clone(), p.model.clone()))
            .unwrap_or_default()
    };
    let set_models = |requests: Vec<PlatformRequest>| -> Vec<String> {
        requests
            .into_iter()
            .filter_map(|r| match r {
                PlatformRequest::AssistantAgentSetModel { model_id } => Some(model_id),
                _ => None,
            })
            .collect()
    };
    let mut app = app_with_found_assistant()?;
    assert!(app.select_ai_provider("assistant.helper"));
    app.drain_platform_requests();

    // Picked while the session is still opening: kept, and passed on so the
    // host applies it once the session is open.
    assert!(app.select_agent_model("fast"));
    assert_eq!(set_models(app.drain_platform_requests()), ["fast"]);
    app.handle_agent_events(vec![AcpEvent::SessionReady, offered("big")]);
    assert_eq!(
        saved(&app),
        (vec!["big".to_owned(), "fast".to_owned()], "big".to_owned())
    );
    app.handle_agent_events(vec![offered("fast")]);
    assert_eq!(saved(&app).1, "fast");

    // With the session open, a pick is only asked for; the saved model
    // changes once the assistant says it switched.
    assert!(app.select_agent_model("big"));
    assert_eq!(set_models(app.drain_platform_requests()), ["big"]);
    assert_eq!(saved(&app).1, "fast");

    // The next start asks for the saved model again.
    app.end_coding_assistant();
    assert!(app.start_coding_assistant("helper"));
    assert_eq!(set_models(app.drain_platform_requests()), ["fast"]);
    Ok(())
}
