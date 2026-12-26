// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the Netlist Preview panel (`SPICE | Verilog | VHDL`).

use egui::{Align, Layout, RichText, Ui};

use crate::app::LunarSchemUi;
use crate::app::types::NetlistExportFormat;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::code_view::CodeView;
use crate::components::panel::{PanelFrame, PanelView};
use crate::components::segmented::Segmented;
use crate::netlist::highlight::highlight_netlist_layout_job;
use crate::style::typography::code_font_id;

pub(crate) const VIEW: PanelView<LunarSchemUi> = PanelView {
    document: LunarSchemUi::active_document_title,
    caption,
    header_lead: |_, _, _| {},
    header_actions,
    body,
};

fn caption(ui_state: &LunarSchemUi) -> String {
    ui_state.netlist_preview.format.label().to_owned()
}

/// Copy and Export share the header only when the window is wide enough for them.
fn actions_fit_header(ui: &Ui, width: f32) -> bool {
    let font_size = egui::TextStyle::Button.resolve(ui.style()).size;
    width >= font_size * 22.0 + 50.0
}

fn header_actions(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if actions_fit_header(ui, frame.width) {
        export_and_copy(ui_state, ui, frame);
    }
}

/// Draws Export then Copy, so a right-to-left header reads `Copy | Export`.
fn export_and_copy(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let format = ui_state.netlist_preview.format;
    let export_label = format!("Export .{}", format.extension());
    let export = UiButton::new()
        .label(&export_label)
        .variant(ButtonVariant::Secondary)
        .show(ui, frame.theme);
    frame
        .layout
        .register_rect("netlist_preview.export", export.rect);
    let copy = UiButton::new()
        .label("Copy")
        .variant(ButtonVariant::Secondary)
        .show(ui, frame.theme);
    frame
        .layout
        .register_rect("netlist_preview.copy", copy.rect);

    if copy.clicked()
        && let Some(text) = ui_state.netlist_preview.text.as_ref()
        && !text.is_empty()
    {
        ui.ctx().copy_text(text.clone());
    }
    if export.clicked() {
        ui_state.request_export_netlist(format);
    }
}

/// `SPICE | Verilog | VHDL` switcher plus the format's inline toggle.
fn format_row(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let active = ui_state.netlist_preview.format;
    let mut next_format = None;
    let mut toggle_changed = false;
    ui.horizontal_wrapped(|ui| {
        let formats = Segmented::new(Some(active))
            .single_line()
            .options(
                [
                    NetlistExportFormat::Spice,
                    NetlistExportFormat::Verilog,
                    NetlistExportFormat::Vhdl,
                ]
                .map(|fmt| (fmt, fmt.label())),
            )
            .show(ui, frame.theme);
        next_format = formats.changed_from(&active).copied();
        for (fmt, resp) in &formats.options {
            frame.layout.register_rect(
                format!(
                    "netlist_preview.format.{}",
                    fmt.label().to_ascii_lowercase()
                ),
                resp.rect,
            );
        }

        match active {
            NetlistExportFormat::Spice => {
                let resp = ui.checkbox(&mut ui_state.netlist_preview.spice_lvs, "LVS");
                toggle_changed = resp.changed();
                frame
                    .layout
                    .register_rect("netlist_preview.toggle.lvs", resp.rect);
            }
            NetlistExportFormat::Verilog => {
                let resp = ui.checkbox(&mut ui_state.netlist_preview.verilog_2001, "V2001");
                toggle_changed = resp.changed();
                frame
                    .layout
                    .register_rect("netlist_preview.toggle.v2001", resp.rect);
            }
            NetlistExportFormat::Vhdl => {}
        }
    });

    if let Some(fmt) = next_format {
        ui_state.netlist_preview.format = fmt;
        ui_state.refresh_netlist_preview();
    } else if toggle_changed {
        ui_state.refresh_netlist_preview();
    }
}

fn body(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    if !actions_fit_header(ui, frame.width) {
        ui.with_layout(
            Layout::left_to_right(Align::Min).with_main_wrap(true),
            |ui| {
                export_and_copy(ui_state, ui, frame);
            },
        );
    }
    format_row(ui_state, ui, frame);
    ui.separator();

    let active_format = ui_state.netlist_preview.format;
    let display_text = ui_state
        .netlist_preview
        .text
        .as_deref()
        .unwrap_or("")
        .trim_end_matches('\n');
    let line_count = if display_text.is_empty() {
        1
    } else {
        display_text.split('\n').count()
    };

    let footer_h = ui
        .spacing()
        .interact_size
        .y
        .max(ui.text_style_height(&egui::TextStyle::Small))
        + ui.spacing().item_spacing.y;
    let body_h = (ui.available_height() - footer_h - 12.0).max(40.0);
    let code_font = code_font_id(ui);
    let job = highlight_netlist_layout_job(display_text, active_format, theme, code_font.size);
    CodeView::new("netlist_preview_scroll", code_font)
        .height(body_h)
        .show_read_only(ui, theme, display_text, Some(job));

    // Compact footer metadata row
    ui.horizontal(|ui| {
        let top_label = ui_state
            .netlist_preview
            .top_name
            .as_deref()
            .unwrap_or("design");
        let unit_count = ui_state.netlist_preview.unit_count;
        let unit_noun = active_format.unit_noun(unit_count);
        let meta = format!("{top_label} · {line_count} lines · {unit_count} {unit_noun}");
        ui.label(RichText::new(meta).small().color(theme.text_muted));

        let diag_count = ui_state.netlist_preview.diagnostic_count;
        let converters = ui_state.netlist_preview.converter_count;
        let show_converters = active_format == NetlistExportFormat::Spice && converters > 0;
        if diag_count > 0 || show_converters {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if diag_count > 0 {
                    ui.label(
                        RichText::new(format!("{diag_count} diag"))
                            .small()
                            .color(theme.danger),
                    );
                }
                if show_converters {
                    let mark = UiButton::new()
                        .label("Mark on canvas")
                        .variant(ButtonVariant::Ghost)
                        .show(ui, theme);
                    frame
                        .layout
                        .register_rect("netlist_preview.mark_converters", mark.rect);
                    if mark.clicked() {
                        ui_state.highlight_boundary_nets();
                    }
                    let noun = if converters == 1 {
                        "converter"
                    } else {
                        "converters"
                    };
                    ui.label(
                        RichText::new(format!("{converters} {noun} added"))
                            .small()
                            .color(theme.text_muted),
                    )
                    .on_hover_text(
                        "Converters between analog nets and Verilog or VHDL blocks; \
                         the netlist lists each one in its own section",
                    );
                }
            });
        }
    });
}
