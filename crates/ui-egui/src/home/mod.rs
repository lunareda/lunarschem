// SPDX-License-Identifier: GPL-3.0-or-later
//! Full-screen Start / Home page navigation rail, full-width multi-column `Start`
//! dashboard (Quick Actions, Recents, Featured Examples, and bottom Environment & PDKs),
//! and subpage router.

pub(crate) mod pages;
pub(crate) mod prefs;
pub mod samples;
pub(crate) mod settings;
pub(crate) mod status;
pub(crate) mod thumbs;

use egui::{CornerRadius, CursorIcon, Pos2, Rect, RichText, Stroke, StrokeKind, Vec2};
use ferroschem_core::Document;

use crate::app::types::RecentDocEntry;
use crate::app::{AppView, FerroSchemUi, HomeSection, ShellLayoutSnapshot};
use crate::home::pages::{
    render_recent_card_grid, render_sample_card_grid, show_home_examples, show_home_recents,
};
use crate::home::prefs::show_home_preferences;
use crate::home::samples::{BuiltinSample, builtin_samples};
use crate::home::settings::{show_home_about, show_home_shortcuts};
use crate::home::status::show_environment_status_panel;
use crate::home::thumbs::clickable_card_with_emphasis;
use crate::style::icons::{IconId, icon_label_button, paint_icon};
use crate::style::theme::UiTheme;
use crate::style::typography::{
    muted_caption, page_heading, panel_title, section_heading, small_mono_font_id,
};

const NAV_ITEMS: [(HomeSection, IconId, &str, &str); 6] = [
    (HomeSection::Start, IconId::Home, "Start", "Start"),
    (HomeSection::Recents, IconId::Clock, "Recents", "Recents"),
    (
        HomeSection::Examples,
        IconId::LayoutGrid,
        "Examples",
        "Examples",
    ),
    (
        HomeSection::Preferences,
        IconId::Sliders,
        "Preferences",
        "Prefs",
    ),
    (
        HomeSection::Shortcuts,
        IconId::Keyboard,
        "Keyboard shortcuts",
        "Keys",
    ),
    (
        HomeSection::About,
        IconId::Info,
        "About FerroSchem",
        "About",
    ),
];

/// Render the full-screen Start / Home page (ADR 0004).
pub fn show_home_page(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let metrics = ui_state.typography.metrics();
    let screen_w = ctx.screen_rect().width();
    let narrow = screen_w < 720.0;
    let back_title = match ui_state.session.document {
        Document::Symbol(_) => "Back to Symbol",
        Document::Schematic(_) => "Back to Schematic",
    };

    if narrow {
        egui::TopBottomPanel::top("home_nav_bar")
            .frame(theme.bar_frame())
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let back_resp = icon_label_button(
                        ui,
                        IconId::ArrowLeft,
                        "Back [Esc]",
                        false,
                        theme.text_primary,
                    );
                    if back_resp.clicked() {
                        ui_state.view = AppView::Workspace;
                    }
                    layout.register_rect("home.back", back_resp.rect);

                    ui.separator();
                    for (section, icon, full_label, short_label) in NAV_ITEMS {
                        let selected = ui_state.home_section == section;
                        let resp = icon_label_button(
                            ui,
                            icon,
                            short_label,
                            selected,
                            if selected {
                                theme.accent
                            } else {
                                theme.text_primary
                            },
                        );
                        if resp.clicked() {
                            ui_state.home_section = section;
                        }
                        layout.register_rect(format!("home.nav.{full_label}"), resp.rect);
                    }

                    if let Some(status) = ui_state.persistence_status.as_ref() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let resp =
                                crate::shell::render_persistence_badge(ui, status, theme, true);
                            layout.register_rect("home.persistence_status", resp.rect);
                        });
                    }
                });
            });
    } else {
        egui::SidePanel::left("home_nav_sidebar")
            .resizable(false)
            .exact_width(metrics.home_sidebar_width)
            .frame(theme.rail_frame())
            .show(ctx, |ui| {
                let rail_w = ui.available_width().max(120.0);
                let back_resp = rail_back_row(ui, back_title, rail_w, theme);
                if back_resp.clicked() {
                    ui_state.view = AppView::Workspace;
                }
                layout.register_rect("home.back", back_resp.rect);

                ui.add_space(14.0);
                ui.label(panel_title("FerroSchem", theme));
                ui.label(muted_caption("Schematic Capture & Netlister", theme));
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);

                for (idx, (section, icon, full_label, _)) in NAV_ITEMS.iter().enumerate() {
                    if idx == 3 {
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);
                    }
                    let selected = ui_state.home_section == *section;
                    let resp = nav_rail_item(ui, *icon, full_label, selected, rail_w, theme);
                    if resp.clicked() {
                        ui_state.home_section = *section;
                    }
                    layout.register_rect(format!("home.nav.{full_label}"), resp.rect);
                    ui.add_space(2.0);
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(4.0);
                    if let Some(status) = ui_state.persistence_status.as_ref() {
                        let resp = crate::shell::render_persistence_badge(ui, status, theme, false);
                        layout.register_rect("home.persistence_status", resp.rect);
                        ui.add_space(4.0);
                    }
                    ui.label(muted_caption(ui_state.env_status.runtime.label(), theme));
                    ui.separator();
                });
            });
    }

    let inner_margin = if narrow { 14 } else { 24 };
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme.surface_base)
                .inner_margin(inner_margin),
        )
        .show(ctx, |ui| {
            let content_w = ui.available_width().max(180.0);
            egui::ScrollArea::vertical()
                .id_salt("home_content_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(content_w);
                    ui.set_max_width(content_w);
                    match ui_state.home_section {
                        HomeSection::Start => show_home_start_content(ui_state, ui, theme, layout),
                        HomeSection::Recents => show_home_recents(ui_state, ui, theme, layout),
                        HomeSection::Examples => show_home_examples(ui_state, ui, theme, layout),
                        HomeSection::Preferences => {
                            show_home_preferences(ui_state, ui, theme, layout)
                        }
                        HomeSection::Shortcuts => show_home_shortcuts(ui_state, ui, theme, layout),
                        HomeSection::About => show_home_about(ui_state, ui, theme),
                    }
                });
        });
}

fn show_home_start_content(
    ui_state: &mut FerroSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    ui.label(page_heading("Start", theme));
    ui.label(muted_caption(
        "Create a schematic or symbol, resume recent work, browse curated examples, or inspect live toolchain & PDK status.",
        theme,
    ));
    ui.add_space(12.0);

    // 1. Quick Actions row (whole-card clickable, full width)
    let avail_w = ui.available_width().max(180.0);
    let spacing = ui.spacing().item_spacing.x;
    let action_cols: usize = if avail_w >= 540.0 {
        3
    } else if avail_w >= 340.0 {
        2
    } else {
        1
    };
    let card_outer_w = ((avail_w - spacing * (action_cols.saturating_sub(1) as f32))
        / (action_cols as f32))
        .max(150.0);
    let card_inner_w = (card_outer_w - 22.0).max(128.0);
    let action_subtitle_h = (ui_state.typography.metrics().caption_size * 2.7).max(30.0);

    let actions: [(IconId, &str, &str, &str, u8); 3] = [
        (
            IconId::Plus,
            "New Blank Schematic",
            "Create an empty .fsch sheet",
            "home.new_schematic",
            0,
        ),
        (
            IconId::EditSymbol,
            "New Blank Symbol",
            "Design a custom .fsym part",
            "home.new_symbol",
            1,
        ),
        (
            IconId::Upload,
            "Open File...",
            "Load .sch, .fsch, .sym, or .fsym",
            "home.open_file",
            2,
        ),
    ];

    let mut triggered_action: Option<u8> = None;
    for chunk in actions.chunks(action_cols) {
        ui.horizontal_top(|ui| {
            for &(icon, title, subtitle, reg_id, action_id) in chunk {
                let primary = action_id == 0;
                let card_resp = ui
                    .allocate_ui(Vec2::new(card_outer_w, 0.0), |ui| {
                        clickable_card_with_emphasis(
                            ui,
                            theme,
                            card_inner_w,
                            primary,
                            |ui, hovered| {
                                let icon_col = if primary || hovered {
                                    theme.accent_hover
                                } else {
                                    theme.text_muted
                                };
                                ui.horizontal(|ui| {
                                    let (icon_rect, _) = ui.allocate_exact_size(
                                        Vec2::splat(15.0),
                                        egui::Sense::hover(),
                                    );
                                    paint_icon(ui.painter(), icon_rect, icon, icon_col);
                                    ui.label(
                                        RichText::new(title).strong().color(theme.text_primary),
                                    );
                                });
                                ui.add_space(4.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(card_inner_w, action_subtitle_h),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(muted_caption(subtitle, theme)).wrap(),
                                        );
                                    },
                                );
                            },
                        )
                        .0
                    })
                    .inner;
                layout.register_rect(reg_id, card_resp.rect);
                if card_resp.clicked() {
                    triggered_action = Some(action_id);
                }
            }
        });
        ui.add_space(4.0);
    }

    match triggered_action {
        Some(0) => {
            ui_state.open_new_tab();
            ui_state.view = AppView::Workspace;
        }
        Some(1) => {
            ui_state.open_new_symbol_tab();
        }
        Some(2) => {
            ui_state.request_open_file();
        }
        _ => {}
    }

    ui.add_space(12.0);

    // 2. Recent Files (full-width multi-column flex PreviewCard grid, up to 4 + "View all →")
    ui.horizontal(|ui| {
        ui.label(section_heading("Recent", theme));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if flat_section_link(ui, "View all ->", theme).clicked() {
                ui_state.home_section = HomeSection::Recents;
            }
        });
    });
    ui.add_space(4.0);

    if ui_state.recent_docs.is_empty() {
        theme.card_frame().show(ui, |ui| {
            ui.set_width((avail_w - 22.0).max(160.0));
            ui.label(muted_caption(
                "No recent files yet. Open a file or start from a curated example below.",
                theme,
            ));
        });
    } else {
        let recents_preview: Vec<(usize, RecentDocEntry)> = ui_state
            .recent_docs
            .iter()
            .take(4)
            .cloned()
            .enumerate()
            .collect();
        render_recent_card_grid(ui_state, ui, theme, layout, &recents_preview);
    }

    ui.add_space(14.0);

    // 3. Featured Examples (full-width multi-column flex PreviewCard grid + "Browse all 6 →")
    let all_samples = builtin_samples();
    let featured: Vec<&'static BuiltinSample> = all_samples.iter().filter(|s| s.featured).collect();
    ui.horizontal(|ui| {
        ui.label(section_heading("Featured Examples", theme));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if flat_section_link(ui, &format!("Browse all {} ->", all_samples.len()), theme)
                .clicked()
            {
                ui_state.home_section = HomeSection::Examples;
            }
        });
    });
    ui.add_space(6.0);
    render_sample_card_grid(ui_state, ui, theme, layout, &featured);

    ui.add_space(16.0);
    ui.separator();
    ui.add_space(12.0);

    // 4. Environment & Tools + PDKs & Symbol Libraries (always at bottom, full width)
    show_environment_status_panel(ui_state, ui, theme, layout);
}

fn flat_section_link(ui: &mut egui::Ui, label: &str, theme: &UiTheme) -> egui::Response {
    let probe = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        theme.text_muted,
    );
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(probe.size().x + 8.0, 22.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let color = if response.hovered() {
            theme.text_primary
        } else {
            theme.text_muted
        };
        let galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::TextStyle::Button.resolve(ui.style()),
            color,
        );
        ui.painter().galley(
            Pos2::new(rect.left() + 4.0, rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn rail_back_row(ui: &mut egui::Ui, label: &str, width: f32, theme: &UiTheme) -> egui::Response {
    let text_galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        theme.text_muted,
    );
    let keycap_galley =
        ui.painter()
            .layout_no_wrap("Esc".to_owned(), small_mono_font_id(ui), theme.text_muted);
    let height = (text_galley.size().y + 10.0).max(28.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect(
                rect,
                CornerRadius::same(6),
                theme.surface_elevated,
                Stroke::NONE,
                StrokeKind::Inside,
            );
        }
        let fg = if response.hovered() {
            theme.text_primary
        } else {
            theme.text_muted
        };
        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 6.0, rect.center().y - 7.0),
            Vec2::splat(14.0),
        );
        paint_icon(ui.painter(), icon_rect, IconId::ArrowLeft, fg);
        let text_galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::TextStyle::Button.resolve(ui.style()),
            fg,
        );
        ui.painter().galley(
            Pos2::new(
                icon_rect.right() + 6.0,
                rect.center().y - text_galley.size().y * 0.5,
            ),
            text_galley,
            fg,
        );

        let cap_w = keycap_galley.size().x + 10.0;
        let cap_h = keycap_galley.size().y + 4.0;
        let cap_rect = Rect::from_min_size(
            Pos2::new(rect.right() - cap_w - 4.0, rect.center().y - cap_h * 0.5),
            Vec2::new(cap_w, cap_h),
        );
        ui.painter().rect(
            cap_rect,
            CornerRadius::same(4),
            theme.surface_elevated,
            Stroke::new(1.0_f32, theme.border_subtle),
            StrokeKind::Inside,
        );
        ui.painter().galley(
            Pos2::new(
                cap_rect.center().x - keycap_galley.size().x * 0.5,
                cap_rect.center().y - keycap_galley.size().y * 0.5,
            ),
            keycap_galley,
            theme.text_muted,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn nav_rail_item(
    ui: &mut egui::Ui,
    icon: IconId,
    label: &str,
    selected: bool,
    width: f32,
    theme: &UiTheme,
) -> egui::Response {
    let text_color = if selected {
        theme.text_primary
    } else {
        theme.text_muted
    };
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        text_color,
    );
    let height = (galley.size().y + 12.0).max(30.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fg = if selected || response.hovered() {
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

        let icon_tint = if selected { theme.accent_hover } else { fg };
        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 10.0, rect.center().y - 7.5),
            Vec2::splat(15.0),
        );
        paint_icon(ui.painter(), icon_rect, icon, icon_tint);

        let galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::TextStyle::Button.resolve(ui.style()),
            fg,
        );
        let text_pos = Pos2::new(
            icon_rect.right() + 8.0,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, fg);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}
