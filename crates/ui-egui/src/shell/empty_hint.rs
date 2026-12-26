// SPDX-License-Identifier: GPL-3.0-or-later
//! A small card in the middle of an empty document with the first three
//! things to do, each with its shortcut. It goes away with the first object,
//! takes clicks only on its own buttons, and a setting turns it off.

use egui::{Id, Rect, RichText};
use lunarschem_core::Document;

use crate::app::types::{ActiveTool, AppView, HomeSection};
use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::components::button::UiButton;
use crate::components::overlay::Overlay;
use crate::shell::tool_actions::run;
use crate::shell::tools::tool;
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;
use crate::style::typography::muted_caption;

/// The tools offered first, by document kind.
const SCHEMATIC_FIRST: &[&str] = &["tool.components", "tool.wire"];
const SYMBOL_FIRST: &[&str] = &["draw.pin", "draw.line", "draw.rect"];

/// True while the document has nothing drawn in it.
#[must_use]
pub(crate) fn document_is_empty(doc: &Document) -> bool {
    match doc {
        Document::Schematic(sch) => {
            sch.wires.is_empty() && sch.instances.is_empty() && sch.graphics.is_empty()
        }
        Document::Symbol(sym) => sym.pins.is_empty() && sym.graphics.is_empty(),
    }
}

pub(crate) fn show_empty_canvas_hint(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let quiet = ui_state.active_tool == ActiveTool::Select
        && !ui_state.component_picker.open
        && !ui_state.command_palette_open
        && !ui_state.preferences_open
        && ui_state.paste_tool.is_none();
    if !ui_state.empty_canvas_hint
        || ui_state.view != AppView::Workspace
        || !quiet
        || !document_is_empty(&ui_state.session.document)
    {
        return;
    }
    let schematic = ui_state.session.document.as_schematic().is_some();
    let ids = if schematic {
        SCHEMATIC_FIRST
    } else {
        SYMBOL_FIRST
    };
    let safe_bottom =
        (canvas_rect.bottom() - ui_state.keyboard_inset).max(canvas_rect.top() + 80.0);
    let safe_rect = Rect::from_min_max(
        canvas_rect.min,
        egui::pos2(canvas_rect.right(), safe_bottom),
    );
    let max_content_w = (safe_rect.width() - 36.0).clamp(200.0, 460.0);
    let phone = crate::shell::phone::is_phone(ctx);

    let mut picked = None;
    let mut open_examples = false;
    let mut open_file = false;
    let hint = Overlay::centred(Id::new("empty_canvas_hint"), safe_rect).under_panels();
    let shown = hint.show(ctx, theme, |ui| {
        ui.set_max_width(max_content_w);
        ui.vertical_centered(|ui| {
            let heading = if schematic {
                "This schematic is empty"
            } else {
                "This symbol is empty"
            };
            ui.label(RichText::new(heading).color(theme.text_muted));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for t in ids.iter().filter_map(|id| tool(id)) {
                    let label = if t.id == "tool.components" {
                        "Place part"
                    } else {
                        t.label
                    };
                    let text = t.tooltip(label);
                    let mut button = UiButton::new().label(&text);
                    if let Some(icon) = t.icon {
                        button = button.icon(icon);
                    }
                    let response = button.show(ui, theme);
                    if response.clicked() {
                        picked = Some(t);
                    }
                    layout.register_rect(format!("canvas.hint.{}", t.id), response.rect);
                }
                if schematic {
                    let examples_resp = UiButton::new()
                        .icon(IconId::FileText)
                        .label("Open examples")
                        .tooltip("Browse built-in examples on Home")
                        .show(ui, theme);
                    if examples_resp.clicked() {
                        open_examples = true;
                    }
                    layout.register_rect("canvas.hint.examples", examples_resp.rect);

                    let open_resp = UiButton::new()
                        .icon(IconId::Upload)
                        .label("Open file...")
                        .tooltip(
                            "Open a schematic, symbol, layout, waveform, Verilog or model file",
                        )
                        .show(ui, theme);
                    if open_resp.clicked() {
                        open_file = true;
                    }
                    layout.register_rect("canvas.hint.open_file", open_resp.rect);
                }
            });
            if schematic && !phone {
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(muted_caption(
                        "R Resistor · C Cap · V Source · G Ground · W Wire · S SPICE · ? Shortcuts",
                        theme,
                    ))
                    .wrap(),
                );
            }
        });
    });
    layout.register_rect("canvas.hint", shown.rect);
    if let Some(t) = picked {
        run(ui_state, ctx, t);
    }
    if open_examples {
        ui_state.home_section = HomeSection::Examples;
        ui_state.view = AppView::Home;
    }
    if open_file {
        ui_state.request_open_file();
    }
}
