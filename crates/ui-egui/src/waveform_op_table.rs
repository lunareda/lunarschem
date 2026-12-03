// SPDX-License-Identifier: GPL-3.0-or-later
//! Searchable, grouped DC Operating Point (`.op`) table view for FerroWave.

use egui::{Align, Layout, RichText};
use ferroschem_waveform::{Plot, Signal, SignalData, format_si};

use crate::app::FerroSchemUi;
use crate::theme::UiTheme;
use crate::types::ShellLayoutSnapshot;

/// Render a searchable, grouped DC Operating Point (`.op`) table with schematic highlight.
pub(crate) fn show_op_table_view(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    plot: &Plot,
) {
    let mut voltages: Vec<&Signal> = Vec::new();
    let mut currents: Vec<&Signal> = Vec::new();
    let mut others: Vec<&Signal> = Vec::new();

    let query = ui_state.waveform_ui.op_filter.trim().to_ascii_lowercase();
    for sig in &plot.signals {
        if !query.is_empty() && !sig.name.to_ascii_lowercase().contains(&query) {
            continue;
        }
        let lower = sig.name.to_ascii_lowercase();
        if lower.starts_with("v(") {
            voltages.push(sig);
        } else if lower.starts_with("i(") || (lower.starts_with('@') && lower.contains("[i")) {
            currents.push(sig);
        } else if sig.name != "op" && !sig.name.eq_ignore_ascii_case("sweep") {
            others.push(sig);
        }
    }

    let total_shown = voltages.len() + currents.len() + others.len();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("DC Operating Point")
                .strong()
                .color(theme.text_primary),
        );
        ui.label(
            RichText::new(format!("({total_shown} signals)"))
                .small()
                .color(theme.text_muted),
        );
        ui.separator();
        ui.add(
            egui::TextEdit::singleline(&mut ui_state.waveform_ui.op_filter)
                .hint_text("Filter nodes / devices...")
                .desired_width(160.0),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .small_button("Plot Lines")
                .on_hover_text("View DC levels as horizontal reference lines")
                .clicked()
            {
                ui_state.waveform_ui.op_show_as_plot = true;
            }
            layout.register("waveform.op.plot_lines");
        });
    });
    ui.separator();

    egui::ScrollArea::vertical()
        .id_salt("waveform_op_table_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut select_net: Option<String> = None;
            render_op_group(
                ui,
                theme,
                "Node Voltages",
                &voltages,
                true,
                ui_state.selected_net.as_deref(),
                &mut select_net,
            );
            render_op_group(
                ui,
                theme,
                "Branch & Device Currents",
                &currents,
                false,
                None,
                &mut select_net,
            );
            render_op_group(
                ui,
                theme,
                "Power & Other Quantities",
                &others,
                false,
                None,
                &mut select_net,
            );

            if total_shown == 0 {
                ui.label(
                    RichText::new("No matching operating-point quantities.")
                        .small()
                        .color(theme.text_muted),
                );
            }
            if let Some(net) = select_net {
                ui_state.select_net(Some(net));
            }
        });
}

fn render_op_group(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    heading: &str,
    signals: &[&Signal],
    clickable_net: bool,
    selected_net: Option<&str>,
    select_net: &mut Option<String>,
) {
    if signals.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.label(RichText::new(heading).strong().small().color(theme.accent));
    egui::Grid::new(heading)
        .num_columns(2)
        .striped(true)
        .min_col_width(120.0)
        .spacing([18.0, 4.0])
        .show(ui, |ui| {
            for sig in signals {
                let net_name = if clickable_net {
                    sig.name
                        .strip_prefix("v(")
                        .or_else(|| sig.name.strip_prefix("V("))
                        .and_then(|s| s.strip_suffix(')'))
                } else {
                    None
                };
                let is_sel = net_name
                    .is_some_and(|n| selected_net.is_some_and(|s| s.eq_ignore_ascii_case(n)));
                if let Some(net) = net_name {
                    if ui
                        .selectable_label(is_sel, RichText::new(&sig.name).monospace())
                        .on_hover_text("Click to highlight net on schematic")
                        .clicked()
                    {
                        *select_net = Some(net.to_owned());
                    }
                } else {
                    ui.label(
                        RichText::new(&sig.name)
                            .monospace()
                            .color(theme.text_primary),
                    );
                }

                let val_text = match &sig.data {
                    SignalData::Real(vs) => vs
                        .first()
                        .map_or_else(|| "—".to_owned(), |&v| format_si(v, &sig.unit, 4)),
                    SignalData::Complex(cs) => cs.first().map_or_else(
                        || "—".to_owned(),
                        |c| format!("{:.2} dB / {:.1}°", c.magnitude_db(), c.phase_deg()),
                    ),
                    SignalData::Digital(_) => sig
                        .data
                        .real_at(0)
                        .map_or_else(|| "—".to_owned(), |v| format!("{v:.0}")),
                };
                ui.label(
                    RichText::new(val_text)
                        .monospace()
                        .color(theme.text_primary),
                );
                ui.end_row();
            }
        });
}
