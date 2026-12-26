// SPDX-License-Identifier: GPL-3.0-or-later
//! Making a subcircuit from the selected parts, with a small dialog for its name, and dissolving one.

use egui::{Context, Id};
use lunarschem_core::SymbolResolver;
use serde_json::{Value, json};

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::form::Form;
use crate::components::text_access::select_text;
use crate::components::toast::Severity;
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title};

/// The question for the name of a new subcircuit.
#[derive(Debug, Clone, Default)]
pub struct SubcircuitDialog {
    pub name: String,
    /// Why the last try did not work.
    pub error: Option<String>,
    /// The name field has got the focus, with the name selected.
    focused: bool,
}

impl LunarSchemUi {
    pub fn open_subcircuit_dialog(&mut self) {
        let resolver = self.session.resolver();
        let free = |name: &String| {
            let mut files = ["sym", "lsym", "fsym"]
                .iter()
                .map(|kind| format!("{name}.{kind}"));
            files.all(|file| resolver.resolve_symbol(&file).is_none())
        };
        let names = (1..1000).map(|n| format!("block{n}"));
        self.subcircuit_dialog = Some(SubcircuitDialog {
            name: names.into_iter().find(free).unwrap_or_default(),
            ..SubcircuitDialog::default()
        });
    }

    /// Run one of the two commands and show the sheet as it is then.
    ///
    /// # Errors
    /// The reason why the selection cannot be moved.
    fn change_subcircuit(&mut self, command: &str, params: &Value) -> Result<(), String> {
        let done = self.session.execute(command, params);
        let done = done.map_err(|e| match e {
            lunarschem_engine::EngineError::InvalidParams(why) => why,
            other => other.to_string(),
        })?;
        self.reset_transient_state();
        self.sync_from_revision();
        self.bring_selection_in_view();
        for warning in done["warnings"].as_array().into_iter().flatten() {
            if let Some(text) = warning.as_str() {
                self.toasts.push(Severity::Warning, text);
            }
        }
        Ok(())
    }

    /// Put the parts inside the selected subcircuit in its place.
    pub fn dissolve_subcircuit(&mut self) {
        if let Err(why) = self.change_subcircuit("sch.subcircuit.dissolve", &json!({})) {
            self.report_error(why);
        }
    }
}

pub(crate) fn show_subcircuit_dialog(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(mut dialog) = ui_state.subcircuit_dialog.take() else {
        return;
    };
    let enter = std::mem::take(&mut ui_state.dialog_enter);
    let parts = ui_state.session.selected_parts();
    let own = ui_state.session.document_name.as_deref();
    let xschem = own.is_some_and(|name| name.to_ascii_lowercase().ends_with(".sch"));
    let mut field = None;
    let error = dialog.error.clone();
    let outcome = Dialog::new(
        DialogButton::id("Make Subcircuit", "modal.subcircuit.confirm"),
        DialogButton::id("Cancel", "modal.subcircuit.cancel"),
    )
    .error(error.as_deref())
    .enter(enter)
    .show_modal(ctx, theme, Id::new("subcircuit_modal"), layout, |ui| {
        let title = match parts {
            1 => "Subcircuit from 1 Part".to_owned(),
            n => format!("Subcircuit from {n} Parts"),
        };
        ui.label(panel_title(&title, theme));
        ui.separator();
        Form::new("subcircuit_form").show(ui, |form| {
            let response = form.text("Name", &mut dialog.name);
            if !std::mem::replace(&mut dialog.focused, true) {
                // The proposed name is selected, so that typing replaces it.
                let end = dialog.name.chars().count();
                select_text(form.ui().ctx(), response.id, 0, end);
                response.request_focus();
            }
            if response.changed() {
                dialog.error = None;
            }
            field = Some(response.rect);
        });
        let (sheet, symbol) = if xschem {
            ("sch", "sym")
        } else {
            ("lsch", "lsym")
        };
        let name = dialog.name.trim();
        let files = format!("Saving writes {name}.{sheet} and {name}.{symbol} beside this file.");
        ui.label(muted_caption(files, theme));
    });
    if let Some(rect) = field {
        layout.register_rect("modal.subcircuit.name", rect);
    }
    // Read after the field, which may have got the last letters together with Enter.
    let name = dialog.name.trim().to_owned();
    match outcome {
        Some(DialogOutcome::Primary) if !name.is_empty() => {
            let made = ui_state.change_subcircuit("sch.subcircuit.make", &json!({ "name": name }));
            if let Err(why) = made {
                dialog.error = Some(why);
                // Enter left the field; back to it for another name.
                dialog.focused = false;
                ui_state.subcircuit_dialog = Some(dialog);
            }
        }
        Some(DialogOutcome::Primary) => {
            dialog.error = Some("Give the subcircuit a name".to_owned());
            dialog.focused = false;
            ui_state.subcircuit_dialog = Some(dialog);
        }
        Some(DialogOutcome::Cancel) => {}
        _ => ui_state.subcircuit_dialog = Some(dialog),
    }
}
