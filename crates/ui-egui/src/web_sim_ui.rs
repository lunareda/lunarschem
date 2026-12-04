// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared Web simulation backend controls (`ngspice-wasm`, `sim-bridge`, `.raw`)
//! rendered in both Home → Preferences and the Workspace Setup & Log drawer when
//! `FerroSchemUi::web_sim` is enabled (hidden on Desktop).

use egui::RichText;

use crate::app::FerroSchemUi;
use crate::theme::UiTheme;
use crate::types::{ShellLayoutSnapshot, WebBridgeHealth, WebSimBackendMode};

/// Render Web simulation backend selector + Local Bridge health/token controls.
pub(crate) fn show_web_sim_backend_controls(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    id_prefix: &str,
) {
    let Some(mut cfg) = ui_state.web_sim.clone() else {
        return;
    };

    ui.add_space(6.0);
    ui.label(RichText::new("Web Simulation Backend").strong());
    let mut mode_changed = false;
    ui.horizontal_wrapped(|ui| {
        for mode in WebSimBackendMode::all() {
            let resp = ui.selectable_label(cfg.mode == mode, mode.label());
            if resp.clicked() {
                if cfg.mode != mode {
                    mode_changed = true;
                }
                cfg.mode = mode;
            }
            layout.register_rect(format!("{id_prefix}.backend.{}", mode.slug()), resp.rect);
        }
    });
    ui.label(
        RichText::new(cfg.mode.summary())
            .small()
            .color(theme.text_muted),
    );

    let mut trigger_health_test = false;
    if cfg.mode == WebSimBackendMode::LocalBridge {
        ui.add_space(4.0);
        egui::Grid::new(format!("{id_prefix}_web_bridge_grid"))
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Bridge URL:").small());
                let url_resp = ui.add(
                    egui::TextEdit::singleline(&mut cfg.bridge_url)
                        .desired_width(220.0)
                        .hint_text("http://127.0.0.1:17410"),
                );
                if url_resp.changed() {
                    cfg.bridge_health = WebBridgeHealth::Unknown;
                }
                layout.register(format!("{id_prefix}.bridge_url"));
                ui.end_row();

                ui.label(RichText::new("Bearer Token:").small());
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut cfg.bridge_token)
                            .password(true)
                            .desired_width(176.0)
                            .hint_text("Tab RAM only (never saved)"),
                    );
                    layout.register(format!("{id_prefix}.bridge_token"));
                    if !cfg.bridge_token.is_empty() && ui.small_button("Clear").clicked() {
                        cfg.bridge_token.clear();
                    }
                });
                ui.end_row();
            });

        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Test Health").clicked() {
                trigger_health_test = true;
            }
            layout.register(format!("{id_prefix}.bridge_test"));

            let (status_text, status_color) = match &cfg.bridge_health {
                WebBridgeHealth::Unknown => ("Not tested".to_owned(), theme.text_muted),
                WebBridgeHealth::Checking => ("Checking /health...".to_owned(), theme.accent),
                WebBridgeHealth::Connected { version } => {
                    (format!("Connected ({version})"), theme.accent)
                }
                WebBridgeHealth::Failed { message } => (format!("Failed: {message}"), theme.danger),
            };
            ui.label(RichText::new(status_text).small().color(status_color));
        });
        ui.label(
            RichText::new(
                "Run `ferroschem-cli sim-bridge` locally and paste its printed token. Token stays in tab RAM only.",
            )
            .small()
            .color(theme.text_muted),
        );
    }

    ui_state.web_sim = Some(cfg);
    if mode_changed {
        ui_state.last_command_error = None;
    }
    if trigger_health_test {
        ui_state.request_test_sim_bridge();
    }
}
