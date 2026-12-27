// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared Web simulation backend controls (`ngspice-wasm`, `sim-bridge`, `.raw`)
//! rendered in both Home → Preferences and the Workspace Setup & Log drawer when
//! `LunarSchemUi::web_sim` is enabled (hidden on Desktop).

use egui::RichText;

use crate::app::LunarSchemUi;
use crate::app::docs::DocsPage;
use crate::app::types::{ShellLayoutSnapshot, WebBridgeHealth, WebSimBackendMode};
use crate::components::segmented::Segmented;
use crate::components::text_access::AcceptSetValue;
use crate::style::theme::UiTheme;

/// Render Web simulation backend selector + Local Bridge health/token controls.
pub(crate) fn show_web_sim_backend_controls(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    id_prefix: &str,
) {
    let Some(mut cfg) = ui_state.web_sim.clone() else {
        return;
    };

    ui.add_space(6.0);
    ui.label(crate::style::typography::section_heading(
        "Web Simulation Backend",
        theme,
    ));
    if cfg.served {
        let (text, color) = match &cfg.bridge_health {
            WebBridgeHealth::Failed { message } => (message.clone(), theme.danger),
            WebBridgeHealth::Connected { version } => (
                format!("Runs on the computer that serves this page ({version})."),
                theme.text_muted,
            ),
            _ => (
                "Runs on the computer that serves this page.".to_owned(),
                theme.text_muted,
            ),
        };
        ui.label(RichText::new(text).small().color(color));
        return;
    }
    let mut mode_changed = false;
    let modes = Segmented::new(Some(cfg.mode))
        .options(
            WebSimBackendMode::all()
                .into_iter()
                .map(|mode| (mode, mode.label())),
        )
        .show(ui, theme);
    if let Some(mode) = modes.picked {
        mode_changed = cfg.mode != mode;
        cfg.mode = mode;
    }
    for (mode, resp) in &modes.options {
        layout.register_rect(format!("{id_prefix}.backend.{}", mode.slug()), resp.rect);
    }
    ui.label(
        RichText::new(cfg.mode.summary())
            .small()
            .color(theme.text_muted),
    );

    let mut trigger_health_test = false;
    if cfg.mode == WebSimBackendMode::LocalBridge {
        ui.add_space(4.0);
        let row_w = ui.available_width();
        let url_w = (row_w - 118.0).clamp(140.0, 250.0);
        let tok_w = if cfg.bridge_token.is_empty() {
            url_w
        } else {
            (url_w - 52.0).clamp(120.0, 210.0)
        };
        egui::Grid::new(format!("{id_prefix}_web_bridge_grid"))
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label("Bridge URL:");
                let url_resp = ui
                    .add(
                        egui::TextEdit::singleline(&mut cfg.bridge_url)
                            .margin(crate::style::INPUT_MARGIN)
                            .desired_width(url_w)
                            .hint_text("http://127.0.0.1:17410"),
                    )
                    .accept_set_value(ui, &mut cfg.bridge_url);
                if url_resp.changed() {
                    cfg.bridge_health = WebBridgeHealth::Unknown;
                }
                layout.register(format!("{id_prefix}.bridge_url"));
                ui.end_row();

                ui.label("Bearer Token:");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut cfg.bridge_token)
                            .margin(crate::style::INPUT_MARGIN)
                            .password(true)
                            .desired_width(tok_w)
                            .hint_text("Session RAM only"),
                    )
                    .accept_set_value(ui, &mut cfg.bridge_token);
                    layout.register(format!("{id_prefix}.bridge_token"));
                    if !cfg.bridge_token.is_empty() && ui.small_button("Clear").clicked() {
                        cfg.bridge_token.clear();
                    }
                });
                ui.end_row();
            });

        ui.horizontal_wrapped(|ui| {
            if ui.button("Test Health").clicked() {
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
                "Run `lunarschem-cli sim-bridge` locally and paste its printed token. Token stays in tab RAM only.",
            )
            .small()
            .color(theme.text_muted),
        );
        let link = ui_state.docs.link(DocsPage::Bridge).show(ui, theme);
        layout.register_rect(format!("{id_prefix}.bridge_docs"), link.rect);
    }

    ui_state.web_sim = Some(cfg);
    if mode_changed {
        ui_state.clear_error();
    }
    if trigger_health_test {
        ui_state.request_test_sim_bridge();
    }
}
