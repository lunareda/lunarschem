// SPDX-License-Identifier: GPL-3.0-or-later
//! The question for a path, for a system that has no file dialog to offer. The host asks it with
//! [`LunarSchemUi::ask_for_path`] and collects the answer with [`LunarSchemUi::take_path_answer`].

use egui::{Context, Id};

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::form::Form;
use crate::components::text_access::{AcceptSetValue, select_text};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title};

/// What the user is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathQuestion {
    /// The title that the file dialog would have.
    pub title: String,
    /// The button that agrees, such as "Save".
    pub confirm: String,
    /// The path to start with. `None` asks whether to do something that cannot be undone.
    pub path: Option<String>,
    /// Below the path, or the question itself.
    pub note: String,
    /// Why the last answer could not be used.
    pub error: Option<String>,
}

/// A [`PathQuestion`] on the screen, or its answer that the host has not taken yet.
#[derive(Debug, Clone)]
pub(crate) enum PathPrompt {
    Asked {
        question: PathQuestion,
        /// The field has got the focus, with the name of the file selected.
        focused: bool,
    },
    Answered(Option<String>),
}

impl LunarSchemUi {
    /// Show `question` over everything else.
    pub fn ask_for_path(&mut self, question: PathQuestion) {
        self.path_prompt = Some(PathPrompt::Asked {
            question,
            focused: false,
        });
    }

    /// Whether a question for a path waits for its answer.
    #[must_use]
    pub const fn path_question_open(&self) -> bool {
        matches!(self.path_prompt, Some(PathPrompt::Asked { .. }))
    }

    /// The answer, once: the path as typed (empty for a plain yes), or `None` inside for Cancel.
    pub fn take_path_answer(&mut self) -> Option<Option<String>> {
        match self.path_prompt.take() {
            Some(PathPrompt::Answered(answer)) => Some(answer),
            other => {
                self.path_prompt = other;
                None
            }
        }
    }

    pub(crate) fn cancel_path_question(&mut self) {
        self.path_prompt = Some(PathPrompt::Answered(None));
    }
}

/// The characters of `path` that name the file, without its ending: what is typed over.
fn name_range(path: &str) -> (usize, usize) {
    let start = path.rfind(['/', '\\']).map_or(0, |slash| slash + 1);
    let end = match path[start..].rfind('.') {
        Some(dot) if dot > 0 => start + dot,
        _ => path.len(),
    };
    (path[..start].chars().count(), path[..end].chars().count())
}

pub(crate) fn show_path_question(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    enter: bool,
) {
    let Some(PathPrompt::Asked { question, focused }) = &mut ui_state.path_prompt else {
        return;
    };
    let mut field = None;
    let error = question.error.clone();
    let confirm = question.confirm.clone();
    let confirm = DialogButton::id(&confirm, "modal.path.confirm");
    let cancel = DialogButton::id("Cancel", "modal.path.cancel");
    let dialog = if question.path.is_some() {
        Dialog::new(confirm, cancel)
    } else {
        // An Enter too many after the path must not agree to it.
        Dialog::without_primary(cancel).danger(confirm)
    };
    let outcome = dialog.error(error.as_deref()).enter(enter).show_modal(
        ctx,
        theme,
        Id::new("path_modal"),
        layout,
        |ui| {
            ui.label(panel_title(&question.title, theme));
            ui.separator();
            let Some(path) = &mut question.path else {
                ui.label(&question.note);
                return;
            };
            Form::new("path_form").show(ui, |form| {
                let response = form.row("Path", |ui| {
                    // Paths are long: all the width there is.
                    let width = ui.available_width();
                    let field = egui::TextEdit::singleline(path)
                        .margin(crate::style::INPUT_MARGIN)
                        .desired_width(width);
                    ui.add(field).accept_set_value(ui, path)
                });
                if !std::mem::replace(focused, true) {
                    let (start, end) = name_range(path);
                    select_text(form.ui().ctx(), response.id, start, end);
                    response.request_focus();
                }
                if response.changed() {
                    question.error = None;
                }
                field = Some(response.rect);
            });
            ui.label(muted_caption(question.note.as_str(), theme));
        },
    );
    if let Some(rect) = field {
        layout.register_rect("modal.path.field", rect);
    }
    let answer = match outcome {
        Some(DialogOutcome::Primary | DialogOutcome::Extra) => {
            Some(question.path.clone().unwrap_or_default())
        }
        Some(DialogOutcome::Cancel) => None,
        None => return,
    };
    ui_state.path_prompt = Some(PathPrompt::Answered(answer));
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::name_range;

    #[test]
    fn typing_replaces_the_name_and_keeps_folder_and_ending() {
        for (path, name) in [
            ("/home/me/amp.lsch", "amp"),
            ("/home/me/", ""),
            ("/home/mé/amp.v2.lsch", "amp.v2"),
            ("/home/me/.config", ".config"),
            ("amp", "amp"),
        ] {
            let (start, end) = name_range(path);
            let selected: String = path.chars().skip(start).take(end - start).collect();
            assert_eq!(selected, name, "{path}");
        }
    }
}
