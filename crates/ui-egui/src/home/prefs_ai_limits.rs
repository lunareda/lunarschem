// SPDX-License-Identifier: GPL-3.0-or-later
//! Preferences > AI: each model's context window and longest answer.
//!
//! Every model a provider offers shows the two limits LunarSchem uses, with
//! where each came from (the provider, the model's family, or a default).
//! Changing a number keeps it as the user's own setting for that model;
//! **Reset** goes back to the found value.

use egui::{CollapsingHeader, DragValue, RichText};
use lunarschem_assistant::{LimitSource, ModelLimits};

use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::style::theme::UiTheme;

/// Most models given rows; a longer list shows the picked models first.
const MAX_ROWS: usize = 40;
/// Largest value the fields accept.
const MAX_TOKENS_FIELD: u32 = 10_000_000;

/// The limits of every model provider `id` offers, folded away by default.
pub(super) fn model_limits_field(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    id: &str,
) {
    let Some(provider) = ui_state.assistant.settings.provider(id) else {
        return;
    };
    let mut models = provider.model_choices();
    if models.is_empty() {
        return;
    }
    // The picked model first, so it is never cut off a long list.
    if let Some(pos) = models.iter().position(|m| *m == provider.model) {
        let picked = models.remove(pos);
        models.insert(0, picked);
    }
    let hidden = models.len().saturating_sub(MAX_ROWS);
    models.truncate(MAX_ROWS);
    let rows: Vec<_> = models
        .into_iter()
        .map(|m| {
            let used = provider.limits_for(&m);
            (m, used)
        })
        .collect();

    let mut changes: Vec<(String, Option<ModelLimits>)> = Vec::new();
    let header = CollapsingHeader::new(RichText::new("Model limits").color(theme.text_muted))
        .id_salt(("prefs_ai_limits", id))
        .default_open(false)
        .show(ui, |ui| {
            ui.label(
                RichText::new(
                    "Tokens each model can read (context) and write in one answer. \
                     Long chats drop their oldest turns to fit the context.",
                )
                .small()
                .color(theme.text_muted),
            );
            for (model, used) in &rows {
                ui.separator();
                ui.label(RichText::new(model).monospace());
                let mut context = used.context_window;
                let mut output = used.max_output;
                let mut edited = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Context").color(theme.text_muted));
                    let resp = ui.add(DragValue::new(&mut context).range(256..=MAX_TOKENS_FIELD));
                    layout.register_rect(format!("prefs.ai.limit_context.{id}.{model}"), resp.rect);
                    edited |= resp.changed();
                    source_note(ui, theme, used.context_source);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Answer").color(theme.text_muted));
                    let resp = ui.add(DragValue::new(&mut output).range(16..=MAX_TOKENS_FIELD));
                    layout.register_rect(format!("prefs.ai.limit_output.{id}.{model}"), resp.rect);
                    edited |= resp.changed();
                    source_note(ui, theme, used.output_source);
                    let user_set = used.context_source == LimitSource::User
                        || used.output_source == LimitSource::User;
                    if user_set {
                        let reset = ui.small_button("Reset");
                        layout.register_rect(
                            format!("prefs.ai.limit_reset.{id}.{model}"),
                            reset.rect,
                        );
                        if reset.clicked() {
                            changes.push((model.clone(), None));
                        }
                    }
                });
                if edited {
                    let keep = |value: u32, was: u32, source: LimitSource| {
                        (value != was || source == LimitSource::User).then_some(value)
                    };
                    changes.push((
                        model.clone(),
                        Some(ModelLimits {
                            context_window: keep(context, used.context_window, used.context_source),
                            max_output: keep(output, used.max_output, used.output_source),
                        }),
                    ));
                }
            }
            if hidden > 0 {
                ui.label(
                    RichText::new(format!("{hidden} more models use their found limits."))
                        .small()
                        .color(theme.text_muted),
                );
            }
        });
    layout.register_rect(format!("prefs.ai.limits.{id}"), header.header_response.rect);

    if changes.is_empty() {
        return;
    }
    if let Some(provider) = ui_state.assistant.settings.provider_mut(id) {
        for (model, limits) in changes {
            match limits.filter(|l| !l.is_empty()) {
                Some(limits) => {
                    provider.limit_overrides.insert(model, limits);
                }
                None => {
                    provider.limit_overrides.remove(&model);
                }
            }
        }
    }
    ui_state.apply_active_ai_provider();
}

fn source_note(ui: &mut egui::Ui, theme: &UiTheme, source: LimitSource) {
    ui.label(
        RichText::new(source.label())
            .small()
            .color(theme.text_muted),
    );
}
