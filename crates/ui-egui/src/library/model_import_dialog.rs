// SPDX-License-Identifier: GPL-3.0-or-later
//! The Import Model File dialog: what the file holds, what has to change for
//! ngspice, the pin order, a test run, and a review before anything is added.

use egui::{Context, Id, RichText, ScrollArea, Ui};
use lunarschem_sim::install_guide::{
    NGSPICE_DOWNLOAD_PAGE, NGSPICE_PATH_HINT, ngspice_install_steps,
};
use serde_json::Value;

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::select::Select;
use crate::library::model_import::{ModelImportState, ModelTest, PIN_ROLES};
use crate::library::model_includes::includes_section;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title, section_heading};

/// How many findings of one kind are listed before the rest are counted.
const LIST_LIMIT: usize = 6;

/// Draw the dialog while a model file is open, and act on its buttons.
pub(crate) fn show_model_import(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.model_import.is_open() {
        return;
    }
    let enter = std::mem::take(&mut ui_state.dialog_enter);
    let usable = file_usable(&ui_state.model_import);
    let reviewed = ui_state.model_import.preview.is_some();
    let primary = if reviewed {
        DialogButton::id("Import", "modal.model_import.apply")
    } else {
        DialogButton::id("Review Import", "modal.model_import.review")
    };
    let error = ui_state.model_import.error.clone();
    let mut dialog = Dialog::new(
        primary,
        DialogButton::id("Cancel", "modal.model_import.cancel"),
    )
    .error(error.as_deref())
    .enter(enter && usable);
    let testing = matches!(ui_state.model_import.test, ModelTest::Running { .. });
    if usable && !testing {
        dialog = dialog.extra(DialogButton::id("Test Model", "modal.model_import.test"));
    }
    let state = &mut ui_state.model_import;
    let outcome = dialog.show_modal(ctx, theme, Id::new("model_import_modal"), layout, |ui| {
        body(ui, state, theme);
    });
    if ui_state.model_import.includes.action.is_some() {
        ui_state.handle_model_include_action();
        ctx.request_repaint();
    }
    match outcome {
        Some(DialogOutcome::Primary) if !usable => {
            ui_state.model_import.error =
                Some("This file cannot be imported; see the lines listed above".into());
        }
        Some(DialogOutcome::Primary) if reviewed => ui_state.apply_model_import(),
        Some(DialogOutcome::Primary) => ui_state.preview_model_import(),
        Some(DialogOutcome::Cancel) => ui_state.close_model_import(),
        Some(DialogOutcome::Extra) => ui_state.start_model_test(),
        None => return,
    }
    ctx.request_repaint();
}

/// The chosen file can be imported once its approximate changes are allowed.
fn file_usable(state: &ModelImportState) -> bool {
    let Some(file) = state.current_file() else {
        return false;
    };
    let safe = file.get("usable").and_then(Value::as_bool) == Some(true);
    let needs_ok = file.get("needs_approval").and_then(Value::as_bool) == Some(true)
        && required_approximate(file);
    safe && !state.entries().is_empty() && (!needs_ok || state.approve_all)
}

/// Some approximate change must be made for ngspice to read the file at all.
fn required_approximate(file: &Value) -> bool {
    conversions(file).iter().any(|c| {
        c.get("kind").and_then(Value::as_str) == Some("approximate")
            && c.get("required").and_then(Value::as_bool) == Some(true)
    })
}

fn conversions(file: &Value) -> &[Value] {
    file.get("conversions")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn body(ui: &mut Ui, state: &mut ModelImportState, theme: &UiTheme) {
    ui.label(panel_title("Import Model File", theme));
    ui.label(muted_caption(state.file_name.clone(), theme));
    ui.separator();
    ScrollArea::vertical()
        .max_height(ui.ctx().screen_rect().height() * 0.6)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            choose_model(ui, state, theme);
            license(ui, state, theme);
            findings(ui, state, theme);
            includes_section(ui, state, theme);
            changes(ui, state, theme);
            pins(ui, state, theme);
            test_result(ui, state, theme);
            preview(ui, state, theme);
        });
}

fn choose_model(ui: &mut Ui, state: &mut ModelImportState, theme: &UiTheme) {
    let names: Vec<String> = state
        .files()
        .iter()
        .map(|f| text(f, "file_name").to_owned())
        .collect();
    if names.len() > 1 {
        let mut file = state.file;
        let picked = Select::new("model_import.file", &mut file)
            .options(names.into_iter().enumerate())
            .show(ui);
        if picked.changed {
            state.pick_file(file);
        }
    }
    let sections: Vec<String> = state
        .current_file()
        .and_then(|f| f.get("lib_sections"))
        .and_then(Value::as_array)
        .map(|s| {
            s.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if sections.len() > 1 {
        ui.horizontal(|ui| {
            ui.label("Section");
            let mut section = state.section.clone();
            let picked = Select::new("model_import.section", &mut section)
                .options(sections.into_iter().map(|s| (Some(s.clone()), s)))
                .show(ui);
            if picked.changed {
                state.section = section;
                state.preview = None;
                state.test = ModelTest::NotRun;
            }
        });
    }
    let labels: Vec<String> = state
        .entries()
        .iter()
        .map(|e| {
            let kind = text(e, "part_kind").replace('_', " ");
            let label = format!("{}  ·  {kind}", text(e, "name"));
            // Only a subcircuit names its pins in the file.
            match e.get("pins").and_then(Value::as_array).map_or(0, Vec::len) {
                0 => label,
                1 => format!("{label}  ·  1 pin"),
                pins => format!("{label}  ·  {pins} pins"),
            }
        })
        .collect();
    if labels.is_empty() {
        ui.label(RichText::new("No models found in this file").color(theme.danger));
        return;
    }
    let count = labels.len();
    ui.horizontal(|ui| {
        ui.label("Model");
        let mut entry = state.entry;
        let picked = Select::new(("model_import.entry", state.file), &mut entry)
            .options(labels.into_iter().enumerate())
            .show(ui);
        if picked.changed {
            state.pick_entry(entry);
        }
    });
    if count > 1
        && ui
            .checkbox(
                &mut state.all_entries,
                format!("Import all {count} models in this file"),
            )
            .changed()
    {
        state.preview = None;
    }
}

fn license(ui: &mut Ui, state: &ModelImportState, theme: &UiTheme) {
    let Some(file) = state.current_file() else {
        return;
    };
    let lic = file.get("license").cloned().unwrap_or(Value::Null);
    let line = match text(&lic, "class") {
        "open" => format!(
            "License: {}. It may be shared and committed.",
            text(&lic, "id")
        ),
        "vendor_terms" => "License: the maker's own terms. Use it here, but it is not shared or \
                           committed for you."
            .to_owned(),
        _ => "License: none found. Treated as not shareable.".to_owned(),
    };
    ui.add_space(4.0);
    ui.label(muted_caption(line, theme));
}

fn findings(ui: &mut Ui, state: &ModelImportState, theme: &UiTheme) {
    let Some(file) = state.current_file() else {
        return;
    };
    if let Some(err) = file.get("error").and_then(Value::as_str) {
        ui.label(RichText::new(err).color(theme.danger));
        return;
    }
    let issues: Vec<&Value> = file
        .get("issues")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|i| matches!(text(i, "severity"), "refused" | "warning"))
                .collect()
        })
        .unwrap_or_default();
    if issues.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.label(section_heading("Problems", theme));
    for issue in issues.iter().take(LIST_LIMIT) {
        let color = if text(issue, "severity") == "refused" {
            theme.danger
        } else {
            theme.warning
        };
        let line = issue.get("line").and_then(Value::as_u64).unwrap_or(0);
        ui.label(RichText::new(format!("Line {line}: {}", text(issue, "message"))).color(color));
    }
    more(ui, issues.len(), theme);
}

fn changes(ui: &mut Ui, state: &mut ModelImportState, theme: &UiTheme) {
    let Some(file) = state.current_file() else {
        return;
    };
    let list = conversions(file);
    if list.is_empty() {
        return;
    }
    let approximate: Vec<String> = list
        .iter()
        .filter(|c| text(c, "kind") == "approximate")
        .map(|c| {
            let line = c.get("line").and_then(Value::as_u64).unwrap_or(0);
            format!("Line {line}: {}", text(c, "message"))
        })
        .collect();
    let exact = list.len() - approximate.len();
    ui.add_space(6.0);
    ui.label(section_heading("Changes for ngspice", theme));
    if exact > 0 {
        ui.label(muted_caption(
            format!(
                "{exact} line{} rewritten with the same behaviour. The original file is kept.",
                if exact == 1 { "" } else { "s" }
            ),
            theme,
        ));
    }
    if approximate.is_empty() {
        return;
    }
    for line in approximate.iter().take(LIST_LIMIT) {
        ui.label(RichText::new(line).color(theme.warning));
    }
    more(ui, approximate.len(), theme);
    if ui
        .checkbox(
            &mut state.approve_all,
            "Allow these changes (behaviour may differ slightly)",
        )
        .changed()
    {
        state.preview = None;
        state.test = ModelTest::NotRun;
    }
}

fn pins(ui: &mut Ui, state: &mut ModelImportState, theme: &UiTheme) {
    if !state.entry_is_subckt() {
        return;
    }
    let pins: Vec<(String, String)> = state
        .current_entry()
        .and_then(|e| e.get("pins"))
        .and_then(Value::as_array)
        .map(|p| {
            p.iter()
                .map(|p| {
                    (
                        text(p, "name").to_owned(),
                        text(p, "description").to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    ui.add_space(6.0);
    ui.label(section_heading("Pin order", theme));
    ui.label(muted_caption(
        "Check what each pin does, in the order the file lists them.",
        theme,
    ));
    let mut changed = false;
    for (index, (name, description)) in pins.iter().enumerate() {
        let Some(role) = state.roles.get_mut(index) else {
            break;
        };
        ui.horizontal(|ui| {
            let label = if description.is_empty() {
                format!("{}. {name}", index + 1)
            } else {
                format!("{}. {name} ({description})", index + 1)
            };
            ui.label(label);
            let picked = Select::new(("model_import.role", index), role)
                .options(
                    PIN_ROLES
                        .iter()
                        .map(|(slug, label)| ((*slug).to_owned(), *label)),
                )
                .width(150.0)
                .show(ui);
            changed |= picked.changed;
        });
    }
    if changed {
        state.preview = None;
        state.test = ModelTest::NotRun;
    }
}

fn test_result(ui: &mut Ui, state: &ModelImportState, theme: &UiTheme) {
    let (line, color) = match &state.test {
        ModelTest::NotRun => return,
        ModelTest::Running { .. } => ("Testing the model in a small circuit...".to_owned(), None),
        ModelTest::Failed(e) => (format!("The test could not run: {e}"), Some(theme.danger)),
        ModelTest::NgspiceMissing => {
            ngspice_install_guide(ui, theme);
            return;
        }
        ModelTest::Done(verdict) => {
            let passed = verdict.get("passed").and_then(Value::as_bool) == Some(true);
            ui.add_space(6.0);
            ui.label(section_heading("Test", theme));
            let checks = verdict
                .get("checks")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice);
            for check in checks {
                let ok = check.get("passed").and_then(Value::as_bool) == Some(true);
                let mark = if ok { "Passed" } else { "Failed" };
                let color = if ok { theme.success } else { theme.danger };
                ui.label(
                    RichText::new(format!(
                        "{mark}: {} ({})",
                        text(check, "name"),
                        text(check, "detail")
                    ))
                    .color(color),
                );
            }
            let errors = verdict
                .get("errors")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice);
            let causes = verdict
                .get("causes")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice);
            for cause in causes.iter().take(3).filter_map(Value::as_str) {
                ui.label(RichText::new(cause).color(theme.danger));
            }
            for err in errors.iter().take(3).filter_map(Value::as_str) {
                ui.label(RichText::new(err).color(theme.danger));
            }
            if passed {
                (
                    "The model works in a test circuit.".to_owned(),
                    Some(theme.success),
                )
            } else {
                (
                    "The model did not behave as expected. You can still import it.".to_owned(),
                    Some(theme.warning),
                )
            }
        }
    };
    ui.add_space(4.0);
    let mut rich = RichText::new(line);
    if let Some(color) = color {
        rich = rich.color(color);
    }
    ui.label(rich);
}

/// Steps for installing ngspice on this computer, shown in place of the test
/// result when the test could not start.
fn ngspice_install_guide(ui: &mut Ui, theme: &UiTheme) {
    ui.add_space(6.0);
    ui.label(section_heading("ngspice is not installed", theme));
    ui.label(
        "The test runs the model in ngspice on this computer, and ngspice was not found. \
         To install it:",
    );
    for (i, step) in ngspice_install_steps(std::env::consts::OS)
        .iter()
        .enumerate()
    {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{}. {}", i + 1, step.text));
            if let Some(command) = step.command {
                ui.label(RichText::new(command).monospace());
            }
        });
    }
    ui.hyperlink_to("ngspice download page", NGSPICE_DOWNLOAD_PAGE);
    ui.label(muted_caption(NGSPICE_PATH_HINT, theme));
    ui.label(muted_caption(
        "You can still import the model without the test.",
        theme,
    ));
}

fn preview(ui: &mut Ui, state: &ModelImportState, theme: &UiTheme) {
    let Some(preview) = &state.preview else {
        return;
    };
    ui.add_space(6.0);
    ui.label(section_heading("Will be added", theme));
    let symbols = preview
        .get("symbols")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for symbol in symbols.iter().take(LIST_LIMIT * 2) {
        ui.label(format!(
            "{}  →  {}",
            text(symbol, "model_name"),
            text(symbol, "id")
        ));
    }
    if symbols.len() > LIST_LIMIT * 2 {
        ui.label(muted_caption(
            format!("and {} more", symbols.len() - LIST_LIMIT * 2),
            theme,
        ));
    }
    let notes = preview
        .get("notes")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for note in notes.iter().take(LIST_LIMIT).filter_map(Value::as_str) {
        ui.label(muted_caption(note.to_owned(), theme));
    }
    ui.label(muted_caption(
        "Nothing is changed until you press Import. Imported parts appear under Downloaded.",
        theme,
    ));
}

fn more(ui: &mut Ui, total: usize, theme: &UiTheme) {
    if total > LIST_LIMIT {
        ui.label(muted_caption(
            format!("and {} more", total - LIST_LIMIT),
            theme,
        ));
    }
}
