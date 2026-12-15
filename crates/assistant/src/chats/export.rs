// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading saved chats for people: search, the age rule, dates and Markdown.

use std::fmt::Write as _;

use super::{AgentEntry, ChatKind, ChatSummary, SavedChat};
use crate::protocol::Role;

/// Longest tool argument or result shown in an export, in characters.
const MAX_EXPORT_DETAIL_CHARS: usize = 2_000;
const SECS_PER_DAY: u64 = 86_400;

/// True when a chat was last updated more than `days` days before `now`
/// (Unix seconds). A clock that reads zero (not known) expires nothing.
#[must_use]
pub fn is_expired(chat: &ChatSummary, now: u64, days: u32) -> bool {
    now > 0 && days > 0 && chat.updated.saturating_add(u64::from(days) * SECS_PER_DAY) < now
}

/// True when the chat's title or any of its text contains `needle`, which is
/// already lower case.
#[must_use]
pub fn chat_contains(chat: &SavedChat, needle: &str) -> bool {
    chat.summary
        .as_ref()
        .is_some_and(|s| s.title.to_lowercase().contains(needle))
        || chat.texts().any(|t| t.to_lowercase().contains(needle))
}

/// `YYYY-MM-DD HH:MM` in UTC for Unix seconds.
#[must_use]
pub fn format_utc(secs: u64) -> String {
    let days = secs / SECS_PER_DAY;
    let rest = secs % SECS_PER_DAY;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rest / 3600,
        (rest % 3600) / 60
    )
}

/// Year, month and day of a count of days since 1970-01-01 (proleptic
/// Gregorian calendar).
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    // Shifted so the year starts in March and leap days fall at its end.
    let z = days.saturating_add(719_468);
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// A file name for the exported chat.
#[must_use]
pub fn export_file_name(summary: &ChatSummary) -> String {
    let mut name: String = summary
        .title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if name.is_empty() {
        name = "chat".to_owned();
    }
    let short: String = name.chars().take(48).collect();
    format!("{short}.md")
}

/// The chat as Markdown, for reading or sharing.
#[must_use]
pub fn chat_to_markdown(chat: &SavedChat) -> String {
    let mut out = String::new();
    if let Some(s) = &chat.summary {
        let _ = writeln!(out, "# {}\n", s.title);
        let who = match &s.kind {
            ChatKind::BuiltIn if s.model.is_empty() => s.provider_name.clone(),
            ChatKind::BuiltIn if s.provider_name.is_empty() => s.model.clone(),
            ChatKind::BuiltIn => format!("{}, {}", s.provider_name, s.model),
            ChatKind::CodingAssistant { .. } => s.provider_name.clone(),
        };
        let _ = writeln!(out, "- Started: {} UTC", format_utc(s.created));
        let _ = writeln!(out, "- Last message: {} UTC", format_utc(s.updated));
        if !who.trim().is_empty() {
            let _ = writeln!(out, "- With: {who}");
        }
        out.push('\n');
    }
    for message in &chat.messages {
        match message.role {
            Role::User => {
                let _ = writeln!(out, "## You\n\n{}\n", message.text.trim());
            }
            Role::Assistant => {
                if !message.text.trim().is_empty() {
                    let _ = writeln!(out, "## Assistant\n\n{}\n", message.text.trim());
                }
                for call in &message.tool_calls {
                    let args = short(&call.arguments.to_string());
                    let _ = writeln!(out, "- Used `{}` with `{args}`", call.name);
                }
                if !message.tool_calls.is_empty() {
                    out.push('\n');
                }
            }
            Role::Tool => {
                for result in &message.tool_results {
                    let verdict = if result.is_error {
                        "failed"
                    } else {
                        "returned"
                    };
                    let body = short(&result.content.to_string());
                    let _ = writeln!(out, "- `{}` {verdict}: `{body}`", result.name);
                }
                out.push('\n');
            }
        }
    }
    for entry in &chat.agent {
        match entry {
            AgentEntry::You { text } => {
                let _ = writeln!(out, "## You\n\n{}\n", text.trim());
            }
            AgentEntry::Agent { text } => {
                let _ = writeln!(out, "## Assistant\n\n{}\n", text.trim());
            }
            AgentEntry::Tool { title, status } => {
                let _ = writeln!(out, "- {title} ({})\n", status.replace('_', " "));
            }
            AgentEntry::Plan { entries } => {
                out.push_str("Plan:\n\n");
                for e in entries {
                    let _ = writeln!(out, "- {e}");
                }
                out.push('\n');
            }
            AgentEntry::Note { text } => {
                let _ = writeln!(out, "_{}_\n", text.trim());
            }
        }
    }
    out
}

fn short(text: &str) -> String {
    let flat = text.replace('`', "'").replace('\n', " ");
    if flat.chars().count() <= MAX_EXPORT_DETAIL_CHARS {
        return flat;
    }
    let mut cut: String = flat.chars().take(MAX_EXPORT_DETAIL_CHARS).collect();
    cut.push_str("...");
    cut
}
