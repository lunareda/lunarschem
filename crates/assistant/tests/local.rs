// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_assistant::local`: the tool list file and turning
//! probe answers into what the settings panel shows. Made-up tool names are
//! used here so the tests do not depend on the real list.

use std::collections::BTreeMap;

use ferroschem_assistant::AssistantConfig;
use ferroschem_assistant::local::{
    ANY_OS, AssistantFound, FoundPaths, LOCAL_RUNNER_KEY_SLOT, LocalCatalog,
    MAIN_PROGRAM_KEY_SUFFIX, ProbeAnswer, RunnerStatus, parse_model_list,
};

const DEMO: &str = r#"
[[runner]]
id = "demo"
name = "Demo Runner"
port = 4100
api_base = "/v1"
models_path = "/v1/models"
programs = ["demo-serve"]
online_model_suffixes = ["-cloud"]

[[runner]]
id = "mac-only"
name = "Mac Runner"
port = 4200
api_base = "/api/v1"
models_path = "/api/v1/models"
programs = []
platforms = ["macos"]

[[assistant]]
id = "helper"
name = "Helper"
program = "helper-acp"
args = ["acp"]
runs = "either"
main_program = "helper"
install_hint = "install the helper adapter"
"#;

fn answered(status: u16, body: &str) -> ProbeAnswer {
    ProbeAnswer::Answered {
        status,
        body: body.to_owned(),
    }
}

#[test]
fn builtin_list_parses_and_only_plans_loopback() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = LocalCatalog::builtin()?;
    assert!(!catalog.runners.is_empty() && !catalog.assistants.is_empty());
    for probe in catalog.runner_probes(ANY_OS) {
        assert!(probe.url.starts_with("http://127.0.0.1:"), "{}", probe.url);
    }
    for runner in &catalog.runners {
        assert!(runner.chat_url().starts_with("http://127.0.0.1:"));
    }
    Ok(())
}

#[test]
fn list_with_unsafe_or_duplicate_entries_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    let doubled = DEMO.replace("id = \"mac-only\"", "id = \"demo\"");
    assert!(LocalCatalog::parse(&doubled).is_err());
    let off_host = DEMO.replace("models_path = \"/v1/models\"", "models_path = \"@evil/v1\"");
    assert!(LocalCatalog::parse(&off_host).is_err());
    assert!(LocalCatalog::parse(&DEMO.replace("port = 4100", "port = 0")).is_err());
    Ok(())
}

#[test]
fn answers_become_runner_states_and_a_keyless_config() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = LocalCatalog::parse(DEMO)?;
    // Off macOS the Mac-only runner is neither probed nor shown.
    assert_eq!(catalog.runner_probes("linux").len(), 1);
    assert_eq!(catalog.runner_probes("macos").len(), 2);

    let answers = BTreeMap::from([(
        "demo".to_owned(),
        answered(200, r#"{"data":[{"id":"small:3b"},{"id":"big-cloud"}]}"#),
    )]);
    let found = FoundPaths::new();
    let result = catalog.assemble("linux", &answers, &found);
    assert_eq!(result.runners.len(), 1);
    let demo = &result.runners[0];
    assert_eq!(demo.status, RunnerStatus::Ready);
    assert_eq!(demo.endpoint, "http://127.0.0.1:4100/v1/chat/completions");
    assert!(!demo.models[0].online && demo.models[1].online);

    let base = AssistantConfig {
        api_key_slot: "online.key".to_owned(),
        max_tool_rounds: 3,
        ..AssistantConfig::default()
    };
    let cfg = demo.config_for("small:3b", &base);
    assert_eq!(cfg.endpoint_url, demo.endpoint);
    assert_eq!(cfg.model, "small:3b");
    assert_eq!(cfg.api_key_slot, LOCAL_RUNNER_KEY_SLOT);
    assert_eq!(cfg.max_tool_rounds, 3);
    Ok(())
}

#[test]
fn status_follows_http_answer_and_install() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = LocalCatalog::parse(DEMO)?;
    let status_for = |answer: Option<ProbeAnswer>, installed: bool| {
        let answers: BTreeMap<_, _> = answer.into_iter().map(|a| ("demo".to_owned(), a)).collect();
        let mut found = FoundPaths::new();
        if installed {
            found.insert("demo".to_owned(), "/usr/bin/demo-serve".to_owned());
        }
        catalog.assemble("linux", &answers, &found).runners[0]
            .status
            .clone()
    };
    assert_eq!(
        status_for(Some(answered(401, "")), false),
        RunnerStatus::NeedsKey
    );
    assert_eq!(
        status_for(Some(answered(200, r#"{"data":[]}"#)), false),
        RunnerStatus::NoModels
    );
    assert_eq!(
        status_for(Some(answered(200, "<html>")), true),
        RunnerStatus::Unrecognized
    );
    // A shared port answered by someone else's server is not this runner.
    assert_eq!(
        status_for(Some(answered(404, "")), false),
        RunnerStatus::NotFound
    );
    assert_eq!(
        status_for(Some(ProbeAnswer::NoAnswer), true),
        RunnerStatus::NotRunning
    );
    assert_eq!(status_for(None, false), RunnerStatus::NotFound);
    Ok(())
}

#[test]
fn assistant_needs_its_adapter_and_model_lists_are_bounded()
-> Result<(), Box<dyn std::error::Error>> {
    let catalog = LocalCatalog::parse(DEMO)?;
    let mut found = FoundPaths::new();
    found.insert(
        format!("helper{MAIN_PROGRAM_KEY_SUFFIX}"),
        "/usr/bin/helper".to_owned(),
    );
    let only_main = catalog.assemble("linux", &BTreeMap::new(), &found);
    assert_eq!(
        only_main.assistants[0].found,
        AssistantFound::NeedsAdapter {
            install_hint: "install the helper adapter".to_owned()
        }
    );
    found.insert("helper".to_owned(), "/usr/bin/helper-acp".to_owned());
    let ready = catalog.assemble("linux", &BTreeMap::new(), &found);
    assert!(matches!(
        ready.assistants[0].found,
        AssistantFound::Ready { .. }
    ));

    // The other list shape, an id with a control character, and a flood of entries.
    let shaped = parse_model_list(r#"{"models":[{"name":"a"},{"name":"bad\u0007"}]}"#);
    assert_eq!(shaped, Some(vec!["a".to_owned()]));
    let flood = format!(r#"{{"data":[{}]}}"#, vec![r#"{"id":"m"}"#; 1000].join(","));
    assert_eq!(parse_model_list(&flood).map(|ids| ids.len()), Some(256));
    assert_eq!(parse_model_list("not json"), None);
    Ok(())
}

#[test]
fn model_lists_carry_limits_and_runners_fill_gaps_from_details_and_folders()
-> Result<(), Box<dyn std::error::Error>> {
    use ferroschem_assistant::ModelLimits;
    use ferroschem_assistant::local::{FolderModels, parse_model_entries};

    // The limit fields runners use, and embedding models left out.
    let entries = parse_model_entries(
        r#"{"data":[
            {"id":"a","max_model_len":32768},
            {"id":"b","meta":{"n_ctx_train":8192},"max_output_tokens":1024},
            {"id":"c","type":"embeddings","max_context_length":512},
            {"id":"d","context_length":99999999999}
        ]}"#,
    )
    .ok_or("not a model list")?;
    let got: Vec<(&str, Option<u32>, Option<u32>)> = entries
        .iter()
        .map(|(id, l)| (id.as_str(), l.context_window, l.max_output))
        .collect();
    assert_eq!(
        got,
        [
            ("a", Some(32768), None),
            ("b", Some(8192), Some(1024)),
            ("d", None, None)
        ]
    );

    // Details path and model folders fill in what the list left out, and a
    // runner whose settings name another port is probed and reached there.
    let catalog = LocalCatalog::parse(&format!(
        "{DEMO}\n[[runner]]\nid = \"deep\"\nname = \"Deep\"\nport = 4300\napi_base = \"/v1\"\n\
         models_path = \"/v1/models\"\ndetails_path = \"/v0/models\"\nmodel_dirs = [\"~/m\"]\n"
    ))?;
    let mut folders = BTreeMap::new();
    folders.insert(
        "deep".to_owned(),
        FolderModels {
            port: Some(4321),
            models: vec![(
                "big".to_owned(),
                ModelLimits {
                    context_window: Some(65536),
                    max_output: None,
                },
            )],
        },
    );
    let probes = catalog.runner_probes_at("linux", &folders);
    let urls: Vec<&str> = probes.iter().map(|p| p.url.as_str()).collect();
    assert!(urls.contains(&"http://127.0.0.1:4321/v1/models"));
    assert!(urls.contains(&"http://127.0.0.1:4321/v0/models"));

    let mut answers = BTreeMap::new();
    answers.insert(
        "deep".to_owned(),
        answered(200, r#"{"data":[{"id":"pub/big"},{"id":"small"}]}"#),
    );
    answers.insert(
        "deep#details".to_owned(),
        answered(
            200,
            r#"{"data":[{"id":"small","loaded_context_length":4096}]}"#,
        ),
    );
    let result = catalog.assemble_with("linux", &answers, &FoundPaths::new(), &folders);
    let deep = result
        .runners
        .iter()
        .find(|r| r.id == "deep")
        .ok_or("no runner")?;
    assert_eq!(deep.endpoint, "http://127.0.0.1:4321/v1/chat/completions");
    let limits: Vec<Option<u32>> = deep
        .models
        .iter()
        .map(|m| m.limits.context_window)
        .collect();
    assert_eq!(limits, [Some(65536), Some(4096)]);

    // Asking for a key: the folder models are listed, still marked as needing it.
    answers.insert("deep".to_owned(), answered(401, "{}"));
    let result = catalog.assemble_with("linux", &answers, &FoundPaths::new(), &folders);
    let deep = result
        .runners
        .iter()
        .find(|r| r.id == "deep")
        .ok_or("no runner")?;
    assert_eq!(deep.status, RunnerStatus::NeedsKey);
    assert_eq!(deep.models.first().map(|m| m.id.as_str()), Some("big"));
    Ok(())
}

#[test]
fn a_runner_settings_file_gives_only_its_port_and_folders() {
    use ferroschem_assistant::local::parse_runner_settings;

    const FAKE_KEY: &str = "sk-FAKE-canary-0451";
    let text = format!(
        r#"{{"server":{{"port":8123,"api_key":"{FAKE_KEY}"}},
            "model":{{"model_dirs":["~/models","/Volumes/ext/models"]}},
            "auth":{{"api_key":"{FAKE_KEY}"}},
            "huggingface":{{"token":"{FAKE_KEY}"}}}}"#
    );
    let settings = parse_runner_settings(&text);
    let kept = format!("{settings:?}");
    assert!(!kept.contains(FAKE_KEY), "{kept}");
    let settings = settings.unwrap_or_default();
    assert_eq!(settings.port, Some(8123));
    assert_eq!(settings.model_dirs, ["~/models", "/Volumes/ext/models"]);

    // A broken file gives nothing at all, never a message quoting it.
    let broken = format!(r#"{{"auth":{{"api_key":"{FAKE_KEY}"#);
    assert_eq!(parse_runner_settings(&broken), None);
    // The old single-folder key still works.
    let old = parse_runner_settings(r#"{"model":{"model_dir":"/m"}}"#).unwrap_or_default();
    assert_eq!(old.model_dirs, ["/m"]);
}
