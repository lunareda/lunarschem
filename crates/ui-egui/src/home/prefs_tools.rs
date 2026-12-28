// SPDX-License-Identifier: GPL-3.0-or-later
//! Preferences > Tools: each external program and folder the app uses, the path in use,
//! where that path came from, and its version, with Browse, Detect again and Reset.
//!
//! A path typed or picked here is the Preferences layer of the one tool lookup: a
//! workspace file, its local file and the command line still win over it.

use egui::RichText;
use lunarschem_toolpaths::Tool;

use crate::ToolPathRow;
use crate::app::LunarSchemUi;
use crate::app::docs::DOCS_ADDRESS;
use crate::app::tabs::PlatformRequest;
use crate::app::types::{CommandLineLink, HostRuntimeKind, ShellLayoutSnapshot};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::form::DraftField;
use crate::components::status::{Tone, inline_message};
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading, small_mono_font_id};

/// The Tools page body: the tools, then where the documentation is.
pub(crate) fn render_prefs_tools(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    tools(ui_state, ui, theme, layout);
    ui.add_space(8.0);
    docs_address(ui_state, ui, theme, layout);
}

/// Where links to the documentation go: the public site, or a copy of the user's own.
fn docs_address(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let docs = &mut ui_state.docs;
    let current = docs.address().to_owned();
    theme.card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(section_heading("Documentation address", theme));
        ui.label(muted_caption(
            "Links to the documentation open here. Change it to use a copy of your own.",
            theme,
        ));
        ui.horizontal_wrapped(|ui| {
            let mut draft = docs.draft.clone().unwrap_or_else(|| current.clone());
            let field = DraftField::new(&mut draft, &current)
                .width(260.0)
                .hint(DOCS_ADDRESS)
                .show(ui, theme);
            layout.register_rect("prefs.docs_address", field.response.rect);
            if field.response.changed() {
                docs.error = None;
            }
            docs.draft = (draft != current).then_some(draft.clone());
            if field.commit
                && let Err(problem) = docs.set_address(&draft)
            {
                docs.error = Some(problem);
            }
            if docs.own_address().is_some() || docs.draft.is_some() {
                let reset = UiButton::new()
                    .label("Reset")
                    .tooltip(DOCS_ADDRESS)
                    .show(ui, theme);
                layout.register_rect("prefs.docs_address.reset", reset.rect);
                if reset.clicked() {
                    docs.reset_address();
                }
            }
        });
        if let Some(problem) = docs.error {
            inline_message(ui, problem, Tone::Danger, theme);
        }
    });
}

/// What the page says of a program that is there and may not start.
const NO_VERSION: &str = "found, but gives no version: it may not start";

/// Whether the program of `row` was asked for its version and gave none.
fn no_version(row: &ToolPathRow) -> bool {
    let asked = Tool::from_key(&row.key).is_some_and(|tool| tool.version_args().is_some());
    row.found && asked && row.version.is_none()
}

fn tools(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if ui_state.env_status.runtime == HostRuntimeKind::WebWasm {
        let note = if ui_state.in_browser_only() {
            "The browser runs its own simulator, so there are no tool paths to set here. \
             The desktop app and the command line use the tools on your computer."
        } else {
            "This page uses the tools of the computer that serves it. Set their paths there, in \
             the desktop app."
        };
        ui.label(muted_caption(note, theme));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        let label = if ui_state.env_status.probing {
            "Checking..."
        } else {
            "Detect again"
        };
        let detect = ui
            .add_enabled_ui(!ui_state.env_status.probing, |ui| {
                UiButton::new()
                    .icon(IconId::Refresh)
                    .label(label)
                    .variant(ButtonVariant::Secondary)
                    .show(ui, theme)
            })
            .inner;
        if detect.clicked() {
            ui_state.request_refresh_environment_status();
        }
        layout.register_rect("prefs.tools.detect", detect.rect);
        if let Some(name) = ui_state.workspace_name() {
            ui.label(muted_caption(
                format!("Paths set by the workspace \u{201c}{name}\u{201d} win over these."),
                theme,
            ));
        }
    });
    ui.label(muted_caption(
        "Install a tool that is not found and click Detect again, or type its path here and press Enter.",
        theme,
    ));
    ui.add_space(8.0);

    if let Some(link) = ui_state.command_line {
        ui.horizontal_wrapped(|ui| {
            ui.label(section_heading("Command line", theme));
            if link == CommandLineLink::Linked {
                ui.label(muted_caption(
                    "lunarschem-cli is linked for the terminal.",
                    theme,
                ));
                return;
            }
            let add = ui
                .add_enabled_ui(link == CommandLineLink::Missing, |ui| {
                    UiButton::new()
                        .label("Add lunarschem-cli to the terminal")
                        .variant(ButtonVariant::Secondary)
                        .show(ui, theme)
                })
                .inner;
            layout.register_rect("prefs.tools.command_line", add.rect);
            if add.clicked() {
                ui_state.command_line = Some(CommandLineLink::Linking);
                ui_state
                    .platform_requests
                    .push(PlatformRequest::LinkCommandLine);
            }
        });
        ui.add_space(8.0);
    }

    let rows = ui_state.env_status.tools.clone();
    if rows.is_empty() {
        ui.label(muted_caption("Looking for tools...", theme));
        return;
    }
    let mut browse: Option<String> = None;
    let mut set: Option<(String, Option<String>)> = None;
    for row in &rows {
        let override_path = ui_state
            .workspace_ui
            .prefs
            .tool_overrides
            .get(&row.key)
            .cloned();
        theme.card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(section_heading(&row.label, theme));
                let (text, color) = match (row.found, no_version(row)) {
                    (true, false) => ("found", theme.success),
                    (true, true) => (NO_VERSION, theme.warning),
                    (false, _) => ("not found", theme.warning),
                };
                ui.label(RichText::new(text).small().color(color));
                if let Some(version) = &row.version {
                    ui.label(muted_caption(version, theme));
                }
            });
            let in_use = match (row.path.is_empty(), &row.source) {
                (true, _) => "none".to_owned(),
                (false, Some(source)) => format!("{}  ({source})", row.path),
                (false, None) => row.path.clone(),
            };
            ui.label(
                RichText::new(in_use)
                    .font(small_mono_font_id(ui))
                    .color(theme.text_muted),
            );
            ui.horizontal_wrapped(|ui| {
                let value = override_path.clone().unwrap_or_default();
                let draft = ui_state
                    .workspace_ui
                    .tool_drafts
                    .entry(row.key.clone())
                    .or_insert_with(|| value.clone());
                let field = DraftField::new(draft, &value)
                    .width(260.0)
                    .hint("path, or empty to find it automatically")
                    .show(ui, theme);
                layout.register_rect(format!("prefs.tools.{}.path", row.key), field.response.rect);
                if field.commit {
                    set = Some((row.key.clone(), Some(draft.clone())));
                }
                let pick = UiButton::new().label("Browse...").show(ui, theme);
                layout.register_rect(format!("prefs.tools.{}.browse", row.key), pick.rect);
                if pick.clicked() {
                    browse = Some(row.key.clone());
                }
                if override_path.is_some() {
                    let reset = UiButton::new()
                        .label("Reset to automatic")
                        .tooltip("Forget this path and find the tool automatically")
                        .show(ui, theme);
                    layout.register_rect(format!("prefs.tools.{}.reset", row.key), reset.rect);
                    if reset.clicked() {
                        set = Some((row.key.clone(), None));
                    }
                }
            });
        });
        ui.add_space(4.0);
    }
    if let Some(key) = browse {
        ui_state.request_browse_tool_path(&key);
    }
    if let Some((key, path)) = set {
        ui_state.set_tool_override(&key, path);
    }
}
