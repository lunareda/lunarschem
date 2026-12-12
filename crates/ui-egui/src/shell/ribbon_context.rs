// SPDX-License-Identifier: GPL-3.0-or-later
//! The thin strip under the quick bar with the options of the active tool and
//! readouts that matter now. Nothing shows while nothing applies.

use egui::{RichText, Ui};

use crate::app::FerroSchemUi;
use crate::app::types::{ActiveTool, ShellLayoutSnapshot};
use crate::canvas::draw::show_draw_tool_options;
use crate::components::button::UiButton;
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;

/// Whether the strip has anything to show.
#[must_use]
pub(super) fn has_context(ui_state: &FerroSchemUi) -> bool {
    matches!(
        ui_state.active_tool,
        ActiveTool::Wire
            | ActiveTool::Place
            | ActiveTool::Paste
            | ActiveTool::Move
            | ActiveTool::DrawPin
            | ActiveTool::DrawLine
            | ActiveTool::DrawRect
            | ActiveTool::DrawArc
            | ActiveTool::DrawPolygon
            | ActiveTool::DrawText
    ) || !ui_state.session.hier_path().is_empty()
        || !ui_state.session.highlighted_nets().is_empty()
        || ui_state.erc_panel.counts().is_some()
}

pub(super) fn show_context(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let muted = |text: String| RichText::new(text).small().color(theme.text_muted);
    match ui_state.active_tool {
        ActiveTool::Wire => {
            let response = ui
                .small_button(ui_state.wire_draw.elbow.short_label())
                .on_hover_text("Flip Manhattan elbow [Space]");
            if response.clicked() {
                ui_state.wire_draw.elbow = ui_state.wire_draw.elbow.toggle();
                ui_state.wire_draw.elbow_locked = true;
            }
            layout.register_rect("ribbon.wire.elbow", response.rect);
        }
        ActiveTool::Place => show_place_options(ui, ui_state, theme, layout),
        ActiveTool::Paste | ActiveTool::Move => {
            ui.label(muted("R rotate, X or Y mirror, Esc cancel".to_owned()));
        }
        ActiveTool::DrawPin
        | ActiveTool::DrawLine
        | ActiveTool::DrawRect
        | ActiveTool::DrawArc
        | ActiveTool::DrawPolygon
        | ActiveTool::DrawText => show_draw_tool_options(ui_state, ui, theme),
        _ => {}
    }
    let path = ui_state.session.hier_path();
    if !path.is_empty() {
        ui.label(muted(format!("Path: {path}")));
        let ascend = UiButton::new()
            .icon(IconId::Ascend)
            .tooltip("Ascend to parent")
            .show(ui, theme);
        if ascend.clicked() {
            let _ = ui_state.ascend_hierarchy();
        }
        layout.register_rect("ribbon.inspect.path", ascend.rect);
    }
    let highlighted = ui_state.session.highlighted_nets().len();
    if highlighted > 0 {
        ui.label(muted(format!("{highlighted} highlighted")));
        let clear = ui
            .small_button("Clear")
            .on_hover_text("Clear all highlighted nets [Shift+K]");
        if clear.clicked() {
            ui_state.clear_highlighted_nets();
        }
        layout.register_rect("ribbon.inspect.clear_highlight", clear.rect);
    }
    if let Some((errors, warnings)) = ui_state.erc_panel.counts() {
        let text = if errors + warnings == 0 {
            "ERC OK".to_owned()
        } else {
            format!("ERC {errors}E/{warnings}W")
        };
        let response = ui.label(muted(text));
        layout.register_rect("toolbar.context.erc", response.rect);
    }
}

fn show_place_options(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let mut symbols: Vec<String> = ui_state
        .session
        .library
        .symbol_names()
        .into_iter()
        .take(5)
        .map(str::to_owned)
        .collect();
    if symbols.is_empty() {
        symbols = ferroschem_engine::builtin_fundamentals()
            .entries
            .iter()
            .take(5)
            .map(|e| e.id.clone())
            .collect();
    }
    let current = ui_state.place_tool.symbol.clone();
    if !current.is_empty() && !symbols.contains(&current) {
        symbols.insert(0, current);
    }
    for sym_key in symbols {
        let short = sym_key.rsplit('/').next().unwrap_or(sym_key.as_str());
        let active = ui_state.place_tool.symbol == sym_key;
        let response = ui.selectable_label(active, short);
        if response.clicked() {
            ui_state.place_tool.symbol = sym_key.clone();
            ui_state.place_tool.prop_overrides.clear();
        }
        layout.register_rect(format!("ribbon.place.sym.{sym_key}"), response.rect);
    }
    ui.label(
        RichText::new(format!(
            "{}°{}",
            ui_state.place_tool.rot.degrees(),
            if ui_state.place_tool.flip { " F" } else { "" }
        ))
        .small()
        .color(theme.text_muted),
    );
}
