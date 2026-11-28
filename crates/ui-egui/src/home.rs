// SPDX-License-Identifier: GPL-3.0-or-later
//! Full-screen Start / Home page gallery, Preferences, Shortcuts, and About views.

use egui::RichText;
use ferroschem_render::PalettePreset;

use crate::app::{AppView, FerroSchemUi, HomeSection, ShellLayoutSnapshot};
use crate::samples::builtin_samples;
use crate::theme::{UiTheme, UiThemeId};

/// Render the full-screen Start / Home page (ADR 0004).
pub fn show_home_page(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    egui::SidePanel::left("home_nav_sidebar")
        .resizable(false)
        .exact_width(220.0)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            ui.add_space(6.0);
            if ui.button("< Back to Schematic [Esc]").clicked() {
                ui_state.view = AppView::Workspace;
            }
            layout.register("home.back");
            ui.add_space(12.0);
            ui.label(RichText::new("FerroSchem").strong().size(18.0));
            ui.label(
                RichText::new("Schematic Capture & Netlister (M4)")
                    .small()
                    .color(theme.text_muted),
            );
            ui.separator();

            for (section, label) in [
                (HomeSection::Start, "Start"),
                (HomeSection::Preferences, "Preferences"),
                (HomeSection::Shortcuts, "Keyboard shortcuts"),
                (HomeSection::About, "About FerroSchem"),
            ] {
                let selected = ui_state.home_section == section;
                if ui.selectable_label(selected, label).clicked() {
                    ui_state.home_section = section;
                }
                layout.register(format!("home.nav.{label}"));
            }
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme.surface_base).inner_margin(24))
        .show(ctx, |ui| match ui_state.home_section {
            HomeSection::Start => show_home_start_content(ui_state, ui, theme, layout),
            HomeSection::Preferences => show_home_preferences(ui_state, ui, theme, layout),
            HomeSection::Shortcuts => show_home_shortcuts(ui, theme),
            HomeSection::About => show_home_about(ui, theme),
        });
}

fn show_home_start_content(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.heading("Start");
    ui.label(
        RichText::new("Create a blank schematic, open a curated sample, or inspect recent files.")
            .color(theme.text_muted),
    );
    ui.add_space(12.0);

    if ui.button("+ New Blank Schematic").clicked() {
        ui_state.new_schematic();
        ui_state.view = AppView::Workspace;
    }
    layout.register("home.new_schematic");

    ui.add_space(14.0);
    ui.label(RichText::new("Curated Samples").strong());
    ui.add_space(6.0);

    let mut chosen_sample = None;
    ui.horizontal_wrapped(|ui| {
        for sample in builtin_samples() {
            theme.card_frame().show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(230.0);
                    ui.set_max_width(240.0);
                    ui.label(RichText::new(sample.title).strong());
                    ui.label(
                        RichText::new(sample.subtitle)
                            .small()
                            .color(theme.text_muted),
                    );
                    ui.add_space(6.0);
                    if ui.button(format!("Open {}", sample.doc_name)).clicked() {
                        chosen_sample = Some(sample);
                    }
                    layout.register(format!("home.sample.{}", sample.id));
                });
            });
        }
    });
    if let Some(sample) = chosen_sample {
        ui_state.load_sample(sample);
        ui_state.view = AppView::Workspace;
    }

    ui.add_space(18.0);
    ui.label(RichText::new("Recent").strong());
    ui.add_space(4.0);
    if ui_state.recent_docs.is_empty() {
        ui.label(RichText::new("No recent files yet.").color(theme.text_muted));
    } else {
        for name in &ui_state.recent_docs {
            ui.label(format!("• {name}"));
        }
    }
}

fn show_home_preferences(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.heading("Preferences");
    ui.add_space(10.0);
    ui.label(RichText::new("UI Chrome Theme (decoupled from canvas palette)").strong());
    ui.horizontal(|ui| {
        for id in UiThemeId::all() {
            if ui
                .selectable_label(ui_state.theme_id == id, id.label())
                .clicked()
            {
                ui_state.set_theme(id);
            }
            layout.register(format!("prefs.theme.{}", id.label()));
        }
    });

    ui.add_space(12.0);
    ui.label(RichText::new("Schematic Canvas Palette").strong());
    ui.horizontal(|ui| {
        for (preset, label) in [
            (PalettePreset::DarkIc, "Dark IC"),
            (PalettePreset::LightCad, "Light CAD"),
            (PalettePreset::Paper, "Paper"),
        ] {
            if ui
                .selectable_label(ui_state.palette_preset == preset, label)
                .clicked()
            {
                ui_state.set_palette(preset);
            }
            layout.register(format!("prefs.palette.{}", preset.as_str()));
        }
    });

    ui.add_space(12.0);
    ui.checkbox(&mut ui_state.show_ai_features, "Show AI features");
    layout.register("prefs.show_ai_features");
    ui.label(
        RichText::new("When off, all AI UI controls are completely hidden.")
            .small()
            .color(theme.text_muted),
    );
}

fn show_home_shortcuts(ui: &mut egui::Ui, theme: &UiTheme) {
    ui.heading("Keyboard Shortcuts");
    ui.add_space(8.0);
    for (key, desc) in [
        ("S", "Open Search commands palette"),
        ("F", "Fit design inside unoccluded canvas viewport"),
        ("G", "Toggle background alignment grid"),
        ("+ / -", "Zoom in / out at viewport center"),
        (
            "Middle / Right Drag",
            "Pan canvas (or Alt/Space + Left Drag)",
        ),
        ("Drag Left -> Right", "Marquee select enclosed objects"),
        ("Drag Right -> Left", "Marquee select crossing objects"),
        ("Shift + Click", "Toggle object in selection"),
        ("R / X / Y", "Rotate 90° / Flip Horizontal / Flip Vertical"),
        ("Del / Backspace", "Delete selected wires & instances"),
        ("Cmd/Ctrl + Z", "Undo"),
        ("Cmd/Ctrl + Shift + Z", "Redo"),
        ("Cmd/Ctrl + A", "Select all"),
        ("Esc", "Close palette / clear selection / toggle Home"),
    ] {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("[{key}]"))
                    .strong()
                    .color(theme.accent),
            );
            ui.label(desc);
        });
    }
}

fn show_home_about(ui: &mut egui::Ui, theme: &UiTheme) {
    ui.heading("About FerroSchem");
    ui.add_space(6.0);
    ui.label("Open-source pure-Rust schematic capture and netlisting tool (GPL-3.0-or-later).");
    ui.label(
        RichText::new(
            "M4 Schematic Editor: L1 ferroschem-render/netlist + L2 ferroschem-engine + L3 egui",
        )
        .small()
        .color(theme.text_muted),
    );
}
