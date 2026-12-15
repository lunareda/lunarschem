// SPDX-License-Identifier: GPL-3.0-or-later
//! Keeping a request inside the model's context window.
//!
//! A long chat can outgrow what the model can read. Before each request the
//! oldest whole turns are left out of what is sent (the chat itself keeps
//! them), so the system prompt, the tool list, the kept turns and room for the
//! answer all fit. Token counts are estimated at four characters per token,
//! which errs on the long side for English and code.

use crate::config::AssistantConfig;
use crate::protocol::{ChatMessage, Role, ToolDefinition};

/// Characters per token used for the estimate.
const CHARS_PER_TOKEN: usize = 4;
/// Tokens a provider adds around each message.
const PER_MESSAGE_TOKENS: usize = 4;

fn tokens_for_chars(chars: usize) -> usize {
    chars.div_ceil(CHARS_PER_TOKEN)
}

fn message_tokens(message: &ChatMessage) -> usize {
    let calls: usize = message
        .tool_calls
        .iter()
        .map(|c| c.name.len() + c.arguments.to_string().len())
        .sum();
    let results: usize = message
        .tool_results
        .iter()
        .map(|r| r.name.len() + r.content.to_string().len())
        .sum();
    tokens_for_chars(message.text.len() + calls + results) + PER_MESSAGE_TOKENS
}

/// The newest part of `messages` that fits `config.context_window`, starting
/// at a user message so no tool result loses its call. The last user turn is
/// always kept, even when it alone is too long (the provider then says so).
pub(crate) fn fit_history<'a>(
    config: &AssistantConfig,
    messages: &'a [ChatMessage],
    tools: &[ToolDefinition],
) -> &'a [ChatMessage] {
    let Some(context) = config.context_window else {
        return messages;
    };
    let tools_chars = serde_json::to_string(tools).map_or(0, |t| t.len());
    let fixed = tokens_for_chars(config.system_prompt.len() + tools_chars)
        .saturating_add(usize::try_from(config.max_tokens).unwrap_or(usize::MAX));
    let budget = usize::try_from(context)
        .unwrap_or(usize::MAX)
        .saturating_sub(fixed);

    let mut suffix = vec![0_usize; messages.len() + 1];
    for (i, message) in messages.iter().enumerate().rev() {
        suffix[i] = suffix[i + 1].saturating_add(message_tokens(message));
    }
    let is_user = |i: &usize| messages.get(*i).is_some_and(|m| m.role == Role::User);
    let start = (0..messages.len())
        .filter(is_user)
        .find(|&i| suffix[i] <= budget)
        .or_else(|| (0..messages.len()).rev().find(is_user))
        .unwrap_or(0);
    messages.get(start..).unwrap_or(messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oldest_turns_are_left_out_to_fit_and_the_last_turn_stays() {
        let long = "x".repeat(4000); // about 1000 tokens
        let messages = vec![
            ChatMessage::user(long.clone()),
            ChatMessage::assistant(long.clone(), Vec::new()),
            ChatMessage::user(long.clone()),
            ChatMessage::assistant(long.clone(), Vec::new()),
            ChatMessage::user("short question"),
        ];
        let mut config = AssistantConfig {
            system_prompt: String::new(),
            max_tokens: 500,
            ..AssistantConfig::default()
        };
        assert_eq!(fit_history(&config, &messages, &[]).len(), 5);

        config.context_window = Some(2700);
        let kept = fit_history(&config, &messages, &[]);
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[0].role, Role::User);

        config.context_window = Some(100);
        let kept = fit_history(&config, &messages, &[]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text, "short question");
    }
}
