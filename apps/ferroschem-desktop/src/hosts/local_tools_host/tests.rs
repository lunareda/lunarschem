// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for the desktop look-up of local AI tools, against a fake runner on a loopback port.

use std::io::Write;
use std::net::TcpListener;

use ferroschem_assistant::local::{LocalCatalog, RunnerStatus};
use ferroschem_assistant::{AiSettings, SecretString};

#[cfg(unix)]
use super::expand_path;
use super::{RunnerKeys, detect_with};

/// A one-shot fake runner on a free loopback port that answers one request.
fn fake_runner(body: &'static str) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0_u8; 1024];
            let _ = std::io::Read::read(&mut stream, &mut buf);
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    Ok(port)
}

#[test]
fn finds_a_running_fake_runner_and_skips_a_silent_port() -> Result<(), Box<dyn std::error::Error>> {
    let port = fake_runner(r#"{"data":[{"id":"tiny"}]}"#)?;
    // A port that was free a moment ago: nothing listens there.
    let silent = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())?;
    let list = format!(
        "[[runner]]\nid = \"up\"\nname = \"Up\"\nport = {port}\napi_base = \"/v1\"\nmodels_path = \"/v1/models\"\nprograms = []\n\n\
         [[runner]]\nid = \"down\"\nname = \"Down\"\nport = {silent}\napi_base = \"/v1\"\nmodels_path = \"/v1/models\"\nprograms = []\n"
    );
    let catalog = LocalCatalog::parse(&list)?;
    let found = detect_with(&catalog, "linux", &RunnerKeys::new());
    let status = |id: &str| {
        found
            .runners
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.status.clone())
    };
    assert_eq!(status("up"), Some(RunnerStatus::Ready));
    assert_eq!(status("down"), Some(RunnerStatus::NotFound));
    Ok(())
}

#[cfg(unix)]
#[test]
fn expands_home_and_variables_and_refuses_missing_parts() -> Result<(), Box<dyn std::error::Error>>
{
    let home = std::env::var("HOME")?;
    assert_eq!(
        expand_path("~/x/y"),
        Some(std::path::PathBuf::from(format!("{home}/x/y")))
    );
    assert_eq!(
        expand_path("{HOME}/z"),
        Some(std::path::PathBuf::from(format!("{home}/z")))
    );
    assert_eq!(expand_path("{FERROSCHEM_SURELY_UNSET_VAR}/z"), None);
    assert_eq!(expand_path("relative/path"), None);
    Ok(())
}

/// A fake runner that wants `Bearer <key>`: it answers 401 without it and the
/// model list with it. Serves `requests` connections, then stops.
fn keyed_runner(key: &'static str, body: &'static str, requests: usize) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for _ in 0..requests {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buf = [0_u8; 4096];
            let n = std::io::Read::read(&mut stream, &mut buf).unwrap_or(0);
            let head = String::from_utf8_lossy(buf.get(..n).unwrap_or_default()).to_lowercase();
            let ok = head.contains(&format!("authorization: bearer {}", key.to_lowercase()));
            let (status, text) = if ok {
                ("200 OK", body)
            } else {
                ("401 Unauthorized", r#"{"detail":"key needed"}"#)
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                text.len()
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    Ok(port)
}

fn temp_dir(tag: &str) -> std::io::Result<std::path::PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("ferroschem_local_tools_{tag}_{nanos}"));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// A runner that asks for a key and keeps its models in folders, with its
/// settings file at `dir/settings.json` naming `port` and `dir/models`.
fn runner_with_files(dir: &std::path::Path, port: u16, fake_key: &str) -> std::io::Result<String> {
    let models = dir.join("models");
    std::fs::create_dir_all(models.join("some-publisher").join("Qwen3-8B-4bit"))?;
    std::fs::create_dir_all(models.join("tiny-model"))?;
    std::fs::create_dir_all(models.join("not-a-model"))?;
    std::fs::write(
        models.join("some-publisher/Qwen3-8B-4bit/config.json"),
        r#"{"model_type":"qwen3","max_position_embeddings":40960}"#,
    )?;
    std::fs::write(
        models.join("tiny-model/config.json"),
        r#"{"text_config":{"max_position_embeddings":4096}}"#,
    )?;
    let settings = format!(
        r#"{{"version":"1.0","server":{{"host":"127.0.0.1","port":{port}}},
            "model":{{"model_dirs":["{}"]}},
            "auth":{{"api_key":"{fake_key}","secret_key":"{fake_key}"}}}}"#,
        models.display().to_string().replace('\\', "/")
    );
    std::fs::write(dir.join("settings.json"), settings)?;
    Ok(format!(
        "[[runner]]\nid = \"keyed\"\nname = \"Keyed\"\nport = 1\napi_base = \"/v1\"\n\
         models_path = \"/v1/models\"\nprograms = []\nsettings_file = \"{}\"\n",
        dir.join("settings.json")
            .display()
            .to_string()
            .replace('\\', "/")
    ))
}

#[test]
fn a_runner_that_needs_a_key_lists_its_folders_then_its_server_with_the_saved_key()
-> Result<(), Box<dyn std::error::Error>> {
    const FAKE_KEY: &str = "sk-FAKE-canary-9f3b2e7d";
    let port = keyed_runner(
        "user-saved-key",
        r#"{"object":"list","data":[{"id":"Qwen3-8B-4bit","max_model_len":32768}]}"#,
        3,
    )?;
    let dir = temp_dir("keyed")?;
    let catalog = LocalCatalog::parse(&runner_with_files(&dir, port, FAKE_KEY)?)?;

    // No key saved: the server says 401, the models come from the folders.
    let found = detect_with(&catalog, "linux", &RunnerKeys::new());
    let runner = found.runners.first().ok_or("no runner")?;
    assert_eq!(runner.status, RunnerStatus::NeedsKey);
    assert_eq!(
        runner.endpoint,
        format!("http://127.0.0.1:{port}/v1/chat/completions")
    );
    let names: Vec<&str> = runner.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(names, ["Qwen3-8B-4bit", "tiny-model"]);
    assert_eq!(runner.models[0].limits.context_window, Some(40960));
    assert_eq!(runner.models[1].limits.context_window, Some(4096));

    // The runner's own key never leaves its file: not in the result, its debug
    // text, the saved settings, or anything shown.
    let mut settings = AiSettings::default();
    settings.merge_detection(&found);
    let shown = format!("{found:?}{settings:?}{}", serde_json::to_string(&settings)?);
    assert!(!shown.contains(FAKE_KEY));
    assert!(!shown.contains("canary"));
    let provider = settings.provider("runner.keyed").ok_or("no provider")?;
    assert_eq!(provider.models, ["Qwen3-8B-4bit", "tiny-model"]);

    // With the key the user saved in FerroSchem, the server lists its models.
    let mut keys = RunnerKeys::new();
    keys.insert("keyed".to_owned(), SecretString::new("user-saved-key"));
    let found = detect_with(&catalog, "linux", &keys);
    let runner = found.runners.first().ok_or("no runner")?;
    assert_eq!(runner.status, RunnerStatus::Ready);
    assert_eq!(runner.models.len(), 1);
    assert_eq!(runner.models[0].limits.context_window, Some(32768));
    assert!(!format!("{found:?}").contains("user-saved-key"));
    settings.merge_detection(&found);
    let provider = settings.provider("runner.keyed").ok_or("no provider")?;
    assert!(provider.show_in_chat);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
