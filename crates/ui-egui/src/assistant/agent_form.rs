// SPDX-License-Identifier: GPL-3.0-or-later
//! A question a coding assistant asks the user as a small form: pick one or
//! more choices, type a short answer, tick a box. It is drawn under the
//! conversation, one at a time, and answered with **Send answer** or
//! **Skip**; stopping the turn cancels it.
//!
//! Every control is a plain click or tap target laid out top to bottom, so the
//! form works the same in a narrow phone sheet as on the desktop.

use egui::RichText;
use lunarschem_assistant::acp::{FormField, FormFieldKind, FormReply, FormValue};

use crate::app::LunarSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::ShellLayoutSnapshot;
use crate::assistant::agent::AgentLine;
use crate::style::theme::UiTheme;

/// What the user has entered so far for one field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldDraft {
    /// Typed text (text and number fields).
    pub text: String,
    /// Values of the picked choices, in the order the assistant offered them.
    pub picked: Vec<String>,
    /// A yes/no field's box.
    pub checked: bool,
}

/// A form question waiting for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormAsk {
    pub request_key: String,
    pub message: String,
    pub fields: Vec<FormField>,
    /// One draft per field, in the same order.
    pub drafts: Vec<FieldDraft>,
    /// Why the last **Send answer** was not sent.
    pub error: Option<String>,
}

impl FormAsk {
    #[must_use]
    pub fn new(request_key: String, message: String, fields: Vec<FormField>) -> Self {
        let drafts = vec![FieldDraft::default(); fields.len()];
        Self {
            request_key,
            message,
            fields,
            drafts,
            error: None,
        }
    }

    /// The answer to send, or why it cannot be sent yet. Empty optional
    /// fields are left out.
    pub fn reply(&self) -> Result<Vec<(String, FormValue)>, String> {
        let mut values = Vec::new();
        for (field, draft) in self.fields.iter().zip(&self.drafts) {
            let text = draft.text.trim();
            let value = match &field.kind {
                FormFieldKind::Text if text.is_empty() => None,
                FormFieldKind::Text => Some(FormValue::Text(text.to_owned())),
                FormFieldKind::Number { .. } if text.is_empty() => None,
                FormFieldKind::Number { integer } => {
                    let fits = if *integer {
                        text.parse::<i64>().is_ok()
                    } else {
                        text.parse::<f64>().is_ok_and(f64::is_finite)
                    };
                    if !fits {
                        let what = if *integer {
                            "a whole number"
                        } else {
                            "a number"
                        };
                        return Err(format!("{}: enter {what}", field.title));
                    }
                    Some(FormValue::Number(text.to_owned()))
                }
                FormFieldKind::Boolean => Some(FormValue::Bool(draft.checked)),
                FormFieldKind::Choice { .. } if draft.picked.is_empty() => None,
                FormFieldKind::Choice { .. } => Some(FormValue::Picked(draft.picked.clone())),
            };
            match value {
                Some(value) => values.push((field.key.clone(), value)),
                None if field.required => {
                    return Err(format!("{}: an answer is needed", field.title));
                }
                None => {}
            }
        }
        Ok(values)
    }

    /// A short line for the conversation: what was answered.
    fn summary(&self, values: &[(String, FormValue)]) -> String {
        let shown: Vec<String> = values
            .iter()
            .filter_map(|(key, value)| {
                let field = self.fields.iter().find(|f| f.key == *key)?;
                Some(match value {
                    FormValue::Text(t) | FormValue::Number(t) => t.clone(),
                    FormValue::Bool(b) => {
                        format!("{}: {}", field.title, if *b { "yes" } else { "no" })
                    }
                    FormValue::Picked(picked) => picked
                        .iter()
                        .map(|p| label_of(field, p))
                        .collect::<Vec<_>>()
                        .join(", "),
                })
            })
            .collect();
        if shown.is_empty() {
            "You sent no answer".to_owned()
        } else {
            format!("You answered: {}", shown.join("; "))
        }
    }
}

fn label_of(field: &FormField, value: &str) -> String {
    match &field.kind {
        FormFieldKind::Choice { options, .. } => options
            .iter()
            .find(|o| o.value == value)
            .map_or_else(|| value.to_owned(), |o| o.label.clone()),
        _ => value.to_owned(),
    }
}

impl LunarSchemUi {
    /// Answer the oldest open form question: send what was entered
    /// (`submit`), or skip it. An answer that is not complete stays open with
    /// the reason, which is also returned.
    pub fn answer_agent_form(&mut self, submit: bool) -> Result<(), String> {
        let Some(session) = self.assistant.agent.session.as_mut() else {
            return Err("no coding assistant is open".to_owned());
        };
        let Some(form) = session.forms.front_mut() else {
            return Err("no question is waiting".to_owned());
        };
        let (reply, note) = if submit {
            match form.reply() {
                Ok(values) => {
                    let note = form.summary(&values);
                    (FormReply::Accept(values), note)
                }
                Err(err) => {
                    form.error = Some(err.clone());
                    return Err(err);
                }
            }
        } else {
            (FormReply::Decline, "You skipped the question".to_owned())
        };
        let request_key = form.request_key.clone();
        session.forms.pop_front();
        session.push(AgentLine::Note(note));
        self.platform_requests
            .push(PlatformRequest::AssistantAgentFormAnswer { request_key, reply });
        Ok(())
    }
}

/// The oldest open form question, with its controls, under the conversation.
pub(crate) fn show_agent_form(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(session) = ui_state.assistant.agent.session.as_mut() else {
        return;
    };
    let name = session.name.clone();
    let waiting = session.forms.len();
    let Some(form) = session.forms.front_mut() else {
        return;
    };
    ui.separator();
    let count = if waiting > 1 {
        format!(" (1 of {waiting})")
    } else {
        String::new()
    };
    ui.label(RichText::new(format!("{name} asks{count}:")).color(theme.warning));
    if !form.message.trim().is_empty() {
        ui.label(RichText::new(&form.message).strong());
    }
    for (index, (field, draft)) in form.fields.iter().zip(form.drafts.iter_mut()).enumerate() {
        ui.add_space(4.0);
        ui.push_id(("agent_form_field", index), |ui| {
            show_field(ui, theme, field, draft);
        });
    }
    if let Some(err) = &form.error {
        ui.label(RichText::new(err).small().color(theme.danger));
    }
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        if ui.button("Send answer").clicked() {
            action = Some(true);
        }
        layout.register("ai.agent.form.send");
        if ui.button("Skip").clicked() {
            action = Some(false);
        }
        layout.register("ai.agent.form.skip");
    });
    if let Some(submit) = action {
        // A refused answer keeps the form open and shows why.
        let _ = ui_state.answer_agent_form(submit);
    }
}

fn show_field(ui: &mut egui::Ui, theme: &UiTheme, field: &FormField, draft: &mut FieldDraft) {
    if !matches!(field.kind, FormFieldKind::Boolean) {
        let mut title = RichText::new(&field.title);
        if field.required {
            title = RichText::new(format!("{} (needed)", field.title));
        }
        ui.label(title);
    }
    if !field.description.trim().is_empty() && field.description != field.title {
        ui.label(
            RichText::new(&field.description)
                .small()
                .color(theme.text_muted),
        );
    }
    match &field.kind {
        FormFieldKind::Text | FormFieldKind::Number { .. } => {
            let hint = match field.kind {
                FormFieldKind::Number { integer: true } => "a whole number",
                FormFieldKind::Number { integer: false } => "a number",
                _ => "your answer",
            };
            ui.add(
                egui::TextEdit::singleline(&mut draft.text)
                    .hint_text(hint)
                    .desired_width(ui.available_width().min(360.0)),
            );
        }
        FormFieldKind::Boolean => {
            ui.checkbox(&mut draft.checked, &field.title);
        }
        FormFieldKind::Choice { options, multiple } => {
            for option in options {
                let mut on = draft.picked.contains(&option.value);
                let clicked = if *multiple {
                    ui.checkbox(&mut on, &option.label).clicked()
                } else {
                    ui.radio(on, &option.label).clicked()
                };
                if clicked {
                    pick(draft, options, &option.value, *multiple);
                }
                if !option.description.trim().is_empty() {
                    ui.indent(("agent_form_option", &option.value), |ui| {
                        ui.label(
                            RichText::new(&option.description)
                                .small()
                                .color(theme.text_muted),
                        );
                    });
                }
            }
        }
    }
}

/// Toggle `value`: one choice replaces the pick (a second click clears it),
/// several keep the assistant's order.
fn pick(
    draft: &mut FieldDraft,
    options: &[lunarschem_assistant::acp::FormOption],
    value: &str,
    multiple: bool,
) {
    let was_on = draft.picked.iter().any(|p| p == value);
    if !multiple {
        draft.picked.clear();
        if !was_on {
            draft.picked.push(value.to_owned());
        }
        return;
    }
    if was_on {
        draft.picked.retain(|p| p != value);
    } else {
        draft.picked.push(value.to_owned());
        draft
            .picked
            .sort_by_key(|p| options.iter().position(|o| o.value == *p));
    }
}
