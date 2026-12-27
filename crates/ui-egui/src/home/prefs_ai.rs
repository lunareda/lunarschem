// SPDX-License-Identifier: GPL-3.0-or-later
//! Preferences > AI: the master switch, every provider the chat panel can use
//! (endpoints the user adds, and tools found on this computer), each with its
//! own **Show in chat** switch, key and models, plus how the panel looks.
//!
//! All setup lives here so the chat panel itself only has to offer a provider
//! and model picker.

use egui::{CornerRadius, Frame, Margin, RichText, Stroke, TextEdit};
use lunarschem_assistant::local::{AssistantFound, Runs};
use lunarschem_assistant::{AiProvider, AiProviderKind, ProviderKind, SecretString};
use lunarschem_engine::library::fetch::default_model_source_entries;

use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::assistant::local_tools::{runner_status_colour, runner_status_text};
use crate::components::select::Select;
use crate::components::status::{Tone, badge};
use crate::components::text_access::AcceptSetValue;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

/// Draw the AI page of Preferences.
pub(crate) fn render_prefs_ai(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let mut ai_enabled = ui_state.show_ai_features;
    if ui
        .checkbox(
            &mut ai_enabled,
            RichText::new("Show AI features").color(theme.text_primary),
        )
        .changed()
    {
        ui_state.set_show_ai_features(ai_enabled);
    }
    layout.register("prefs.show_ai_features");
    ui.label(muted_caption(
        "When off, every AI control is hidden and no keys or endpoints are touched. Edits that an agent you connected proposes still show, for you to approve.",
        theme,
    ));
    if !ui_state.show_ai_features {
        return;
    }
    ui_state.ensure_provider_keys_requested();

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(10.0);
    ui.label(section_heading("Providers", theme));
    ui.label(muted_caption(
        "Switch on the providers the chat panel should offer. The panel then only shows a provider and model picker.",
        theme,
    ));
    ui.add_space(6.0);
    show_detect_row(ui_state, ui, theme, layout);
    ui.add_space(6.0);

    let providers = ui_state.assistant.settings.providers.clone();
    if providers.is_empty() {
        ui.label(
            RichText::new(
                "No providers yet. Add an endpoint with its API key, or detect tools on this computer.",
            )
            .small()
            .color(theme.text_muted),
        );
    }
    for provider in &providers {
        provider_card(ui_state, ui, theme, layout, provider);
        ui.add_space(6.0);
    }
    let add = ui
        .button("Add endpoint")
        .on_hover_text("An endpoint with its own API key, online or on another machine");
    layout.register_rect("prefs.ai.add_endpoint", add.rect);
    if add.clicked() {
        ui_state.add_ai_endpoint();
    }

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(10.0);
    ui.label(section_heading("Chat panel", theme));
    ui.add_space(4.0);
    ui.checkbox(
        &mut ui_state.assistant.settings.compact,
        RichText::new("Compact").color(theme.text_primary),
    );
    layout.register("prefs.ai.compact");
    ui.label(muted_caption(
        "Smaller bubbles and less space, for a narrow panel.",
        theme,
    ));
    ui.add_space(6.0);
    ui.label(muted_caption(
        "Auto mode is switched on in the panel itself and is off each time LunarSchem starts, so AI edits wait for your review until you choose otherwise.",
        theme,
    ));

    show_model_sources(ui_state, ui, theme, layout);

    if has_ready_assistant(ui_state) {
        ui.add_space(8.0);
        ui.label(muted_caption(
            "A coding assistant runs with your rights. Its edits to this schematic follow the review setting, and it asks before using its own tools on your files.",
            theme,
        ));
    }
}

/// The sites the AI may download SPICE model files from, one per line.
fn show_model_sources(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(10.0);
    ui.label(section_heading("Model downloads", theme));
    ui.label(muted_caption(
        "The AI can ask to download SPICE model files from these sites, one per line, as a site name or a site and folder (site.org/models/). Every download still asks you first.",
        theme,
    ));
    ui.add_space(4.0);
    let current = ui_state
        .session
        .model_sources()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let draft = ui_state
        .assistant
        .model_sources_draft
        .get_or_insert_with(|| current.clone());
    let resp = ui
        .add(
            TextEdit::multiline(draft)
                .margin(crate::style::INPUT_MARGIN)
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .hint_text("models.example.org"),
        )
        .accept_set_value(ui, draft);
    layout.register_rect("prefs.ai.model_sources", resp.rect);
    let mut commit = None;
    if resp.commits(ui) && *draft != current {
        commit = Some(draft.clone());
    }
    ui.horizontal(|ui| {
        let reset = ui.button("Use the built-in list");
        layout.register_rect("prefs.ai.model_sources.reset", reset.rect);
        if reset.clicked() {
            commit = Some(default_model_source_entries().join("\n"));
        }
    });
    if let Some(error) = &ui_state.assistant.model_sources_error {
        ui.label(RichText::new(error).small().color(theme.danger));
    }
    if let Some(text) = commit {
        let entries: Vec<String> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        match ui_state.set_model_sources(&entries) {
            Ok(()) => {
                ui_state.assistant.model_sources_error = None;
                ui_state.assistant.model_sources_draft = None;
            }
            Err(error) => ui_state.assistant.model_sources_error = Some(error),
        }
    }
}

fn has_ready_assistant(ui_state: &LunarSchemUi) -> bool {
    ui_state
        .assistant
        .settings
        .providers
        .iter()
        .any(AiProvider::is_coding_assistant)
}

fn show_detect_row(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.horizontal_wrapped(|ui| {
        let busy = ui_state.assistant.local.pending_request_id.is_some();
        let label = if busy { "Looking..." } else { "Detect" };
        let detect = ui
            .add_enabled(!busy, egui::Button::new(label))
            .on_hover_text("Look for model runners and coding assistants on this computer");
        layout.register_rect("prefs.ai.detect", detect.rect);
        if detect.clicked() {
            ui_state.detect_local_ai_tools();
        }
        ui.label(
            RichText::new(ui_state.local_detection_summary())
                .small()
                .color(theme.text_muted),
        );
    });
    if let Some(err) = ui_state.assistant.local.error.clone() {
        ui.label(RichText::new(err).small().color(theme.danger));
    }
}

fn provider_card(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    provider: &AiProvider,
) {
    let active = ui_state.assistant.settings.active.as_deref() == Some(provider.id.as_str());
    let stroke = if active && provider.show_in_chat {
        theme.accent
    } else {
        theme.border_subtle
    };
    Frame::new()
        .fill(theme.surface_elevated)
        .stroke(Stroke::new(1.0_f32, stroke))
        .corner_radius(CornerRadius::same(theme.card_rounding))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(&provider.name)
                        .strong()
                        .color(theme.text_primary),
                );
                badge(ui, provider.kind_label(), Tone::Neutral, theme);
                let (status, tone) = provider_status(ui_state, provider, theme);
                if !status.is_empty() {
                    ui.label(RichText::new(status).small().color(tone));
                }
            });
            ui.horizontal_wrapped(|ui| {
                let can_show = provider_can_show(ui_state, provider);
                let mut shown = provider.show_in_chat;
                let toggle =
                    ui.add_enabled(can_show, egui::Checkbox::new(&mut shown, "Show in chat"));
                layout.register_rect(format!("prefs.ai.show.{}", provider.id), toggle.rect);
                if toggle.changed() {
                    ui_state.set_ai_provider_in_chat(&provider.id, shown);
                }
                if provider.key_slot.is_some() {
                    let (text, tone) = if ui_state.ai_provider_has_key(&provider.id) {
                        ("Key saved", Tone::Success)
                    } else {
                        ("No key", Tone::Neutral)
                    };
                    badge(ui, text, tone, theme);
                }
                let editing =
                    ui_state.assistant.editing_provider.as_deref() == Some(provider.id.as_str());
                let edit = ui.selectable_label(editing, if editing { "Done" } else { "Edit" });
                layout.register_rect(format!("prefs.ai.edit.{}", provider.id), edit.rect);
                if edit.clicked() {
                    ui_state.assistant.editing_provider = (!editing).then(|| provider.id.clone());
                }
            });
            if ui_state.assistant.editing_provider.as_deref() == Some(provider.id.as_str()) {
                ui.add_space(4.0);
                provider_details(ui_state, ui, theme, layout, provider);
            }
        });
}

/// Status words for a found tool, from the last look-up.
fn provider_status(
    ui_state: &LunarSchemUi,
    provider: &AiProvider,
    theme: &UiTheme,
) -> (String, egui::Color32) {
    let detection = ui_state.assistant.local.detection.as_ref();
    match &provider.kind {
        AiProviderKind::LocalRunner { runner_id, .. } => detection
            .and_then(|d| d.runners.iter().find(|r| &r.id == runner_id))
            .map_or_else(
                || (String::new(), theme.text_muted),
                |r| (runner_status_text(r), runner_status_colour(r, theme)),
            ),
        AiProviderKind::CodingAssistant { assistant_id } => detection
            .and_then(|d| d.assistants.iter().find(|a| &a.id == assistant_id))
            .map_or_else(
                || (String::new(), theme.text_muted),
                |a| match &a.found {
                    AssistantFound::Ready { .. } => (runs_text(a.runs), theme.success),
                    AssistantFound::NeedsAdapter { .. } => {
                        ("needs its connector".to_owned(), theme.warning)
                    }
                    AssistantFound::NotFound => ("not found".to_owned(), theme.text_muted),
                },
            ),
        AiProviderKind::Endpoint { .. } => (String::new(), theme.text_muted),
    }
}

fn runs_text(runs: Runs) -> String {
    format!("found, {}", runs.label())
}

/// A coding assistant that needs its connector cannot be offered in chat yet.
fn provider_can_show(ui_state: &LunarSchemUi, provider: &AiProvider) -> bool {
    match &provider.kind {
        AiProviderKind::CodingAssistant { assistant_id } => {
            ui_state.assistant.agent.supported
                && !ui_state
                    .assistant
                    .local
                    .detection
                    .as_ref()
                    .and_then(|d| d.assistants.iter().find(|a| &a.id == assistant_id))
                    .is_some_and(|a| !matches!(a.found, AssistantFound::Ready { .. }))
        }
        _ => true,
    }
}

fn provider_details(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    provider: &AiProvider,
) {
    let id = provider.id.clone();
    match &provider.kind {
        AiProviderKind::Endpoint { .. } => endpoint_fields(ui_state, ui, theme, layout, &id),
        AiProviderKind::LocalRunner {
            endpoint_url,
            needs_key,
            ..
        } => {
            ui.label(
                RichText::new(format!("Address: {endpoint_url}"))
                    .small()
                    .monospace()
                    .color(theme.text_muted),
            );
            models_field(ui_state, ui, theme, layout, &id);
            // Keep the key field once a key slot exists, so a saved key can be changed.
            if *needs_key || provider.key_slot.is_some() {
                if *needs_key {
                    ui.label(
                        RichText::new(
                            "It asks for the API key set in its own settings. Paste it here \
                             and LunarSchem lists its models from its server.",
                        )
                        .small()
                        .color(theme.text_muted),
                    );
                }
                key_field(ui_state, ui, layout, &id);
            }
            super::prefs_ai_limits::model_limits_field(ui_state, ui, theme, layout, &id);
        }
        AiProviderKind::CodingAssistant { assistant_id } => {
            let hint = ui_state
                .assistant
                .local
                .detection
                .as_ref()
                .and_then(|d| d.assistants.iter().find(|a| &a.id == assistant_id))
                .and_then(|a| match &a.found {
                    AssistantFound::NeedsAdapter { install_hint } if !install_hint.is_empty() => {
                        Some(install_hint.clone())
                    }
                    _ => None,
                });
            let text = hint.map_or_else(
                || "Picking it in the chat panel starts it. It brings its own models: the chat panel's model picker lists the ones it offers and switches between them.".to_owned(),
                |hint| format!("To connect it: {hint}"),
            );
            ui.label(RichText::new(text).small().color(theme.text_muted));
        }
    }
}

fn endpoint_fields(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    id: &str,
) {
    let mut changed = false;
    if let Some(provider) = ui_state.assistant.settings.provider_mut(id) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Name").color(theme.text_muted));
            changed |= ui
                .add(
                    TextEdit::singleline(&mut provider.name)
                        .margin(crate::style::INPUT_MARGIN)
                        .desired_width(ui.available_width().min(260.0)),
                )
                .accept_set_value(ui, &mut provider.name)
                .changed();
        });
        if let AiProviderKind::Endpoint {
            protocol,
            endpoint_url,
        } = &mut provider.kind
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Speaks").color(theme.text_muted));
                let resp = Select::new(("prefs_ai_protocol", id), protocol)
                    .options(
                        [ProviderKind::OpenAiCompatible, ProviderKind::Anthropic]
                            .map(|kind| (kind, protocol_label(kind))),
                    )
                    .show(ui);
                changed |= resp.changed;
                layout.register_rect(format!("prefs.ai.protocol.{id}"), resp.response.rect);
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("URL").color(theme.text_muted));
                let resp = ui
                    .add(
                        TextEdit::singleline(endpoint_url)
                            .margin(crate::style::INPUT_MARGIN)
                            .desired_width(f32::INFINITY)
                            .hint_text("https://.../v1/chat/completions"),
                    )
                    .accept_set_value(ui, endpoint_url);
                changed |= resp.changed();
                layout.register_rect(format!("prefs.ai.url.{id}"), resp.rect);
            });
        }
    }
    models_field(ui_state, ui, theme, layout, id);
    super::prefs_ai_limits::model_limits_field(ui_state, ui, theme, layout, id);
    key_field(ui_state, ui, layout, id);
    ui.horizontal(|ui| {
        let remove = ui.button(RichText::new("Remove").color(theme.danger));
        layout.register_rect(format!("prefs.ai.remove.{id}"), remove.rect);
        if remove.clicked() {
            ui_state.remove_ai_provider(id);
        }
    });
    if changed {
        ui_state.apply_active_ai_provider();
    }
}

/// Models offered in the chat, typed as a comma-separated list.
fn models_field(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    id: &str,
) {
    let Some(current) = ui_state
        .assistant
        .settings
        .provider(id)
        .map(|p| p.models.join(", "))
    else {
        return;
    };
    let draft = ui_state
        .assistant
        .models_drafts
        .entry(id.to_owned())
        .or_insert(current);
    let mut commit = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Models").color(theme.text_muted));
        let resp = ui
            .add(
                TextEdit::singleline(draft)
                    .margin(crate::style::INPUT_MARGIN)
                    .desired_width(f32::INFINITY)
                    .hint_text("model-a, model-b"),
            )
            .accept_set_value(ui, draft);
        layout.register_rect(format!("prefs.ai.models.{id}"), resp.rect);
        if resp.changed() {
            commit = Some(draft.clone());
        }
    });
    if let Some(text) = commit {
        let models: Vec<String> = text
            .split(',')
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
            .collect();
        if let Some(provider) = ui_state.assistant.settings.provider_mut(id) {
            if !models.contains(&provider.model) {
                provider.model = models.first().cloned().unwrap_or_default();
            }
            provider.models = models;
        }
        ui_state.apply_active_ai_provider();
    }
}

fn key_field(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    layout: &mut ShellLayoutSnapshot,
    id: &str,
) {
    let has_key = ui_state.ai_provider_has_key(id);
    let mut save = None;
    let mut clear = false;
    ui.horizontal_wrapped(|ui| {
        ui.label("Key");
        let draft = ui_state
            .assistant
            .key_drafts
            .entry(id.to_owned())
            .or_default();
        let resp = ui
            .add(
                TextEdit::singleline(draft)
                    .margin(crate::style::INPUT_MARGIN)
                    .password(true)
                    .desired_width((ui.available_width() - 130.0).clamp(80.0, 220.0))
                    .hint_text(if has_key {
                        "Saved in the keychain"
                    } else {
                        "Stored in the keychain"
                    }),
            )
            .accept_set_value(ui, draft);
        layout.register_rect(format!("prefs.ai.key.{id}"), resp.rect);
        let can_save = !draft.trim().is_empty();
        let save_resp = ui.add_enabled(can_save, egui::Button::new("Save"));
        layout.register_rect(format!("prefs.ai.key_save.{id}"), save_resp.rect);
        if save_resp.clicked() {
            save = Some(std::mem::take(draft));
        }
        let clear_resp = ui.add_enabled(has_key, egui::Button::new("Clear"));
        layout.register_rect(format!("prefs.ai.key_clear.{id}"), clear_resp.rect);
        clear = clear_resp.clicked();
    });
    if let Some(secret) = save {
        ui_state.save_ai_provider_key(id, SecretString::new(secret));
    }
    if clear {
        ui_state.delete_ai_provider_key(id);
    }
}

const fn protocol_label(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::OpenAiCompatible => "Chat completions (most providers)",
        ProviderKind::Anthropic => "Messages API",
    }
}
