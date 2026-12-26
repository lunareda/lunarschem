// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing of the History view and of a saved coding assistant transcript.

use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use lunarschem_assistant::chats::export::format_utc;
use lunarschem_assistant::chats::{AgentEntry, ChatKind, ChatLoadPurpose, ChatPlace, ChatSummary};

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::assistant::bubbles::{
    BubbleStyle, answer_bubble, footer_button, tool_line, user_bubble,
};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::search_box::SearchBox;
use crate::components::status::{Tone, badge, empty_state, inline_message};
use crate::style::theme::UiTheme;

/// Most chats drawn at once; a search narrows a longer list.
const MAX_DRAWN_CHATS: usize = 200;

/// What a row's buttons asked for.
enum RowAction {
    Open(String),
    Export(String),
    AskDelete(String),
    Delete(String),
    KeepIt,
}

/// The History view, drawn in place of the conversation.
pub(crate) fn show_history(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Saved chats")
                .strong()
                .color(theme.text_primary),
        );
        let place = match ui_state.chat_place() {
            ChatPlace::Project(_) => "kept with this project",
            ChatPlace::UserData => "kept for you on this device",
        };
        ui.label(RichText::new(place).small().color(theme.text_muted));
        let back = ui.button("Back to chat");
        layout.register_rect("ai.history.close", back.rect);
        if back.clicked() {
            ui_state.toggle_chat_history();
        }
    });
    let search = SearchBox::new(&mut ui_state.assistant.history.query)
        .hint("Search titles and messages")
        .show(ui, theme);
    layout.register_rect("ai.history.search", search.rect);
    if search.changed || search.submitted {
        ui_state.request_chat_list();
    }
    if let Some(problem) = ui_state.assistant.history.problem.clone() {
        inline_message(ui, &problem, Tone::Danger, theme);
    }
    ui.add_space(4.0);

    let Some(list) = ui_state.assistant.history.list.clone() else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                RichText::new("Reading saved chats...")
                    .small()
                    .color(theme.text_muted),
            );
        });
        return;
    };
    layout.register("ai.history.list");
    if list.is_empty() {
        let (title, hint) = if ui_state.assistant.history.query.trim().is_empty() {
            (
                "No saved chats yet",
                "Each conversation is saved as it goes, and shows up here.",
            )
        } else {
            (
                "Nothing matches",
                "No chat title or message holds that text.",
            )
        };
        empty_state(ui, title, hint, theme);
        return;
    }
    let confirm = ui_state.assistant.history.confirm_delete.clone();
    let current = ui_state
        .assistant
        .history
        .current
        .as_ref()
        .map(|c| c.summary.id.clone());
    let mut action = None;
    for (idx, chat) in list.iter().take(MAX_DRAWN_CHATS).enumerate() {
        let is_current = current.as_deref() == Some(chat.id.as_str());
        let asked = confirm.as_deref() == Some(chat.id.as_str());
        if let Some(a) = chat_row(ui, theme, layout, idx, chat, is_current, asked) {
            action = Some(a);
        }
        ui.add_space(4.0);
    }
    if list.len() > MAX_DRAWN_CHATS {
        ui.label(
            RichText::new(format!(
                "{} more; search to find older chats.",
                list.len() - MAX_DRAWN_CHATS
            ))
            .small()
            .color(theme.text_muted),
        );
    }
    match action {
        Some(RowAction::Open(id)) => ui_state.request_saved_chat(&id, ChatLoadPurpose::Open),
        Some(RowAction::Export(id)) => ui_state.request_saved_chat(&id, ChatLoadPurpose::Export),
        Some(RowAction::AskDelete(id)) => ui_state.assistant.history.confirm_delete = Some(id),
        Some(RowAction::Delete(id)) => ui_state.delete_saved_chat(&id),
        Some(RowAction::KeepIt) => ui_state.assistant.history.confirm_delete = None,
        None => {}
    }
}

/// One saved chat: its title, when and with what, and its buttons.
fn chat_row(
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    idx: usize,
    chat: &ChatSummary,
    is_current: bool,
    asked: bool,
) -> Option<RowAction> {
    let mut action = None;
    let stroke = if is_current {
        theme.accent
    } else {
        theme.border_subtle
    };
    let frame = Frame::new()
        .fill(theme.surface_elevated)
        .stroke(Stroke::new(1.0_f32, stroke))
        .corner_radius(CornerRadius::same(theme.card_rounding))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(&chat.title).color(theme.text_primary)).wrap());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("{} UTC", format_utc(chat.updated)))
                        .small()
                        .color(theme.text_muted),
                );
                let with = match (&chat.kind, chat.model.is_empty()) {
                    (ChatKind::BuiltIn, false) if !chat.provider_name.is_empty() => {
                        format!("{}, {}", chat.provider_name, chat.model)
                    }
                    (ChatKind::BuiltIn, false) => chat.model.clone(),
                    _ => chat.provider_name.clone(),
                };
                if !with.is_empty() {
                    ui.label(RichText::new(with).small().color(theme.text_muted));
                }
                if matches!(chat.kind, ChatKind::CodingAssistant { .. }) {
                    badge(ui, "read only", Tone::Neutral, theme);
                }
                if is_current {
                    badge(ui, "open", Tone::Info, theme);
                }
            });
            ui.horizontal(|ui| {
                if asked {
                    ui.label(
                        RichText::new("Delete this chat for good?")
                            .small()
                            .color(theme.warning),
                    );
                    let yes = UiButton::new()
                        .label("Delete")
                        .variant(ButtonVariant::Danger)
                        .show(ui, theme);
                    layout.register_rect(format!("ai.history.delete.confirm.{idx}"), yes.rect);
                    if yes.clicked() {
                        action = Some(RowAction::Delete(chat.id.clone()));
                    }
                    let keep = ui.button("Keep");
                    layout.register_rect(format!("ai.history.delete.keep.{idx}"), keep.rect);
                    if keep.clicked() {
                        action = Some(RowAction::KeepIt);
                    }
                    return;
                }
                let open = ui.button("Open");
                layout.register_rect(format!("ai.history.open.{idx}"), open.rect);
                if open.clicked() {
                    action = Some(RowAction::Open(chat.id.clone()));
                }
                let export = ui
                    .button("Export")
                    .on_hover_text("Save the chat as a Markdown file");
                layout.register_rect(format!("ai.history.export.{idx}"), export.rect);
                if export.clicked() {
                    action = Some(RowAction::Export(chat.id.clone()));
                }
                let delete = UiButton::new()
                    .label("Delete")
                    .variant(ButtonVariant::Danger)
                    .show(ui, theme);
                layout.register_rect(format!("ai.history.delete.{idx}"), delete.rect);
                if delete.clicked() {
                    action = Some(RowAction::AskDelete(chat.id.clone()));
                }
            });
        });
    layout.register_rect(format!("ai.history.row.{idx}"), frame.response.rect);
    action
}

/// A saved coding assistant conversation, read only.
pub(crate) fn show_saved_transcript(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(chat) = ui_state.assistant.history.viewing.clone() else {
        return;
    };
    let title = chat
        .summary
        .as_ref()
        .map_or_else(String::new, |s| s.title.clone());
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(title).strong().color(theme.text_primary));
        let close = ui.button("Close");
        layout.register_rect("ai.saved.close", close.rect);
        if close.clicked() {
            ui_state.assistant.history.viewing = None;
        }
    });
    let with = chat
        .summary
        .as_ref()
        .map_or_else(String::new, |s| s.provider_name.clone());
    ui.label(
        RichText::new(format!(
            "A saved conversation with {with}. Its session has ended, so it can be read but not continued."
        ))
        .small()
        .color(theme.text_muted),
    );
    layout.register("ai.saved.transcript");
    let style = BubbleStyle {
        compact: ui_state.assistant.settings.compact,
    };
    ui.add_space(style.gap());
    for entry in &chat.agent {
        match entry {
            AgentEntry::You { text } => user_bubble(ui, text, theme, style),
            AgentEntry::Agent { text } => {
                answer_bubble(ui, text, theme, style, |ui| {
                    if footer_button(ui, "Copy", theme).clicked() {
                        ui.ctx().copy_text(text.clone());
                    }
                });
            }
            AgentEntry::Tool { title, status } => tool_line(
                ui,
                &format!("{title} ({})", status.replace('_', " ")),
                status == "failed",
                theme,
            ),
            AgentEntry::Plan { entries } => {
                for e in entries {
                    tool_line(ui, &format!("Plan: {e}"), false, theme);
                }
            }
            AgentEntry::Note { text } => {
                ui.label(RichText::new(text).small().color(theme.info));
            }
        }
        ui.add_space(style.gap());
    }
}

/// Preferences > AI: how long chats are kept.
pub(crate) fn show_chat_retention_pref(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.show_ai_features {
        return;
    }
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(10.0);
    ui.label(crate::style::typography::section_heading(
        "Saved chats",
        theme,
    ));
    ui.add_space(4.0);
    let history = &mut ui_state.assistant.history;
    let mut on = history.retention_days.is_some();
    let mut days = history.retention_days.unwrap_or(DEFAULT_RETENTION_DAYS);
    ui.horizontal(|ui| {
        let check = ui.checkbox(
            &mut on,
            RichText::new("Delete chats older than").color(theme.text_primary),
        );
        layout.register_rect("prefs.ai.chat_retention", check.rect);
        let drag = ui.add_enabled(
            on,
            egui::DragValue::new(&mut days)
                .range(1..=MAX_RETENTION_DAYS)
                .speed(1.0),
        );
        layout.register_rect("prefs.ai.chat_retention_days", drag.rect);
        ui.label(RichText::new("days").color(theme.text_primary));
    });
    history.retention_days = on.then_some(days.clamp(1, MAX_RETENTION_DAYS));
    ui.label(crate::style::typography::muted_caption(
        "Chats are saved with the project when it has a lunarschem.toml, else for you on this device. Off keeps every chat; keys are never saved.",
        theme,
    ));
}

/// Days offered when the age limit is first switched on.
const DEFAULT_RETENTION_DAYS: u32 = 90;
/// Longest age limit, about ten years.
pub const MAX_RETENTION_DAYS: u32 = 3_650;
