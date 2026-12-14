// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for running a coding assistant process, against a fake assistant
//! written as a shell script that answers with fixed protocol lines. The fake
//! offers two models; the model picked before its session opens is asked
//! for before the prompt.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ferroschem_assistant::acp::{AcpEvent, AgentMcpServer};

use super::AgentProcess;

const FAKE_AGENT: &str = r#"read line
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
read line
echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1","configOptions":[{"id":"model","category":"model","type":"select","currentValue":"a","options":[{"value":"a","name":"A"},{"value":"b","name":"B"}]}]}}'
read line
case "$line" in *set_config_option*'"value":"b"'*) ;; *) echo "expected a model switch: $line" >&2; exit 1;; esac
echo '{"jsonrpc":"2.0","id":3,"result":{"configOptions":[{"id":"model","category":"model","type":"select","currentValue":"b","options":[{"value":"a","name":"A"},{"value":"b","name":"B"}]}]}}'
read line
echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hello from the fake"}}}}'
echo '{"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}}'
echo 'fake is done' >&2
"#;

#[cfg(unix)]
#[test]
fn a_fake_assistant_switches_model_answers_a_prompt_and_its_end_is_reported()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("ferroschem-agent-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let script = dir.join("fake-agent.sh");
    std::fs::write(&script, FAKE_AGENT)?;

    let tool_server = AgentMcpServer {
        name: "ferroschem".to_owned(),
        command: "/bin/true".to_owned(),
        args: Vec::new(),
    };
    let mut agent = AgentProcess::launch(
        Path::new("/bin/sh"),
        &[script.display().to_string()],
        &dir,
        tool_server,
        Arc::new(|| {}),
    )?;
    agent.set_model("b")?;
    agent.prompt("say hello")?;

    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && !events.iter().any(|e| matches!(e, AcpEvent::Stopped(_))) {
        events.extend(agent.pump());
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&dir);

    assert!(events.contains(&AcpEvent::SessionReady));
    let currents: Vec<Option<&str>> = events
        .iter()
        .filter_map(|e| match e {
            AcpEvent::ModelsOffered { current, .. } => Some(current.as_deref()),
            _ => None,
        })
        .collect();
    assert_eq!(currents, [Some("a"), Some("b")]);
    assert!(events.contains(&AcpEvent::AgentText("hello from the fake".to_owned())));
    assert!(events.contains(&AcpEvent::TurnEnded {
        stop_reason: "end_turn".to_owned()
    }));
    let Some(AcpEvent::Stopped(why)) = events.last() else {
        return Err("no stop reported".into());
    };
    assert!(why.contains("fake is done"), "{why}");
    Ok(())
}
