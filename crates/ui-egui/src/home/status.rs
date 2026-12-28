// SPDX-License-Identifier: GPL-3.0-or-later
//! Always-bottom Environment & Tool Status cards and dedicated PDKs & Symbol Libraries
//! section for the Home `Start` dashboard.
//!
//! Renders pure-data [`HostEnvironmentStatus`] projections supplied by the Desktop
//! or Web host alongside `LibraryProvider` PDK metadata — zero OS/network calls
//! happen inside `L4 lunarschem-ui-egui`.

use std::collections::BTreeMap;

use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};
use lunarschem_assistant::ProviderKind;
use lunarschem_engine::{LibraryInfo, LibraryKind, builtin_fundamentals};

use crate::app::LunarSchemUi;
use crate::app::types::{
    AppView, HomeSection, HostRuntimeKind, ShellLayoutSnapshot, ToolProbeStatus, WebSimBackendMode,
};
use crate::components::button::icon_label_width;
use crate::style::icons::{IconId, icon_label_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{
    muted_caption, section_heading, section_heading_style, small_mono_font_id,
};

/// The Environment page: the tool status cards with Refresh and the last-checked time.
pub(crate) fn show_environment_page(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let avail_w = ui.available_width().max(180.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(section_heading("Environment & Tools", theme));
        muted_tag(ui, ui_state.env_status.runtime.label(), theme);
        let refresh_label = if ui_state.env_status.probing {
            "Checking..."
        } else {
            "Refresh"
        };
        let refresh_resp = ui
            .add_enabled_ui(!ui_state.env_status.probing, |ui| {
                icon_label_button(
                    ui,
                    IconId::Refresh,
                    refresh_label,
                    false,
                    theme.text_primary,
                )
            })
            .inner;
        if refresh_resp.clicked() {
            ui_state.request_refresh_environment_status();
            ui_state.home_ui.request_missing_check();
        }
        layout.register_rect("home.status.refresh", refresh_resp.rect);
        if ui_state.env_status.runtime == HostRuntimeKind::Desktop {
            let paths = ui.small_button("Tool paths...");
            layout.register_rect("home.status.tool_paths", paths.rect);
            if paths.clicked() {
                ui_state.home_section = HomeSection::Preferences;
                ui_state.home_ui.prefs_category = crate::home::thumbs::PrefsCategory::Tools;
            }
        }

        if let Some(checked) = ui_state.env_status.last_checked_label.as_deref() {
            ui.label(muted_caption(format!("Host telemetry ({checked})"), theme));
        }
    });
    ui.add_space(6.0);

    let spacing = ui.spacing().item_spacing.x;
    let cols: usize = if avail_w >= 1100.0 {
        4
    } else if avail_w >= 680.0 {
        2
    } else {
        1
    };
    let card_outer_w =
        ((avail_w - spacing * (cols.saturating_sub(1) as f32)) / (cols as f32)).max(180.0);
    let card_inner_w = (card_outer_w - 22.0).max(158.0);
    let card_min_h = if cols >= 4 {
        268.0
    } else if cols >= 2 {
        176.0
    } else {
        0.0
    };

    let env = ui_state.env_status.clone();
    let web_mode = ui_state.web_sim.as_ref().map(|c| c.mode);
    let ai_enabled = ui_state.show_ai_features;
    let ai_status = derive_ai_status(ui_state);
    let session_sym_count = ui_state.session.library.symbol_count();
    let recent_count = ui_state.recent_docs.len();
    let builtin_count = builtin_fundamentals().entries.len();

    let mut open_prefs = false;
    let mut test_bridge = false;
    let mut open_console = false;
    let mut open_assistant = false;

    for row in [0_u8, 1, 2, 3].chunks(cols) {
        ui.horizontal_top(|ui| {
            for &card_idx in row {
                ui.allocate_ui(Vec2::new(card_outer_w, 0.0), |ui| match card_idx {
                    0 => {
                        let sim_card = theme.card_frame().show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(card_inner_w);
                                ui.set_max_width(card_inner_w);
                                ui.set_min_height(card_min_h);
                                ui.label(section_heading("Simulation & Compilers", theme));
                                ui.add_space(4.0);
                                let sim_name = match env.runtime {
                                    HostRuntimeKind::Desktop => "ngspice (Native)",
                                    HostRuntimeKind::WebWasm => "Simulation Engine",
                                };
                                render_tool_row(ui, sim_name, &env.ngspice, theme);
                                ui.add_space(3.0);
                                render_tool_row(ui, "OpenVAF (Verilog-A)", &env.openvaf, theme);
                                ui.add_space(3.0);
                                render_tool_row(ui, "XSPICE C Compiler", &env.xspice_cc, theme);
                                ui.add_space(3.0);
                                render_tool_row(
                                    ui,
                                    "Digital (Verilog, VHDL)",
                                    &env.digital_sims,
                                    theme,
                                );

                                if let Some(mode) = web_mode {
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.small_button("Web Sim Settings").clicked() {
                                            open_prefs = true;
                                        }
                                        if mode == WebSimBackendMode::LocalBridge
                                            && ui.small_button("Test sim-bridge").clicked()
                                        {
                                            test_bridge = true;
                                        }
                                    });
                                }
                            });
                        });
                        layout.register_rect("home.status.sim", sim_card.response.rect);
                    }
                    1 => {
                        let script_card = theme.card_frame().show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(card_inner_w);
                                ui.set_max_width(card_inner_w);
                                ui.set_min_height(card_min_h);
                                ui.horizontal(|ui| {
                                    ui.label(section_heading("Scripting & Automation", theme));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("Console").clicked() {
                                                open_console = true;
                                            }
                                        },
                                    );
                                });
                                ui.add_space(4.0);
                                render_tool_row(ui, "Lua 5.4 (piccolo)", &env.lua_sandbox, theme);
                                ui.add_space(3.0);
                                render_tool_row(
                                    ui,
                                    "Tcl (xschemrc / tcleval)",
                                    &env.tcl_runtime,
                                    theme,
                                );
                                ui.add_space(3.0);
                                render_tool_row(
                                    ui,
                                    "Python Runner / SDK",
                                    &env.python_runtime,
                                    theme,
                                );
                                ui.add_space(3.0);
                                let ctrl_name = match env.runtime {
                                    HostRuntimeKind::Desktop => "Control Channel",
                                    HostRuntimeKind::WebWasm => "Automation Bridge",
                                };
                                render_tool_row(ui, ctrl_name, &env.control_channel, theme);
                            });
                        });
                        layout.register_rect("home.status.script", script_card.response.rect);
                    }
                    2 => {
                        let ai_card = theme.card_frame().show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(card_inner_w);
                                ui.set_max_width(card_inner_w);
                                ui.set_min_height(card_min_h);
                                ui.horizontal(|ui| {
                                    ui.label(section_heading("AI Assistant (BYOA)", theme));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ai_enabled {
                                                if ui.small_button("Open Panel").clicked() {
                                                    open_assistant = true;
                                                }
                                            } else if ui.small_button("Enable...").clicked() {
                                                open_prefs = true;
                                            }
                                        },
                                    );
                                });
                                ui.add_space(4.0);
                                render_tool_row(ui, "Assistant Readiness", &ai_status, theme);
                            });
                        });
                        layout.register_rect("home.status.ai", ai_card.response.rect);
                    }
                    _ => {
                        let storage_card = theme.card_frame().show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(card_inner_w);
                                ui.set_max_width(card_inner_w);
                                ui.set_min_height(card_min_h);
                                ui.label(section_heading("Storage & Offline Sync", theme));
                                ui.add_space(4.0);
                                render_tool_row(
                                    ui,
                                    "Workspace Persistence",
                                    &env.storage_sync,
                                    theme,
                                );
                                ui.add_space(4.0);
                                let session_note = if session_sym_count > 0 {
                                    format!(" · {session_sym_count} session-local symbols")
                                } else {
                                    String::new()
                                };
                                ui.label(muted_caption(
                                    format!(
                                        "{builtin_count} built-in symbols{session_note} · {recent_count} recent file(s)"
                                    ),
                                    theme,
                                ));
                            });
                        });
                        layout.register_rect("home.status.storage", storage_card.response.rect);
                    }
                });
            }
        });
        ui.add_space(6.0);
    }

    if open_prefs {
        ui_state.home_section = HomeSection::Preferences;
    }
    if test_bridge {
        ui_state.request_test_sim_bridge();
    }
    if open_console {
        ui_state.open_script_console();
        ui_state.view = AppView::Workspace;
    }
    if open_assistant {
        ui_state.open_panel(crate::PanelId::Assistant);
        ui_state.view = AppView::Workspace;
    }
}

const PDK_HEADING: &str = "PDKs & Symbol Libraries";
const IMPORT_LIBRARY: &str = "Import Library...";
const COMPONENT_PICKER: &str = "Component Picker [A]";

/// The width that the heading, its summary and the buttons need to stand in one row.
fn pdk_heading_width(ui: &egui::Ui, summary: &str, picker: bool) -> f32 {
    /// The margins and the border of the summary's tag.
    const TAG_ROOM: f32 = 14.0;
    let text = |text: &str, font| {
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
        galley.size().x
    };
    let gap = ui.spacing().item_spacing.x;
    let mut width = text(PDK_HEADING, section_heading_style().resolve(ui.style()))
        + gap
        + text(summary, small_mono_font_id(ui))
        + TAG_ROOM
        + gap
        + icon_label_width(ui, IMPORT_LIBRARY);
    if picker {
        width += gap + icon_label_width(ui, COMPONENT_PICKER);
    }
    width
}

/// The Libraries page: PDKs and symbol libraries, Import Library and PDK variables.
pub(crate) fn show_libraries_page(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let avail_w = ui.available_width().max(180.0);
    show_pdk_libraries_row(ui_state, ui, theme, layout, avail_w);
}

fn show_pdk_libraries_row(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    avail_w: f32,
) {
    let builtin = builtin_fundamentals();
    let builtin_count = builtin.entries.len();
    let ext_libs: Vec<LibraryInfo> = ui_state
        .library_provider
        .as_ref()
        .map(|p| p.libraries().to_vec())
        .unwrap_or_default();
    let mut pdk_vars: BTreeMap<String, String> = ui_state
        .library_provider
        .as_ref()
        .map(|p| p.pdk_environment().vars)
        .unwrap_or_default();
    for (k, v) in &ui_state.pdk_vars_override {
        pdk_vars.insert(k.clone(), v.clone());
    }
    let ext_sym_total: usize = ext_libs.iter().map(|l| l.symbol_count).sum();
    let can_open_picker = ui_state.session.document.as_schematic().is_some();

    let mut import_clicked = false;
    let mut picker_clicked = false;

    let pdk_card = ui
        .allocate_ui(Vec2::new(avail_w, 0.0), |ui| {
            theme.card_frame().show(ui, |ui| {
                let inner_w = (avail_w - 28.0).max(160.0);
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);

        let show_actions = |ui: &mut egui::Ui, import_clicked: &mut bool, picker_clicked: &mut bool| {
            if icon_label_button(
                ui,
                IconId::Upload,
                IMPORT_LIBRARY,
                false,
                theme.text_primary,
            )
            .clicked()
            {
                *import_clicked = true;
            }
            if can_open_picker
                && icon_label_button(
                    ui,
                    IconId::Place,
                    COMPONENT_PICKER,
                    false,
                    theme.text_primary,
                )
                .clicked()
            {
                *picker_clicked = true;
            }
        };

        let summary = if ext_libs.is_empty() {
            format!("{builtin_count} built-in symbols")
        } else {
            format!(
                "{builtin_count} built-in + {ext_sym_total} external symbols ({} librar{})",
                ext_libs.len(),
                if ext_libs.len() == 1 { "y" } else { "ies" }
            )
        };
        if inner_w >= pdk_heading_width(ui, &summary, can_open_picker) {
            ui.horizontal(|ui| {
                ui.label(section_heading(PDK_HEADING, theme));
                muted_tag(ui, &summary, theme);
                layout.register_rect("home.libraries.summary", ui.min_rect());

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    show_actions(ui, &mut import_clicked, &mut picker_clicked);
                    layout.register_rect("home.libraries.actions", ui.min_rect());
                });
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label(section_heading(PDK_HEADING, theme));
                let summary = if ext_libs.is_empty() {
                    format!("{builtin_count} built-in symbols")
                } else {
                    format!(
                        "{builtin_count} built-in + {ext_sym_total} external ({})",
                        ext_libs.len(),
                    )
                };
                muted_tag(ui, &summary, theme);
                layout.register_rect("home.libraries.summary", ui.min_rect());
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                show_actions(ui, &mut import_clicked, &mut picker_clicked);
                layout.register_rect("home.libraries.actions", ui.min_rect());
            });
        }

        ui.add_space(6.0);

        // Render each discovered external PDK/User library + built-in fundamentals in a responsive flex grid.
        let mut entries: Vec<PdkCardItem> = ext_libs
            .iter()
            .map(|lib| PdkCardItem {
                name: lib.name.clone(),
                kind_label: library_kind_label(lib.kind),
                symbol_count: lib.symbol_count,
                root_path: lib.root_path.clone(),
                model_dirs: lib.model_dirs.clone(),
                subtitle: None,
                removable: ui_state.web_sim.is_some(),
            })
            .collect();
        let mut remove_library = None;
        entries.push(PdkCardItem {
            name: "fundamentals".to_owned(),
            kind_label: "Built-in",
            symbol_count: builtin_count,
            root_path: None,
            model_dirs: Vec::new(),
            subtitle: Some(
                "Passives, MOSFETs, JFETs, sources, behavioral blocks, probes & XSPICE digital gates",
            ),
            removable: false,
        });
        entries.push(PdkCardItem {
            name: "starter".to_owned(),
            kind_label: "Built-in",
            symbol_count: builtin_fundamentals().starter_entries.len(),
            root_path: None,
            model_dirs: Vec::new(),
            subtitle: Some(
                "Clean-room board models: diodes, LEDs, Zeners, BJTs, MOSFETs, op-amps, 393, 555 & regulators",
            ),
            removable: false,
        });

        let spacing = ui.spacing().item_spacing.x;
        let target_w = 270.0;
        let cols = (((inner_w + spacing) / (target_w + spacing)).floor() as usize).max(1);
        let cell_outer_w =
            ((inner_w - spacing * (cols.saturating_sub(1) as f32)) / (cols as f32))
                .clamp(160.0, 380.0);
        let cell_inner_w = (cell_outer_w - 22.0).max(140.0);
        for row in entries.chunks(cols) {
            let row_has_paths = row
                .iter()
                .any(|item| item.root_path.is_some() || !item.model_dirs.is_empty());
            let row_min_h = if entries.len() >= 2 && cols >= 2 {
                if row_has_paths { 126.0 } else { 74.0 }
            } else {
                0.0
            };
            ui.horizontal_top(|ui| {
                for item in row {
                    ui.allocate_ui(Vec2::new(cell_outer_w, 0.0), |ui| {
                        Frame::new()
                            .fill(theme.surface_elevated)
                            .stroke(Stroke::new(1.0_f32, theme.border_subtle))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(cell_inner_w);
                                    ui.set_max_width(cell_inner_w);
                                    ui.set_min_height(row_min_h);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new(&item.name).strong());
                                        ui.label(muted_caption(
                                            format!("{} · {} sym", item.kind_label, item.symbol_count),
                                            theme,
                                        ));
                                    });
                                    if let Some(sub) = item.subtitle {
                                        ui.add(
                                            egui::Label::new(muted_caption(sub, theme)).wrap(),
                                        );
                                    }
                                    if let Some(root) = item.root_path.as_deref() {
                                        let resp = ui.add(
                                            egui::Label::new(
                                                RichText::new(root)
                                                    .font(small_mono_font_id(ui))
                                                    .color(theme.text_muted),
                                            )
                                            .wrap(),
                                        );
                                        resp.on_hover_text(root);
                                    }
                                    if !item.model_dirs.is_empty() {
                                        let first = item.model_dirs[0].as_str();
                                        let extra = item.model_dirs.len().saturating_sub(1);
                                        let model_line = if extra > 0 {
                                            format!("Models: {first} (+{extra} more)")
                                        } else {
                                            format!("Models: {first}")
                                        };
                                        let resp = ui.add(
                                            egui::Label::new(
                                                RichText::new(model_line)
                                                    .font(small_mono_font_id(ui))
                                                    .color(theme.text_muted),
                                            )
                                            .wrap(),
                                        );
                                        resp.on_hover_text(item.model_dirs.join("\n"));
                                    }
                                    if item.removable {
                                        let btn = icon_label_button(
                                            ui,
                                            IconId::Trash,
                                            "Remove",
                                            false,
                                            theme.text_muted,
                                        );
                                        layout.register_rect(
                                            format!("home.library.{}.remove", item.name),
                                            btn.rect,
                                        );
                                        if btn.clicked() {
                                            remove_library = Some(item.name.clone());
                                        }
                                    }
                                });
                            });
                    });
                }
            });
            ui.add_space(4.0);
        }
        if let Some(name) = remove_library {
            ui_state.request_remove_library(name);
        }

        if ext_libs.is_empty() {
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(muted_caption(
                    "Tip: Set $PDK_ROOT / $XSCHEM_LIBRARY_PATH, launch with --lib <dir>, or click Import Library... to load Sky130A / IHP SG13G2 / GF180MCU D or custom symbols.",
                    theme,
                ))
                .wrap(),
            );
        }

        if !pdk_vars.is_empty() {
            ui.add_space(6.0);
            ui.label(muted_caption("PDK Environment Variables", theme));
            ui.add_space(3.0);
            for (idx, (k, v)) in pdk_vars.iter().enumerate() {
                let row_resp = ui.horizontal(|ui| {
                    ui.set_max_width(inner_w);
                    muted_tag(ui, k, theme);
                    let path_resp = ui.add(
                        egui::Label::new(
                            RichText::new(v)
                                .font(small_mono_font_id(ui))
                                .color(theme.text_muted),
                        )
                        .wrap(),
                    );
                    path_resp.on_hover_text(format!("{k}={v}"));
                });
                layout.register_rect(format!("home.status.pdk_env.{idx}"), row_resp.response.rect);
            }
        }
            })
        })
        .inner;
    layout.register_rect("home.status.pdks", pdk_card.response.rect);

    if import_clicked {
        ui_state.request_import_library_folder();
    }
    if picker_clicked {
        ui_state.open_component_picker();
    }

    ui.add_space(10.0);
    show_optional_pdk_packs_card(ui_state, ui, theme, layout, avail_w);
}

fn show_optional_pdk_packs_card(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    avail_w: f32,
) {
    let mut install_pack: Option<&'static str> = None;
    let mut remove_pack: Option<&'static str> = None;

    let card = ui
        .allocate_ui(Vec2::new(avail_w, 0.0), |ui| {
            theme.card_frame().show(ui, |ui| {
                let inner_w = (avail_w - 28.0).max(160.0);
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                ui.horizontal_wrapped(|ui| {
                    ui.label(section_heading("Optional PDK Packs", theme));
                    muted_tag(ui, "Lazy-loaded on demand", theme);
                });
                ui.add(
                    egui::Label::new(muted_caption(
                        "Foundry PDKs stay separate from the core installer and download only when you choose to install them.",
                        theme,
                    ))
                    .wrap(),
                );
                ui.add_space(6.0);

                for pack in lunarschem_engine::builtin_pdk_packs() {
                    let managed = ui_state
                        .pdk_pack_states
                        .get(pack.id)
                        .cloned()
                        .unwrap_or_default();
                    let local_satisfied = ui_state.is_pdk_pack_installed(pack.id)
                        && !matches!(
                            managed,
                            lunarschem_engine::PdkPackStatus::Installed { .. }
                        );

                    ui.allocate_ui(Vec2::new(inner_w, 0.0), |ui| {
                        Frame::new()
                            .fill(theme.surface_elevated)
                            .stroke(Stroke::new(1.0_f32, theme.border_subtle))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                let pack_inner_w = (inner_w - 22.0).max(140.0);
                                ui.vertical(|ui| {
                                    ui.set_width(pack_inner_w);
                                    ui.set_max_width(pack_inner_w);
                                    if pack_inner_w >= 380.0 {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.add(
                                                egui::Label::new(RichText::new(pack.name).strong())
                                                    .wrap(),
                                            );
                                            muted_tag(
                                                ui,
                                                &format!(
                                                    "{} · ~{} MB",
                                                    pack.license, pack.approx_size_mb
                                                ),
                                                theme,
                                            );
                                        });
                                    } else {
                                        ui.add(
                                            egui::Label::new(RichText::new(pack.name).strong())
                                                .wrap(),
                                        );
                                        ui.horizontal(|ui| {
                                            muted_tag(
                                                ui,
                                                &format!(
                                                    "{} · ~{} MB",
                                                    pack.license, pack.approx_size_mb
                                                ),
                                                theme,
                                            );
                                        });
                                    }
                                ui.add(
                                    egui::Label::new(muted_caption(pack.description, theme)).wrap(),
                                );
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    if local_satisfied {
                                        ui.label(
                                            RichText::new("Detected via local PDK")
                                                .small()
                                                .color(theme.success),
                                        );
                                    } else {
                                        match &managed {
                                            lunarschem_engine::PdkPackStatus::NotInstalled => {
                                                let btn = icon_label_button(
                                                    ui,
                                                    IconId::Upload,
                                                    "Install",
                                                    false,
                                                    theme.text_primary,
                                                );
                                                layout.register_rect(
                                                    format!("home.pdk.{}.install", pack.id),
                                                    btn.rect,
                                                );
                                                if btn.clicked() {
                                                    install_pack = Some(pack.id);
                                                }
                                            }
                                            lunarschem_engine::PdkPackStatus::Downloading {
                                                received,
                                                total,
                                            } => super::show_pack_progress(
                                                ui, theme, *received, *total,
                                            ),
                                            lunarschem_engine::PdkPackStatus::Installed {
                                                symbol_count,
                                                model_count,
                                                source,
                                            } => {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Installed ({symbol_count} sym, {model_count} models · {source})"
                                                    ))
                                                    .small()
                                                    .color(theme.success),
                                                );
                                                let btn = icon_label_button(
                                                    ui,
                                                    IconId::Trash,
                                                    "Remove",
                                                    false,
                                                    theme.text_muted,
                                                );
                                                layout.register_rect(
                                                    format!("home.pdk.{}.remove", pack.id),
                                                    btn.rect,
                                                );
                                                if btn.clicked() {
                                                    remove_pack = Some(pack.id);
                                                }
                                            }
                                            lunarschem_engine::PdkPackStatus::Error(err) => {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(err)
                                                            .small()
                                                            .color(theme.danger),
                                                    )
                                                    .wrap(),
                                                );
                                                let btn = icon_label_button(
                                                    ui,
                                                    IconId::Refresh,
                                                    "Retry Install",
                                                    false,
                                                    theme.text_primary,
                                                );
                                                if btn.clicked() {
                                                    install_pack = Some(pack.id);
                                                }
                                            }
                                        }
                                    }
                                });
                            });
                        });
                    });
                    ui.add_space(4.0);
                }
            })
        })
        .inner;
    layout.register_rect("home.status.pdk_packs", card.response.rect);

    if let Some(id) = install_pack {
        ui_state.request_install_pdk_pack(id);
    }
    if let Some(id) = remove_pack {
        ui_state.request_remove_pdk_pack(id);
    }
}

struct PdkCardItem {
    name: String,
    kind_label: &'static str,
    symbol_count: usize,
    root_path: Option<String>,
    model_dirs: Vec<String>,
    subtitle: Option<&'static str>,
    /// Kept by the browser, which has no folder on disk to take away instead.
    removable: bool,
}

const fn library_kind_label(kind: LibraryKind) -> &'static str {
    match kind {
        LibraryKind::Project => "Project",
        LibraryKind::Pdk => "PDK",
        LibraryKind::User => "User Lib",
        LibraryKind::Downloaded => "Downloaded",
        LibraryKind::Builtin => "Built-in",
    }
}

pub(crate) fn derive_ai_status(ui_state: &LunarSchemUi) -> ToolProbeStatus {
    if !ui_state.show_ai_features {
        return ToolProbeStatus::Disabled {
            detail: "Hidden (enable in Preferences: Show AI features)".to_owned(),
        };
    }
    let cfg = &ui_state.assistant.session.config;
    let provider = match cfg.provider {
        ProviderKind::OpenAiCompatible => "OpenAI-compat",
        ProviderKind::Anthropic => "Anthropic",
    };
    let model = if cfg.model.trim().is_empty() {
        "default"
    } else {
        cfg.model.trim()
    };
    if ui_state.assistant.has_api_key() {
        ToolProbeStatus::Ready {
            detail: format!("{provider} ({model}) · key loaded in session"),
        }
    } else {
        ToolProbeStatus::Available {
            detail: format!("{provider} ({model}) · enter or unlock API key in panel"),
        }
    }
}

pub(crate) fn render_tool_row(
    ui: &mut egui::Ui,
    name: &str,
    status: &ToolProbeStatus,
    theme: &UiTheme,
) {
    let color = status_color(status, theme);
    ui.horizontal(|ui| {
        let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
        ui.painter().circle_filled(dot_rect.center(), 3.2, color);
        ui.label(RichText::new(name).strong().color(theme.text_primary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(status.label())
                        .font(small_mono_font_id(ui))
                        .color(color),
                )
                .wrap_mode(egui::TextWrapMode::Extend),
            );
        });
    });
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.add(
            egui::Label::new(
                RichText::new(status.detail())
                    .font(small_mono_font_id(ui))
                    .color(theme.text_muted),
            )
            .wrap(),
        );
    });
}

/// Quiet neutral hairline micro-badge for runtime/library/env labels without bright capsules.
pub(crate) fn muted_tag(ui: &mut egui::Ui, label: &str, theme: &UiTheme) {
    Frame::new()
        .fill(theme.surface_elevated)
        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(label)
                        .font(small_mono_font_id(ui))
                        .color(theme.text_muted),
                )
                .wrap_mode(egui::TextWrapMode::Extend),
            );
        });
}

pub(crate) fn status_color(status: &ToolProbeStatus, theme: &UiTheme) -> Color32 {
    match status {
        ToolProbeStatus::Ready { .. } => theme.success,
        ToolProbeStatus::Available { .. } | ToolProbeStatus::Checking => theme.accent_hover,
        ToolProbeStatus::Unavailable { .. } | ToolProbeStatus::Disabled { .. } => theme.text_muted,
        ToolProbeStatus::Error { .. } => theme.danger,
    }
}
