// SPDX-License-Identifier: GPL-3.0-or-later
//! Home subpages for searchable Keyboard Shortcuts and About cards.

use egui::{CornerRadius, Frame, Margin, RichText, Stroke};

use crate::app::{FerroSchemUi, HomeSection, ShellLayoutSnapshot};
use crate::home::status::muted_tag;
use crate::style::theme::UiTheme;
use crate::style::typography::{
    muted_caption, page_heading, panel_title, section_heading, small_mono_font_id,
};

/// Categorized & searchable `Keyboard Shortcuts` page.
pub(crate) fn show_home_shortcuts(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let mod_key = crate::app::types::primary_mod_label();
    let shift_mod = crate::app::types::shift_mod_label();
    ui.label(page_heading("Keyboard Shortcuts", theme));
    ui.label(muted_caption(
        "Quick reference for schematic capture, symbol drawing, simulation, and scripting.",
        theme,
    ));
    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        let search_w = (ui.available_width() - 90.0).clamp(160.0, 320.0);
        ui.add(
            egui::TextEdit::singleline(&mut ui_state.home_ui.shortcuts_query)
                .desired_width(search_w)
                .hint_text("Filter shortcuts (wire, probe, zoom, undo...)"),
        );
        if !ui_state.home_ui.shortcuts_query.is_empty() && ui.button("Clear").clicked() {
            ui_state.home_ui.shortcuts_query.clear();
        }
    });
    ui.add_space(10.0);

    let categories: Vec<(&'static str, Vec<(String, &'static str)>)> = vec![
        (
            "Drawing & Tools",
            vec![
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
                (
                    "Space".to_owned(),
                    "Flip wire Manhattan elbow (or Pan in Select)",
                ),
                (
                    "Esc".to_owned(),
                    "Cancel wire / return to Select / clear selection",
                ),
            ],
        ),
        (
            "Selection & Editing",
            vec![
                (
                    "B".to_owned(),
                    "Box Select tool (marquee enclosure/crossing)",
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
                    "Del / Backspace".to_owned(),
                    "Delete selected wires & instances",
                ),
                (format!("{mod_key}Z"), "Undo"),
                (format!("{shift_mod}Z"), "Redo"),
                (format!("{mod_key}A"), "Select all"),
            ],
        ),
        (
            "Navigation & View",
            vec![
                (
                    "F".to_owned(),
                    "Fit design inside unoccluded canvas viewport",
                ),
                (format!("{mod_key}0"), "Fit design inside viewport"),
                ("G".to_owned(), "Toggle background alignment grid"),
                (
                    "[ / ]".to_owned(),
                    "Finer / coarser grid spacing (2.5 / 5 / 10 / 20 / 40)",
                ),
                (
                    format!("{mod_key} + / -"),
                    "Zoom in / out (or Pinch / Scroll / + / -)",
                ),
                (
                    "Left Drag".to_owned(),
                    "Pan canvas in Trackpad/Mouse presets (or move selected)",
                ),
                (
                    "2-Finger / Middle / Shift+Drag".to_owned(),
                    "Marquee select (Trackpad default; configurable in Preferences)",
                ),
                (
                    "Mid / Right / Alt+Drag".to_owned(),
                    "Pan canvas while in Wire/Place (short Right-click cancels)",
                ),
                (
                    "K / Shift+K".to_owned(),
                    "Highlight net across hierarchy / Clear all highlights",
                ),
            ],
        ),
        (
            "Simulation, Scripting & Search",
            vec![
                ("F5".to_owned(), "Run SPICE simulation (ngspice)"),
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
                    format!("{mod_key}F / {mod_key}H"),
                    "Find / Find & Replace across active sheet or hierarchy",
                ),
            ],
        ),
        (
            "File & Tabs",
            vec![
                (format!("{mod_key}N"), "New schematic tab"),
                (format!("{mod_key}O"), "Open schematic or symbol file"),
                (format!("{mod_key}S"), "Save active document"),
                (format!("{shift_mod}S"), "Save active document as..."),
                (format!("{mod_key}W"), "Close active tab"),
            ],
        ),
    ];

    let query = ui_state.home_ui.shortcuts_query.trim().to_ascii_lowercase();
    let card_inner_w = (ui.available_width().min(880.0) - 22.0).max(180.0);
    let mut shortcut_idx = 0usize;
    let mut any_shown = false;

    for (cat_name, rows) in categories {
        let filtered_rows: Vec<(String, &'static str)> = rows
            .into_iter()
            .filter(|(k, d)| {
                query.is_empty()
                    || k.to_ascii_lowercase().contains(&query)
                    || d.to_ascii_lowercase().contains(&query)
                    || cat_name.to_ascii_lowercase().contains(&query)
            })
            .collect();
        if filtered_rows.is_empty() {
            continue;
        }
        any_shown = true;
        theme.card_frame().show(ui, |ui| {
            ui.set_width(card_inner_w);
            ui.label(section_heading(cat_name, theme));
            ui.add_space(4.0);
            for (key, desc) in filtered_rows {
                let row_resp = ui.horizontal_wrapped(|ui| {
                    keycap_pill(ui, &key, theme);
                    ui.add(egui::Label::new(desc).wrap());
                });
                layout.register_rect(
                    format!("home.shortcut.{shortcut_idx}"),
                    row_resp.response.rect,
                );
                shortcut_idx += 1;
                ui.add_space(2.0);
            }
        });
        ui.add_space(8.0);
    }

    if !any_shown {
        theme.card_frame().show(ui, |ui| {
            ui.label(section_heading("No matching shortcuts", theme));
            ui.label(muted_caption(
                "Try a different keyword or clear the search box.",
                theme,
            ));
        });
    }
}

/// Structured `About FerroSchem` cards.
pub(crate) fn show_home_about(ui_state: &mut FerroSchemUi, ui: &mut egui::Ui, theme: &UiTheme) {
    ui.label(page_heading("About FerroSchem", theme));
    ui.label(muted_caption(
        "Open-source pure-Rust schematic capture, netlisting, and waveform analysis.",
        theme,
    ));
    ui.add_space(10.0);

    let card_inner_w = (ui.available_width().min(880.0) - 22.0).max(180.0);

    theme.card_frame().show(ui, |ui| {
        ui.set_width(card_inner_w);
        ui.horizontal_wrapped(|ui| {
            ui.label(panel_title(
                format!("FerroSchem v{}", env!("CARGO_PKG_VERSION")),
                theme,
            ));
            muted_tag(ui, "GPL-3.0-or-later", theme);
            muted_tag(ui, ui_state.env_status.runtime.label(), theme);
        });
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                "Independent pure-Rust schematic editor with native S-expression (.fsch / .fsym) and xschem (.sch / .sym) compatibility, SPICE / Verilog / VHDL netlisters, integrated FerroWave waveform viewer, and offline WebAssembly PWA.",
            )
            .wrap(),
        );
        ui.add_space(4.0);
        ui.label(muted_caption(
            "Not affiliated with or endorsed by xschem or its author.",
            theme,
        ));
    });
    ui.add_space(10.0);

    theme.card_frame().show(ui, |ui| {
        ui.set_width(card_inner_w);
        ui.label(section_heading("5-Layer Architecture & Capabilities", theme));
        ui.add_space(4.0);
        for (layer, desc) in [
            ("L0 core & waveform", "Canonical Schematic/Symbol domain model + format-agnostic FerroWave dataset & plots"),
            ("L1 format, netlist, render, sim, script", "xschem/native codecs, SPICE/Verilog/VHDL netlisters, Scene2d/SVG/PNG, ngspice/OSDI, sandboxed Tcl/Lua"),
            ("L2 engine", "Command-first Session::execute registry, bounded undo/history, ERC, AI diff review"),
            ("L3 mcp & assistant", "JSON-RPC 2.0 MCP server, loopback control channel, BYOA Sans-I/O LLM connector"),
            ("L4 ui-egui", "Swappable egui/wgpu desktop & wasm32 presentation shell"),
        ] {
            ui.horizontal_wrapped(|ui| {
                muted_tag(ui, layer, theme);
                ui.add(egui::Label::new(muted_caption(desc, theme)).wrap());
            });
            ui.add_space(2.0);
        }
    });
    ui.add_space(10.0);

    theme.card_frame().show(ui, |ui| {
        ui.set_width(card_inner_w);
        ui.label(section_heading("Open-Source Stack & Attributions", theme));
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(muted_caption(
                "Bundled SIL OFL-1.1 fonts (Inter, IBM Plex Sans, JetBrains Mono); ISC-licensed Lucide UI stroke geometries; piccolo pure-Rust Lua 5.4 VM; ngspice / ngspice-wasm simulation integration; xschem format & netlisting compatibility (ATTRIBUTION.md).",
                theme,
            ))
            .wrap(),
        );
        ui.add_space(6.0);
        if ui.small_button("View Shortcuts").clicked() {
            ui_state.home_section = HomeSection::Shortcuts;
        }
    });
}

fn keycap_pill(ui: &mut egui::Ui, key: &str, theme: &UiTheme) {
    Frame::new()
        .fill(theme.surface_elevated)
        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(key)
                    .font(small_mono_font_id(ui))
                    .color(theme.text_primary),
            );
        });
}
