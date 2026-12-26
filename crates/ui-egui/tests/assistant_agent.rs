// SPDX-License-Identifier: GPL-3.0-or-later
//! Talking to a coding assistant found on this computer: the panel only sends
//! requests to the host and shows what comes back. Tool names here are made
//! up; the real list lives in the assistant crate's data file.

use egui::{Pos2, RawInput, Rect};
use lunarschem_assistant::acp::{
    AcpEvent, AgentModel, FormField, FormFieldKind, FormOption, FormReply, FormValue,
    PermissionChoice,
};
use lunarschem_assistant::local::{AssistantFound, AssistantState, LocalDetection, Runs};
use lunarschem_ui_egui::assistant::agent::AgentLine;
use lunarschem_ui_egui::{LunarSchemUi, PlatformRequest};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A window with AI features on, a host that can run assistants, and one
/// found assistant called `helper`.
fn app_with_found_assistant() -> Result<LunarSchemUi, Box<dyn std::error::Error>> {
    let mut app = LunarSchemUi::new();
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

/// New chat with an assistant open must not keep talking to the old session,
/// which remembers the old conversation, nor keep the old schematic's folder.
#[test]
fn new_chat_starts_a_fresh_assistant_session_in_the_current_folder() -> TestResult {
    let mut app = app_with_found_assistant()?;
    app.source_path = Some("/work/ldo/top.lsch".to_owned());
    assert!(app.start_coding_assistant("helper"));
    app.handle_agent_events(vec![
        AcpEvent::SessionReady,
        AcpEvent::AgentText("An LDO regulator.".to_owned()),
    ]);
    app.drain_platform_requests();

    // The workspace is closed and an untitled schematic is open now.
    app.source_path = None;
    app.clear_assistant_chat();
    let requests = app.drain_platform_requests();
    let stop = requests
        .iter()
        .position(|r| matches!(r, PlatformRequest::AssistantAgentStop));
    let start = requests.iter().position(|r| {
        matches!(
            r,
            PlatformRequest::AssistantAgentStart { assistant_id, working_dir }
                if assistant_id == "helper" && working_dir.is_none()
        )
    });
    assert!(matches!((stop, start), (Some(s), Some(t)) if s < t));
    let session = app.assistant.agent.session.as_ref().ok_or("no session")?;
    assert!(!session.ready);
    assert!(
        !session
            .transcript
            .iter()
            .any(|l| matches!(l, AgentLine::Agent(_)))
    );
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
    // The first prompt tells the assistant which schematic is open, so "this
    // circuit" leads it to the LunarSchem tools; the conversation shows only
    // what the user typed.
    let sent = |app: &mut LunarSchemUi| -> Vec<String> {
        app.drain_platform_requests()
            .into_iter()
            .filter_map(|r| match r {
                PlatformRequest::AssistantAgentPrompt { text } => Some(text),
                _ => None,
            })
            .collect()
    };
    let first = sent(&mut app);
    assert!(matches!(
        first.as_slice(),
        [text] if text.starts_with("[LunarSchem]")
            && text.contains("`lunarschem` tools")
            && text.ends_with("\n\nLabel the output net")
    ));

    app.handle_agent_events(vec![
        AcpEvent::AgentText("Adding ".to_owned()),
        AcpEvent::AgentText("a label.".to_owned()),
        AcpEvent::ToolCall {
            id: "t1".to_owned(),
            title: "lunarschem edit".to_owned(),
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
            .contains(&AgentLine::You("Label the output net".to_owned()))
    );
    assert!(
        session
            .transcript
            .contains(&AgentLine::Agent("Adding a label.".to_owned()))
    );
    assert!(session.transcript.iter().any(|l| matches!(
        l,
        AgentLine::Tool { id, status, .. } if id == "t1" && status == "completed"
    )));

    // The same schematic is not described again.
    app.assistant.prompt_draft = "Now check it".to_owned();
    app.send_agent_prompt()?;
    assert_eq!(sent(&mut app), ["Now check it"]);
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

/// A question with choices waits under the conversation; a required pick
/// must be made before the answer goes to the host, and Skip declines.
#[test]
fn form_questions_are_answered_or_skipped_one_at_a_time() -> TestResult {
    let mut app = app_with_found_assistant()?;
    assert!(app.start_coding_assistant("helper"));
    app.handle_agent_events(vec![AcpEvent::SessionReady]);
    app.drain_platform_requests();
    let field = FormField {
        key: "q0".to_owned(),
        title: "Analysis".to_owned(),
        description: String::new(),
        required: true,
        kind: FormFieldKind::Choice {
            options: vec![
                FormOption {
                    value: "ac".to_owned(),
                    label: "AC sweep".to_owned(),
                    description: String::new(),
                },
                FormOption {
                    value: "tran".to_owned(),
                    label: "Transient".to_owned(),
                    description: String::new(),
                },
            ],
            multiple: false,
        },
    };
    let ask = |key: &str| AcpEvent::FormRequested {
        request_key: key.to_owned(),
        message: "Which analysis?".to_owned(),
        fields: vec![field.clone()],
    };
    app.handle_agent_events(vec![ask("f1"), ask("f2"), ask("f1")]);
    let session = app.assistant.agent.session.as_ref().ok_or("no session")?;
    assert_eq!(session.forms.len(), 2, "the same question is kept once");

    // Nothing picked yet: refused, and the question stays.
    assert!(app.answer_agent_form(true).is_err());
    assert!(app.drain_platform_requests().is_empty());
    let session = app.assistant.agent.session.as_mut().ok_or("no session")?;
    let form = session.forms.front_mut().ok_or("no form")?;
    form.drafts[0].picked = vec!["ac".to_owned()];
    app.answer_agent_form(true)?;
    app.answer_agent_form(false)?;
    let requests = app.drain_platform_requests();
    let replies: Vec<(&str, &FormReply)> = requests
        .iter()
        .filter_map(|r| match r {
            PlatformRequest::AssistantAgentFormAnswer { request_key, reply } => {
                Some((request_key.as_str(), reply))
            }
            _ => None,
        })
        .collect();
    let picked = FormReply::Accept(vec![(
        "q0".to_owned(),
        FormValue::Picked(vec!["ac".to_owned()]),
    )]);
    assert_eq!(replies, [("f1", &picked), ("f2", &FormReply::Decline)]);
    let session = app.assistant.agent.session.as_ref().ok_or("no session")?;
    assert!(session.forms.is_empty());
    assert!(
        session
            .transcript
            .iter()
            .any(|l| matches!(l, AgentLine::Note(n) if n.contains("AC sweep")))
    );

    // A turn that ends drops a question left open.
    app.handle_agent_events(vec![
        ask("f3"),
        AcpEvent::TurnEnded {
            stop_reason: "end_turn".to_owned(),
        },
    ]);
    let session = app.assistant.agent.session.as_ref().ok_or("no session")?;
    assert!(session.forms.is_empty());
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
    // A question waiting for an answer is drawn with its controls.
    app.handle_agent_events(vec![
        AcpEvent::SessionReady,
        AcpEvent::FormRequested {
            request_key: "f1".to_owned(),
            message: "Which analysis?".to_owned(),
            fields: vec![FormField {
                key: "q0".to_owned(),
                title: "Analysis".to_owned(),
                description: String::new(),
                required: false,
                kind: FormFieldKind::Text,
            }],
        },
    ]);
    let _ = ctx.run(input.clone(), |ctx| app.ui(ctx));
    assert!(
        app.last_layout
            .registered_controls
            .contains("ai.agent.form.send")
    );

    app.handle_agent_events(vec![AcpEvent::Stopped(
        "The assistant stopped (exit status: 1)".to_owned(),
    )]);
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
    let saved = |app: &LunarSchemUi| {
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

/// A coding assistant picked in an earlier launch is shown as picked but does not
/// run. Its first message starts it; before, it went to an endpoint without a model.
#[test]
fn the_first_message_starts_the_assistant_picked_in_an_earlier_launch() -> TestResult {
    let mut settings = app_with_found_assistant()?.assistant.settings;
    let mut app = LunarSchemUi::new();
    app.set_show_ai_features(true);
    app.assistant.agent.supported = true;
    settings.active = Some("assistant.opencode".to_owned());
    for provider in &mut settings.providers {
        if provider.id == "assistant.helper" {
            provider.id = "assistant.opencode".to_owned();
            provider.kind = lunarschem_assistant::AiProviderKind::CodingAssistant {
                assistant_id: "opencode".to_owned(),
            };
        }
    }
    app.set_ai_settings(settings);
    app.drain_platform_requests();

    app.send_starter_prompt("Explain this circuit");
    assert_eq!(app.assistant.last_error, None);
    let sent: Vec<_> = app
        .drain_platform_requests()
        .into_iter()
        .filter_map(|r| match r {
            PlatformRequest::AssistantAgentStart { assistant_id, .. } => Some(assistant_id),
            PlatformRequest::AssistantAgentPrompt { text } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], "opencode");
    assert!(sent[1].ends_with("Explain this circuit"));

    // When the start fails, what was sent behind it fails too. The first reason stays.
    app.handle_agent_events(vec![
        AcpEvent::Stopped("not installed".to_owned()),
        AcpEvent::Stopped("not running".to_owned()),
    ]);
    let session = app.assistant.agent.session.as_ref().ok_or("no session")?;
    assert_eq!(session.ended.as_deref(), Some("not installed"));
    Ok(())
}
