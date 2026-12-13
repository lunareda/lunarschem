// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_assistant::config` through the public API.

use ferroschem_assistant::AssistantError;
use ferroschem_assistant::config::{AssistantConfig, MAX_TOOL_ROUNDS};

#[test]
fn validates_endpoint_model_and_bounds() {
    let mut cfg = AssistantConfig::default();
    // Default has empty model until the user picks one (no bundled model!).
    assert!(matches!(
        cfg.validate(),
        Err(AssistantError::InvalidConfig(_))
    ));

    cfg.model = "qwen2.5-coder:7b".to_owned();
    assert!(cfg.validate().is_ok());

    cfg.endpoint_url = "file:///etc/passwd".to_owned();
    assert!(matches!(
        cfg.validate(),
        Err(AssistantError::InvalidConfig(_))
    ));

    cfg.endpoint_url = "https://api.example.com/v1/chat/completions".to_owned();
    cfg.max_tool_rounds = MAX_TOOL_ROUNDS + 1;
    assert!(matches!(
        cfg.validate(),
        Err(AssistantError::InvalidConfig(_))
    ));

    cfg.max_tool_rounds = 4;
    cfg.max_tokens = 0;
    assert!(matches!(
        cfg.validate(),
        Err(AssistantError::InvalidConfig(_))
    ));
}
