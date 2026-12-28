// SPDX-License-Identifier: GPL-3.0-or-later
//! Categorized 2-pane `Preferences` subpage (`LOOK` / `WORK` / `RUNTIME`) for Home.

use crate::app::host_keys::with_keys;
use crate::style::typography::CANVAS_TEXT_STEP;
use egui::{
    CornerRadius, CursorIcon, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use lunarschem_render::PalettePreset;

use crate::app::docs::DocsPage;
use crate::app::{LunarSchemUi, NavigationPreset, ShellLayoutSnapshot};
use crate::components::form::Form;
use crate::components::segmented::Segmented;
use crate::components::select::Select;
use crate::home::thumbs::PrefsCategory;
use crate::home::title_with_link;
use crate::style::theme::{UiTheme, UiThemeId};
use crate::style::typography::{
    CodeFontFamily, HEADER_SIZE_RANGE, LABEL_SIZE_RANGE, MAX_CODE_FONT_SIZE, MAX_UI_FONT_SIZE,
    MIN_CODE_FONT_SIZE, MIN_UI_FONT_SIZE, SUB_HEADER_SIZE_RANGE, UiFontFamily, muted_caption,
    page_heading, panel_title, section_heading, small_mono_font_id,
};

/// Categorized 2-pane `Preferences` view (`LOOK` / `WORK` / `RUNTIME`).
pub(crate) fn show_home_preferences(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(page_heading("Preferences", theme));
    ui.label(muted_caption(
        "Customize appearance, typography, canvas navigation, simulation runtime, and AI controls.",
        theme,
    ));
    ui.add_space(12.0);
    preferences_body(ui_state, ui, theme, layout, None);
}

/// The categories and their settings, shared by the Home page and the
/// floating panel that the top bar's gear opens over a document.
///
/// With `detail_height`, the settings scroll on their own in that height and
/// the category list stays put.
pub(crate) fn preferences_body(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    detail_height: Option<f32>,
) {
    let avail_w = ui.available_width().clamp(240.0, 960.0);
    let two_pane = avail_w >= 620.0;
    let active_cat = ui_state.home_ui.prefs_category;

    theme.card_frame().show(ui, |ui| {
        let inner_w = (avail_w - 22.0).max(200.0);
        ui.set_width(inner_w);
        ui.set_max_width(inner_w);

        if two_pane {
            let nav_w = 186.0_f32;
            let detail_w = (inner_w - nav_w - 24.0).max(220.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui(Vec2::new(nav_w, 0.0), |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(nav_w);
                        ui.set_max_width(nav_w);
                        let mut prev_group = "";
                        for cat in PrefsCategory::all() {
                            if cat.group() != prev_group {
                                if !prev_group.is_empty() {
                                    ui.add_space(10.0);
                                }
                                ui.label(
                                    RichText::new(cat.group())
                                        .font(small_mono_font_id(ui))
                                        .color(theme.text_muted),
                                );
                                ui.add_space(4.0);
                                prev_group = cat.group();
                            }
                            let selected = active_cat == cat;
                            let resp = prefs_cat_row(ui, cat.label(), selected, nav_w, theme);
                            if resp.clicked() {
                                ui_state.home_ui.prefs_category = cat;
                            }
                            layout.register_rect(format!("prefs.cat.{}", cat.label()), resp.rect);
                            ui.add_space(2.0);
                        }
                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(8.0);
                        let restore_resp = ui
                            .button("Restore Defaults")
                            .on_hover_cursor(CursorIcon::PointingHand);
                        if restore_resp.clicked() {
                            restore_preference_defaults(ui_state);
                        }
                        layout.register_rect("prefs.restore_defaults", restore_resp.rect);
                        ui.add_space(4.0);
                        reset_layout_button(ui_state, ui, layout);
                    });
                });

                ui.add_space(4.0);
                ui.separator();
                ui.add_space(8.0);

                ui.allocate_ui(Vec2::new(detail_w, 0.0), |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(detail_w);
                        ui.set_max_width(detail_w);
                        match detail_height {
                            Some(height) => {
                                egui::ScrollArea::vertical()
                                    .id_salt("prefs_detail_scroll")
                                    .max_height(height)
                                    .min_scrolled_height(height)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        render_prefs_detail(ui_state, ui, theme, layout, detail_w);
                                    });
                            }
                            None => render_prefs_detail(ui_state, ui, theme, layout, detail_w),
                        }
                    });
                });
            });
        } else {
            let cats = Segmented::new(Some(active_cat))
                .options(PrefsCategory::all().map(|cat| (cat, cat.label())))
                .show(ui, theme);
            if let Some(cat) = cats.picked {
                ui_state.home_ui.prefs_category = cat;
            }
            for (cat, resp) in &cats.options {
                layout.register_rect(format!("prefs.cat.{}", cat.label()), resp.rect);
            }
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);
            render_prefs_detail(ui_state, ui, theme, layout, inner_w);
            ui.add_space(12.0);
            // The narrow layout has no side list, so its buttons go at the end.
            let restore_resp = ui
                .button("Restore Defaults")
                .on_hover_cursor(CursorIcon::PointingHand);
            if restore_resp.clicked() {
                restore_preference_defaults(ui_state);
            }
            layout.register_rect("prefs.restore_defaults", restore_resp.rect);
            ui.add_space(4.0);
            reset_layout_button(ui_state, ui, layout);
        }
    });
}

fn render_prefs_detail(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    pane_w: f32,
) {
    let cat = ui_state.home_ui.prefs_category;
    let title = |ui: &mut egui::Ui| {
        ui.label(panel_title(cat.label(), theme));
        ui.label(muted_caption(cat.subtitle(), theme));
    };
    let page = match cat {
        PrefsCategory::Tools => Some(ui_state.tools_docs_page()),
        PrefsCategory::Ai => Some(DocsPage::Agents),
        _ => None,
    };
    if let Some(page) = page {
        let docs = ui_state.docs.link(page);
        title_with_link(ui, theme, layout, "prefs.docs", &docs, title);
    } else {
        title(ui);
    }
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(10.0);

    match cat {
        PrefsCategory::Appearance => render_prefs_appearance(ui_state, ui, theme, layout),
        PrefsCategory::Typography => render_prefs_typography(ui_state, ui, theme, layout, pane_w),
        PrefsCategory::Navigation => render_prefs_navigation(ui_state, ui, theme, layout),
        PrefsCategory::Editing => render_prefs_editing(ui_state, ui, theme, layout),
        PrefsCategory::Simulation => render_prefs_simulation(ui_state, ui, theme, layout),
        PrefsCategory::Tools => {
            crate::home::prefs_tools::render_prefs_tools(ui_state, ui, theme, layout);
        }
        PrefsCategory::Ai => {
            crate::home::prefs_ai::render_prefs_ai(ui_state, ui, theme, layout);
            crate::assistant::history_view::show_chat_retention_pref(ui_state, ui, theme, layout);
        }
        PrefsCategory::Updates => {
            crate::home::prefs_updates::render_prefs_updates(ui_state, ui, theme, layout);
        }
    }
}

fn render_prefs_appearance(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(section_heading("UI Chrome Theme", theme));
    ui.label(muted_caption(
        "Applies to toolbars, rails, dialogs, and cards (decoupled from canvas palette).",
        theme,
    ));
    ui.add_space(6.0);
    let mut theme_id = ui_state.theme_id;
    let picked = Select::new("prefs_theme", &mut theme_id)
        .options(UiThemeId::all().map(|id| (id, id.label())))
        .width(180.0)
        .show(ui);
    if picked.changed {
        ui_state.set_theme(theme_id);
    }
    layout.register_rect("prefs.theme", picked.response.rect);

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(10.0);

    ui.label(section_heading("Schematic Canvas Palette", theme));
    ui.label(muted_caption(
        "Controls schematic wires, pins, gridlines, and symbol artwork colors.",
        theme,
    ));
    ui.add_space(6.0);
    let picked = palette_select(ui_state, ui, "prefs_palette", 220.0);
    layout.register_rect("prefs.palette", picked.rect);
    let mut follow = ui_state.canvas_follows_theme();
    let follow_resp = ui
        .checkbox(&mut follow, "Canvas follows app theme")
        .on_hover_text("Picking an app theme also changes the canvas")
        .on_hover_cursor(CursorIcon::PointingHand);
    if follow_resp.changed() {
        ui_state.set_canvas_follows_theme(follow);
    }
    layout.register_rect("prefs.palette.follow", follow_resp.rect);

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(10.0);
    ui.label(section_heading("Canvas", theme));
    ui.add_space(6.0);
    let hint = ui
        .checkbox(
            &mut ui_state.empty_canvas_hint,
            "Show first steps on an empty document",
        )
        .on_hover_text("Place part, Wire and Open example while nothing is drawn");
    layout.register_rect("prefs.empty_canvas_hint", hint.rect);
    let hist_bar = ui
        .checkbox(
            &mut ui_state.show_history_bar,
            "Show bottom History timeline bar",
        )
        .on_hover_text("Live timeline scrubber along the bottom of Desktop/Tablet windows");
    layout.register_rect("prefs.show_history_bar", hist_bar.rect);
    let status = ui
        .checkbox(
            &mut ui_state.status_bar,
            "Status bar instead of the floating pill",
        )
        .on_hover_text("Zoom, grid, run, save and selection state in a bar along the bottom");
    layout.register_rect("prefs.status_bar", status.rect);
    let popups = ui
        .checkbox(
            &mut ui_state.double_click_popup_editor,
            "Open popup dialog on double-click for components, sources & directives",
        )
        .on_hover_text(
            "When checked, double-clicking a component, source, or SPICE directive opens a dedicated dialog instead of expanding the Inspector",
        );
    layout.register_rect("prefs.double_click_popup_editor", popups.rect);

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(10.0);
    crate::home::prefs_startup::render_prefs_startup(ui_state, ui, theme, layout);
}

fn render_prefs_typography(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    pane_w: f32,
) {
    ui.label(section_heading("Font Families", theme));
    ui.add_space(6.0);
    Form::new("prefs_fonts").show(ui, |form| {
        form.row("UI Font:", |ui| {
            let mut font = ui_state.typography.ui_font;
            let picked = Select::new("prefs_ui_font", &mut font)
                .options(UiFontFamily::all().map(|f| (f, f.label())))
                .width(200.0)
                .show(ui);
            if picked.changed {
                ui_state.set_ui_font(font);
            }
            layout.register_rect("prefs.font.ui", picked.response.rect);
        });
        form.row("Code Font:", |ui| {
            let fonts = Segmented::new(Some(ui_state.typography.code_font))
                .options(CodeFontFamily::all().map(|f| (f, f.label())))
                .show(ui, theme);
            if let Some(font) = fonts.picked {
                ui_state.set_code_font(font);
            }
            for (font, resp) in &fonts.options {
                layout.register_rect(format!("prefs.font.code.{}", font.slug()), resp.rect);
            }
        });
    });

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(10.0);

    ui.label(section_heading("Scale & Sizing", theme));
    ui.add_space(6.0);
    Form::new("prefs_sizes").show(ui, |form| {
        form.row("UI Base Size:", |ui| {
            let mut ui_size = ui_state.typography.ui_size;
            let slider = ui.add_enabled(
                !ui_state.typography.compact,
                egui::Slider::new(&mut ui_size, MIN_UI_FONT_SIZE..=MAX_UI_FONT_SIZE)
                    .step_by(0.5)
                    .suffix(" pt"),
            );
            if slider.changed() {
                ui_state.set_ui_font_size(ui_size);
            }
            layout.register("prefs.font.ui_size");
            let compact = ui
                .checkbox(&mut ui_state.typography.compact, "Compact (12 pt)")
                .on_hover_text("Smaller text with tighter spacing and bars");
            layout.register_rect("prefs.font.compact", compact.rect);
        });
        for (label, id, range, which) in [
            ("Headers:", "prefs.font.header", HEADER_SIZE_RANGE, 0),
            (
                "Sub-headers:",
                "prefs.font.sub_header",
                SUB_HEADER_SIZE_RANGE,
                1,
            ),
            ("Labels:", "prefs.font.label", LABEL_SIZE_RANGE, 2),
        ] {
            let roles = ui_state.typography.roles();
            let typo = &mut ui_state.typography;
            let (slot, current) = match which {
                0 => (&mut typo.header_size, roles.header),
                1 => (&mut typo.sub_header_size, roles.sub_header),
                _ => (&mut typo.label_size, roles.label),
            };
            form.row(label, |ui| {
                let mut auto = slot.is_none();
                if ui
                    .checkbox(&mut auto, "Auto")
                    .on_hover_text("Follow the base size")
                    .changed()
                {
                    *slot = (!auto).then_some(current);
                }
                let mut size = slot.unwrap_or(current);
                if ui
                    .add_enabled(
                        !auto,
                        egui::Slider::new(&mut size, range.0..=range.1)
                            .step_by(0.5)
                            .suffix(" pt"),
                    )
                    .changed()
                {
                    *slot = Some(size);
                }
            });
            layout.register(id);
        }
        form.row("Schematic Text:", |ui| {
            // How big schematic and symbol text is drawn, whatever size the file gives it.
            let mut percent = ui_state.typography.sanitized().canvas_text_percent;
            let range = lunarschem_render::TEXT_SCALE_PERCENT_RANGE;
            let slider = ui.add(
                egui::Slider::new(&mut percent, *range.start()..=*range.end())
                    .step_by(f64::from(CANVAS_TEXT_STEP))
                    .suffix(" %"),
            );
            if slider.changed() {
                ui_state.set_canvas_text_percent(percent);
            }
            layout.register("prefs.canvas_text");
        });
        form.row("Code Font Size:", |ui| {
            let mut code_size = ui_state.typography.code_size;
            if ui
                .add(
                    egui::Slider::new(&mut code_size, MIN_CODE_FONT_SIZE..=MAX_CODE_FONT_SIZE)
                        .step_by(0.5)
                        .suffix(" pt"),
                )
                .changed()
            {
                ui_state.set_code_font_size(code_size);
            }
            layout.register("prefs.font.code_size");
        });
    });
    ui.add_space(4.0);
    if ui.button("Reset Fonts").clicked() {
        ui_state.reset_typography();
    }
    layout.register("prefs.font.reset");

    ui.add_space(10.0);
    Frame::new()
        .fill(theme.surface_elevated)
        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_max_width((pane_w - 22.0).max(160.0));
            ui.horizontal_wrapped(|ui| {
                ui.label(panel_title("Panel Title", theme));
                ui.label(muted_caption(">", theme));
                ui.label(section_heading("Section Heading", theme));
                ui.label(muted_caption(">", theme));
                ui.label("Body & Field Label");
                ui.label(muted_caption("|", theme));
                ui.label(RichText::new("M1 out in 0 sky130_nfet").monospace());
            });
        });
}

fn render_prefs_navigation(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(section_heading("Canvas Navigation", theme));
    ui.add_space(6.0);
    Form::new("prefs_nav").show(ui, |form| {
        form.row("Preset:", |ui| {
            let presets = Segmented::new(Some(ui_state.navigation.preset))
                .options(NavigationPreset::all().map(|preset| (preset, preset.label())))
                .show(ui, theme);
            if let Some(preset) = presets.picked {
                ui_state.navigation.apply_preset(preset);
            }
            for (preset, resp) in &presets.options {
                layout.register_rect(format!("prefs.nav.{}", preset.slug()), resp.rect);
            }
        });
    });
    ui.add_space(4.0);
    ui.label(muted_caption(ui_state.navigation.preset.summary(), theme));
    ui.add_space(8.0);
    let mod_key = crate::app::types::primary_mod_label();
    ui.checkbox(
        &mut ui_state.navigation.scroll_zooms,
        RichText::new(format!(
            "Scroll wheel zooms (off = 2D scroll pans, {mod_key}Scroll zooms)"
        ))
        .color(theme.text_primary),
    );
    layout.register("prefs.nav.scroll_zooms");
}

fn render_prefs_editing(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(section_heading("Undo History", theme));
    ui.add_space(6.0);
    ui.checkbox(
        &mut ui_state.keep_history,
        RichText::new("Keep undo history after closing").color(theme.text_primary),
    );
    layout.register("prefs.edit.keep_history");
    ui.label(muted_caption(
        "Reopening an unchanged file brings back its undo steps and bookmarks. Kept on this \
         device only, never in the design folder. Unsaved work is recovered either way.",
        theme,
    ));
    // In the browser, histories go with the stored tabs and leave with them.
    if ui_state.history_store_available() {
        ui.add_space(6.0);
        let forget = ui
            .button("Delete Kept Histories")
            .on_hover_cursor(CursorIcon::PointingHand);
        if forget.clicked() {
            ui_state.forget_kept_histories();
        }
        layout.register_rect("prefs.edit.forget_histories", forget.rect);
    }
}

fn render_prefs_simulation(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(section_heading("Simulation Workflow", theme));
    ui.add_space(6.0);
    ui.checkbox(
        &mut ui_state.auto_fit_on_sim,
        RichText::new("Auto-fit schematic when running simulation").color(theme.text_primary),
    );
    layout.register("prefs.sim.auto_fit_on_sim");
    ui.label(muted_caption(
        format!(
            "{} or SplitRight opens.",
            with_keys(
                "Frames the schematic cleanly inside the unoccluded viewport when Run",
                "F5"
            )
        ),
        theme,
    ));
    ui.add_space(6.0);
    ui.checkbox(
        &mut ui_state.probe_after_sim,
        RichText::new("Switch to Probe [P] when a simulation finishes").color(theme.text_primary),
    );
    layout.register("prefs.sim.probe_after_sim");
    ui.label(muted_caption(
        "Only from the Select tool, on the schematic that ran; Esc returns to Select.",
        theme,
    ));
    crate::sim::web::show_web_sim_backend_controls(ui_state, ui, theme, layout, "prefs.sim");
}

fn reset_layout_button(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    layout: &mut ShellLayoutSnapshot,
) {
    let response = ui
        .button("Reset Layout")
        .on_hover_text("Panels, dock sizes and positions back to their defaults")
        .on_hover_cursor(CursorIcon::PointingHand);
    if response.clicked() {
        ui_state.reset_panel_layout();
    }
    layout.register_rect("prefs.reset_layout", response.rect);
}

fn restore_preference_defaults(ui_state: &mut LunarSchemUi) {
    ui_state.set_theme(UiThemeId::default());
    ui_state.set_palette_choice(None);
    ui_state.reset_typography();
    ui_state
        .navigation
        .apply_preset(NavigationPreset::default());
    ui_state.auto_fit_on_sim = true;
    ui_state.probe_after_sim = true;
    ui_state.keep_history = true;
    ui_state.empty_canvas_hint = true;
    ui_state.show_history_bar = true;
    ui_state.status_bar = false;
    ui_state.double_click_popup_editor = true;
    ui_state.docs.reset_address();
    ui_state.startup_layout = crate::app::startup::StartupLayout::default();
    ui_state.set_show_ai_features(false);
    ui_state.assistant.settings.compact = false;
}

fn prefs_cat_row(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    width: f32,
    theme: &UiTheme,
) -> egui::Response {
    let fg = if selected {
        theme.text_primary
    } else {
        theme.text_muted
    };
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        fg,
    );
    let height = (galley.size().y + 10.0).max(28.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    super::name_entry(ui, &response, selected, label);
    if ui.is_rect_visible(rect) {
        let row_fg = if selected || response.hovered() {
            theme.text_primary
        } else {
            theme.text_muted
        };
        let bg = if selected {
            theme.surface_elevated
        } else if response.hovered() {
            theme.surface_elevated.linear_multiply(0.65)
        } else {
            egui::Color32::TRANSPARENT
        };
        let stroke = if selected {
            Stroke::new(1.0_f32, theme.border_subtle)
        } else {
            Stroke::NONE
        };
        ui.painter()
            .rect(rect, CornerRadius::same(6), bg, stroke, StrokeKind::Inside);
        if selected {
            let accent_bar = Rect::from_min_size(
                Pos2::new(rect.left() + 2.0, rect.top() + 5.0),
                Vec2::new(3.0, rect.height() - 10.0),
            );
            ui.painter()
                .rect_filled(accent_bar, CornerRadius::same(2), theme.accent);
        }
        let galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::TextStyle::Button.resolve(ui.style()),
            row_fg,
        );
        ui.painter().galley(
            Pos2::new(rect.left() + 12.0, rect.center().y - galley.size().y * 0.5),
            galley,
            row_fg,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// The canvas palette dropdown: "Match app theme" first, then every palette.
pub(crate) fn palette_select(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    id_salt: &str,
    width: f32,
) -> egui::Response {
    let mut choice = ui_state.palette_override;
    let tooltip = format!(
        "The canvas changes with the app theme (now {})",
        ui_state.theme_id.canvas_palette().label()
    );
    let width = width.min(ui.available_width() - 24.0).max(80.0);
    let picked = Select::new(id_salt, &mut choice)
        .option_with_tooltip(None, "Match app theme", tooltip)
        .options(PalettePreset::all().map(|p| (Some(p), p.label())))
        .width(width)
        .show(ui);
    if picked.changed {
        ui_state.set_palette_choice(choice);
    }
    picked.response
}
