// SPDX-License-Identifier: GPL-3.0-or-later
//! Full-screen Start / Home page gallery, Preferences, Shortcuts, and About views.

use egui::RichText;
use ferroschem_render::PalettePreset;

use crate::app::{AppView, FerroSchemUi, HomeSection, NavigationPreset, ShellLayoutSnapshot};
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
                RichText::new("Schematic Capture & Netlister")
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

            if let Some(status) = ui_state.persistence_status.as_ref() {
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(6.0);
                    let resp = crate::shell::render_persistence_badge(ui, status, theme, false);
                    layout.register_rect("home.persistence_status", resp.rect);
                    ui.separator();
                });
            }
        });

    let inner_margin = if ctx.screen_rect().width() < 720.0 {
        16
    } else {
        24
    };
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme.surface_base)
                .inner_margin(inner_margin),
        )
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("home_content_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| match ui_state.home_section {
                    HomeSection::Start => show_home_start_content(ui_state, ui, theme, layout),
                    HomeSection::Preferences => show_home_preferences(ui_state, ui, theme, layout),
                    HomeSection::Shortcuts => show_home_shortcuts(ui, theme, layout),
                    HomeSection::About => show_home_about(ui, theme),
                });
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

    ui.horizontal_wrapped(|ui| {
        if ui.button("+ New Blank Schematic").clicked() {
            ui_state.open_new_tab();
            ui_state.view = AppView::Workspace;
        }
        layout.register("home.new_schematic");

        if ui.button("+ New Blank Symbol").clicked() {
            ui_state.open_new_symbol_tab();
        }
        layout.register("home.new_symbol");

        if ui.button("Open File...").clicked() {
            ui_state.request_open_file();
        }
        layout.register("home.open_file");
    });

    ui.add_space(14.0);
    ui.label(RichText::new("Curated Samples").strong());
    ui.add_space(6.0);

    // Lay out sample cards in explicit rows sized to `ui.available_width()`.
    // `ui.horizontal_wrapped` only wraps inline widgets in egui; nested `Frame`/`vertical`
    // containers do not wrap reliably and previously overflowed narrow/split viewports.
    const CARD_CHROME_X: f32 = 22.0;
    const TARGET_CARD_OUTER: f32 = 250.0;
    let samples = builtin_samples();
    let avail_w = ui.available_width().max(180.0);
    let spacing = ui.spacing().item_spacing.x;
    let cols = (((avail_w + spacing) / (TARGET_CARD_OUTER + spacing)).floor() as usize)
        .clamp(1, samples.len().max(1));
    let card_outer_w =
        ((avail_w - spacing * (cols.saturating_sub(1) as f32)) / (cols as f32)).clamp(160.0, 260.0);
    let card_inner_w = (card_outer_w - CARD_CHROME_X).max(138.0);

    let mut chosen_sample = None;
    for row in samples.chunks(cols) {
        ui.horizontal(|ui| {
            for sample in row {
                let card = theme.card_frame().show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(card_inner_w);
                        ui.label(RichText::new(sample.title).strong());
                        ui.add(
                            egui::Label::new(
                                RichText::new(sample.subtitle)
                                    .small()
                                    .color(theme.text_muted),
                            )
                            .wrap(),
                        );
                        ui.add_space(6.0);
                        if ui.button(format!("Open {}", sample.doc_name)).clicked() {
                            chosen_sample = Some(sample);
                        }
                    });
                });
                layout.register_rect(format!("home.sample.{}", sample.id), card.response.rect);
            }
        });
        ui.add_space(6.0);
    }
    if let Some(sample) = chosen_sample {
        ui_state.open_sample_safely(sample);
        ui_state.view = AppView::Workspace;
    }

    ui.add_space(12.0);
    ui.label(RichText::new("Recent").strong());
    ui.add_space(4.0);
    if ui_state.recent_docs.is_empty() {
        ui.label(RichText::new("No recent files yet.").color(theme.text_muted));
    } else {
        let mut chosen_recent: Option<String> = None;
        for (idx, entry) in ui_state.recent_docs.iter().enumerate() {
            let mut resp = ui.button(&entry.name);
            if entry.id != entry.name {
                resp = resp.on_hover_text(&entry.id);
            }
            layout.register_rect(format!("home.recent.{idx}"), resp.rect);
            if resp.clicked() {
                chosen_recent = Some(entry.id.clone());
            }
        }
        if let Some(id) = chosen_recent {
            ui_state.request_open_recent(id);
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
    ui.horizontal_wrapped(|ui| {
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
    ui.horizontal_wrapped(|ui| {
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
    ui.label(RichText::new("Canvas Navigation Preset").strong());
    ui.horizontal_wrapped(|ui| {
        for preset in NavigationPreset::all() {
            if ui
                .selectable_label(ui_state.navigation.preset == preset, preset.label())
                .clicked()
            {
                ui_state.navigation.apply_preset(preset);
            }
            layout.register(format!("prefs.nav.{}", preset.slug()));
        }
    });
    ui.label(
        RichText::new(ui_state.navigation.preset.summary())
            .small()
            .color(theme.text_muted),
    );

    ui.add_space(6.0);
    let mod_key = crate::types::primary_mod_label();
    ui.checkbox(
        &mut ui_state.navigation.scroll_zooms,
        format!("Scroll wheel zooms (off = 2D scroll pans, {mod_key}Scroll zooms)"),
    );
    layout.register("prefs.nav.scroll_zooms");

    ui.add_space(12.0);
    ui.label(RichText::new("Simulation").strong());
    ui.checkbox(
        &mut ui_state.auto_fit_on_sim,
        "Auto-fit schematic when running simulation",
    );
    layout.register("prefs.sim.auto_fit_on_sim");
    ui.label(
        RichText::new(
            "Frames the schematic cleanly inside the unoccluded viewport when Run [F5] or SplitRight opens.",
        )
        .small()
        .color(theme.text_muted),
    );
    crate::web_sim_ui::show_web_sim_backend_controls(ui_state, ui, theme, layout, "prefs.sim");

    ui.add_space(12.0);
    let mut ai_enabled = ui_state.show_ai_features;
    if ui.checkbox(&mut ai_enabled, "Show AI features").changed() {
        ui_state.set_show_ai_features(ai_enabled);
    }
    layout.register("prefs.show_ai_features");
    ui.label(
        RichText::new("When off, all AI UI controls are completely hidden.")
            .small()
            .color(theme.text_muted),
    );
}

fn show_home_shortcuts(ui: &mut egui::Ui, theme: &UiTheme, layout: &mut ShellLayoutSnapshot) {
    let mod_key = crate::types::primary_mod_label();
    let shift_mod = crate::types::shift_mod_label();
    ui.heading("Keyboard Shortcuts");
    ui.add_space(8.0);
    let rows: Vec<(String, &'static str)> = vec![
        (
            "W".to_owned(),
            "Wire tool (magnetic pin/wire snap, auto-finish on pin/wire)",
        ),
        ("I".to_owned(), "Place symbol tool"),
        (
            "A".to_owned(),
            "Open Component Picker (search, preview, favorites & PDKs)",
        ),
        (
            "P".to_owned(),
            "Probe tool in Schematic (or Draw Pin tool in Symbol Editor)",
        ),
        ("L".to_owned(), "Draw Line tool (Symbol & Schematic)"),
        ("T".to_owned(), "Draw Text tool (Symbol & Schematic)"),
        ("F5".to_owned(), "Run SPICE simulation (ngspice)"),
        (
            "B".to_owned(),
            "Box Select tool (marquee enclosure/crossing)",
        ),
        (
            "Space".to_owned(),
            "Flip wire Manhattan elbow (or Pan in Select)",
        ),
        (
            "[ / ]".to_owned(),
            "Finer / coarser grid spacing (2.5 / 5 / 10 / 20 / 40)",
        ),
        (
            "Left Drag".to_owned(),
            "Pan canvas in Trackpad/Mouse presets (or move selected)",
        ),
        (
            "2-Finger / Middle / Shift+Drag".to_owned(),
            "Marquee select (Trackpad default; configurable in Preferences -> Canvas Navigation)",
        ),
        (
            "Mid / Right / Alt+Drag".to_owned(),
            "Pan canvas while in Wire/Place (short Right-click cancels)",
        ),
        ("S".to_owned(), "Open Search commands palette"),
        (
            "Ctrl+`".to_owned(),
            "Toggle floating Script Console (Lua / Tcl / Python)",
        ),
        (
            format!("{mod_key}Enter"),
            "Run active Script Console buffer (when focused)",
        ),
        (
            "F".to_owned(),
            "Fit design inside unoccluded canvas viewport",
        ),
        (format!("{mod_key}0"), "Fit design inside viewport"),
        ("G".to_owned(), "Toggle background alignment grid"),
        (
            format!("{mod_key}+ / -"),
            "Zoom in / out (or Pinch / Scroll / + / -)",
        ),
        ("Shift + Click".to_owned(), "Toggle object in selection"),
        (
            "R / X / Y / Shift+F".to_owned(),
            "Rotate 90° / Flip Horizontal / Flip Vertical (live during Place, Paste & Move)",
        ),
        (
            "M".to_owned(),
            "Modal Move selection (with orthogonal rubberband wires)",
        ),
        (
            format!("{mod_key}C / X / V / D"),
            "Copy / Cut / Paste (at cursor) / Duplicate selection",
        ),
        (
            "K / Shift+K".to_owned(),
            "Highlight net across hierarchy / Clear all highlights",
        ),
        (
            format!("{mod_key}F / {mod_key}H"),
            "Find / Find & Replace across active sheet or hierarchy",
        ),
        (
            "Del / Backspace".to_owned(),
            "Delete selected wires & instances",
        ),
        (format!("{mod_key}N"), "New schematic tab"),
        (format!("{mod_key}O"), "Open schematic or symbol file"),
        (format!("{mod_key}S"), "Save active document"),
        (format!("{shift_mod}S"), "Save active document as..."),
        (format!("{mod_key}W"), "Close active tab"),
        (format!("{mod_key}Z"), "Undo"),
        (format!("{shift_mod}Z"), "Redo"),
        (format!("{mod_key}A"), "Select all"),
        (
            "Esc".to_owned(),
            "Cancel wire / return to Select / clear selection",
        ),
    ];
    for (idx, (key, desc)) in rows.into_iter().enumerate() {
        let row_resp = ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("[{key}]"))
                    .strong()
                    .color(theme.accent),
            );
            ui.label(desc);
        });
        layout.register_rect(format!("home.shortcut.{idx}"), row_resp.response.rect);
        ui.add_space(2.0);
    }
}

fn show_home_about(ui: &mut egui::Ui, theme: &UiTheme) {
    ui.heading("About FerroSchem");
    ui.add_space(6.0);
    ui.label("Open-source pure-Rust schematic capture and netlisting tool (GPL-3.0-or-later).");
    ui.label(
        RichText::new(
            "Pure-Rust schematic editor, xschem & native (.fsch/.fsym) codecs, SPICE netlister, BYOA assistant, CLI/MCP, and offline Web IDE (L0 core -> L4 ui-egui).",
        )
        .small()
        .color(theme.text_muted),
    );
}
