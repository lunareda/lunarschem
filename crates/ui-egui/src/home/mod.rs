// SPDX-License-Identifier: GPL-3.0-or-later
//! Full-screen Start / Home page: a menu card that folds to an icon rail, the
//! `Start` page (actions, a tool status line, recents, examples) and the subpage router.

pub(crate) mod about;
pub(crate) mod pages;
pub(crate) mod prefs;
pub(crate) mod prefs_ai;
mod prefs_ai_limits;
pub(crate) mod prefs_startup;
pub(crate) mod prefs_tools;
mod prefs_updates;
pub mod samples;
pub(crate) mod settings;
pub(crate) mod status;
pub(crate) mod status_line;
pub(crate) mod thumbs;
pub(crate) mod workspace;
pub(crate) mod workspace_files;
pub(crate) mod workspace_settings;

use egui::{
    CornerRadius, CursorIcon, Pos2, Rect, RichText, Stroke, StrokeKind, Vec2, WidgetInfo,
    WidgetType,
};
use lunarschem_core::Document;

use crate::app::docs::DocsPage;
use crate::app::types::RecentDocEntry;
use crate::app::{AppView, HomeSection, LunarSchemUi, ShellLayoutSnapshot};
use crate::components::card_header::CardHeader;
use crate::components::docs_link::DocsLink;
use crate::components::menu::menu_button;
use crate::home::about::show_home_about;
use crate::home::pages::{
    render_recent_card_grid, render_sample_card_grid, show_home_examples, show_home_recents,
};
use crate::home::prefs::show_home_preferences;
use crate::home::samples::{BuiltinSample, builtin_samples};
use crate::home::settings::show_home_shortcuts;
use crate::home::status::{show_environment_page, show_libraries_page};
use crate::home::status_line::show_status_line;
use crate::home::thumbs::clickable_card_with_emphasis;
use crate::style::icons::{IconId, icon_label_button, paint_icon};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, page_heading, section_heading, small_mono_font_id};

/// Menu entries: section, icon, label (also the control id `home.nav.<label>`).
const NAV_ITEMS: [(HomeSection, IconId, &str); 9] = [
    (HomeSection::Start, IconId::Home, "Start"),
    (HomeSection::Recents, IconId::Clock, "Recents"),
    (HomeSection::Examples, IconId::LayoutGrid, "Examples"),
    (HomeSection::Workspace, IconId::BoxSelect, "Workspace"),
    (HomeSection::Libraries, IconId::FileText, "Libraries"),
    (HomeSection::Environment, IconId::Terminal, "Environment"),
    (HomeSection::Preferences, IconId::Sliders, "Preferences"),
    (
        HomeSection::Shortcuts,
        IconId::Keyboard,
        "Keyboard shortcuts",
    ),
    (HomeSection::About, IconId::Info, "About LunarSchem"),
];
/// Entries from here on sit under the divider.
const NAV_DIVIDER: usize = 6;
/// Under this window width the menu starts folded.
const NARROW: f32 = 720.0;
const RAIL_WIDTH: f32 = 52.0;

/// Render the full-screen Start / Home page (ADR 0004): a menu card on the left that
/// folds to an icon rail, and the selected page. The top bar is drawn before this.
pub fn show_home_page(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.home_ui.visible {
        ui_state.home_ui.visible = true;
        ui_state.home_ui.request_missing_check();
    }
    let phone = crate::shell::phone::is_phone(ctx);
    if phone {
        // One column: the menu becomes a row of tabs under the top bar.
        show_phone_home_tabs(ui_state, ctx, theme, layout);
    } else {
        show_home_menu(ui_state, ctx, theme, layout);
    }

    let narrow = phone || ctx.screen_rect().width() < NARROW;
    let inner_margin = if phone {
        10
    } else if narrow {
        14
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
                        HomeSection::Libraries => {
                            let docs = ui_state.docs.link(DocsPage::Pdk);
                            title_with_link(
                                ui,
                                theme,
                                layout,
                                "home.libraries.docs",
                                &docs,
                                |ui| {
                                    ui.label(page_heading("Libraries", theme));
                                    ui.label(muted_caption(
                                        "PDKs, symbol libraries and PDK variables.",
                                        theme,
                                    ));
                                },
                            );
                            ui.add_space(12.0);
                            show_libraries_page(ui_state, ui, theme, layout);
                        }
                        HomeSection::Workspace => {
                            crate::home::workspace::show_workspace_page(
                                ui_state, ui, theme, layout,
                            );
                        }
                        HomeSection::Environment => {
                            page_title(
                                ui,
                                theme,
                                "Environment",
                                "Simulators, scripting, the assistant and storage on this host.",
                            );
                            show_environment_page(ui_state, ui, theme, layout);
                        }
                        HomeSection::Preferences => {
                            show_home_preferences(ui_state, ui, theme, layout)
                        }
                        HomeSection::Shortcuts => show_home_shortcuts(ui_state, ui, theme, layout),
                        HomeSection::About => show_home_about(ui_state, ui, theme),
                    }
                });
        });

    show_pending_pdk_sample_dialog(ui_state, ctx, theme, layout);
}

fn show_pending_pdk_sample_dialog(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(sample_id) = ui_state.pending_pdk_sample else {
        return;
    };
    let Some(sample) = builtin_samples().iter().find(|s| s.id == sample_id) else {
        ui_state.pending_pdk_sample = None;
        return;
    };
    let Some(pack_id) = sample.requires_pdk else {
        ui_state.pending_pdk_sample = None;
        ui_state.open_sample(sample);
        return;
    };
    let Some(pack) = lunarschem_engine::find_pdk_pack(pack_id) else {
        ui_state.pending_pdk_sample = None;
        ui_state.open_sample(sample);
        return;
    };

    let status = ui_state
        .pdk_pack_states
        .get(pack_id)
        .cloned()
        .unwrap_or_default();
    let progress = match status {
        lunarschem_engine::PdkPackStatus::Downloading { received, total } => {
            Some((received, total))
        }
        _ => None,
    };
    let downloading = progress.is_some();
    let err_msg = match &status {
        lunarschem_engine::PdkPackStatus::Error(err) => Some(err.as_str()),
        _ => None,
    };

    let enter = std::mem::take(&mut ui_state.dialog_enter);
    let primary_label = if downloading {
        "Downloading...".to_owned()
    } else {
        format!("Install {}", pack.name)
    };
    let outcome = crate::components::dialog::Dialog::new(
        crate::components::dialog::DialogButton::id(&primary_label, "pdk.dialog.install"),
        crate::components::dialog::DialogButton::id("Cancel", "pdk.dialog.cancel"),
    )
    .extra(crate::components::dialog::DialogButton::id(
        "Open anyway",
        "pdk.dialog.open_anyway",
    ))
    .error(err_msg)
    .enter(enter && !downloading)
    .show_modal(
        ctx,
        theme,
        egui::Id::new("pdk_pack_confirm_dialog"),
        layout,
        |ui| {
            ui.label(section_heading(sample.title, theme));
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "This example uses {} ({}, ~{} MB, {}). Install the optional pack now so \
                     all PDK symbols and SPICE models resolve automatically.",
                        pack.name, pack.version, pack.approx_size_mb, pack.license
                    ))
                    .color(theme.text_primary),
                )
                .wrap(),
            );
            if let Some((received, total)) = progress {
                ui.add_space(4.0);
                show_pack_progress(ui, theme, received, total);
            }
        },
    );

    match outcome {
        Some(crate::components::dialog::DialogOutcome::Primary) if !downloading => {
            ui_state.request_install_pdk_pack(pack_id);
        }
        Some(crate::components::dialog::DialogOutcome::Extra) => {
            ui_state.pending_pdk_sample = None;
            ui_state.open_sample(sample);
        }
        Some(crate::components::dialog::DialogOutcome::Cancel) => {
            ui_state.pending_pdk_sample = None;
        }
        _ => {}
    }
}

/// The menu card on the left that folds to an icon rail.
fn show_home_menu(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let metrics = ui_state.typography.metrics();
    let narrow = ctx.screen_rect().width() < NARROW;
    let folded = if narrow {
        !ui_state.home_ui.menu_open_narrow
    } else {
        ui_state.home_menu_collapsed
    };
    let width = if folded {
        RAIL_WIDTH + 20.0
    } else {
        metrics.home_sidebar_width
    };
    egui::SidePanel::left("home_nav_sidebar")
        .resizable(false)
        .exact_width(width)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(theme.surface_base)
                .inner_margin(egui::Margin {
                    left: 10,
                    right: 0,
                    top: 10,
                    bottom: 10,
                }),
        )
        .show(ctx, |ui| {
            let height = ui.available_height();
            theme.card_frame().show(ui, |ui| {
                ui.set_min_height((height - 22.0).max(0.0));
                ui.set_width(ui.available_width());
                show_menu_card(ui_state, ui, theme, layout, folded, narrow);
            });
        });
}

/// On a phone, Home's menu as a row of tabs: the main sections, then More
/// with the rest.
fn show_phone_home_tabs(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let (tabs, more): (Vec<_>, Vec<_>) = NAV_ITEMS
        .into_iter()
        .partition(|(section, ..)| PHONE_TABS.contains(section));
    egui::TopBottomPanel::top("home_phone_tabs")
        .exact_height(44.0)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("home_phone_tabs_scroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        for (section, icon, label) in tabs {
                            let selected = ui_state.home_section == section;
                            let tab = icon_label_button(
                                ui,
                                icon,
                                phone_tab_label(section, label),
                                selected,
                                theme.text_primary,
                            );
                            layout.register_rect(format!("home.tab.{label}"), tab.rect);
                            if tab.clicked() {
                                ui_state.home_section = section;
                            }
                        }
                        let button = menu_button(ui, "More", |ui| {
                            for (section, icon, label) in &more {
                                let selected = ui_state.home_section == *section;
                                let row = icon_label_button(
                                    ui,
                                    *icon,
                                    label,
                                    selected,
                                    theme.text_primary,
                                );
                                layout.register_rect(format!("home.more.{label}"), row.rect);
                                if row.clicked() {
                                    ui_state.home_section = *section;
                                    ui.close_menu();
                                }
                            }
                        });
                        layout.register_rect("home.tab.More", button.response.rect);
                    });
                });
        });
}

/// Sections that are tabs of their own on a phone; the rest are under More.
const PHONE_TABS: [HomeSection; 4] = [
    HomeSection::Start,
    HomeSection::Recents,
    HomeSection::Examples,
    HomeSection::Preferences,
];

/// A tab's label: the menu's own, shortened where a phone needs the room.
const fn phone_tab_label(section: HomeSection, label: &'static str) -> &'static str {
    match section {
        HomeSection::Recents => "Recent",
        _ => label,
    }
}

/// `title` with a link to the documentation at the right end of its row, or under it where the
/// two do not fit side by side.
pub(crate) fn title_with_link(
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    id: &str,
    link: &DocsLink,
    title: impl FnOnce(&mut egui::Ui),
) {
    /// The least width for both.
    const BESIDE: f32 = 620.0;
    let shown = if ui.available_width() < BESIDE {
        title(ui);
        link.show(ui, theme)
    } else {
        ui.horizontal_top(|ui| {
            ui.vertical(title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                link.show(ui, theme)
            })
            .inner
        })
        .inner
    };
    layout.register_rect(id, shown.rect);
}

fn page_title(ui: &mut egui::Ui, theme: &UiTheme, title: &str, caption: &str) {
    ui.label(page_heading(title, theme));
    ui.label(muted_caption(caption, theme));
    ui.add_space(12.0);
}

/// The menu card: header with the fold chevron, Back, the entries, and the
/// storage status at the bottom. Folded, only icons show, each with a tooltip.
fn show_menu_card(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    folded: bool,
    narrow: bool,
) {
    // Folded, the expand chevron is one more rail icon, so it sits on the
    // same vertical line as the back arrow and the section icons.
    let (fold_rect, fold_clicked) = if folded {
        let resp = rail_icon(ui, IconId::ChevronRight, "Expand menu", false, theme)
            .on_hover_text("Expand menu");
        (resp.rect, resp.clicked())
    } else {
        let header = CardHeader::new("LunarSchem")
            .fold(false)
            .show(ui, theme, |_| ());
        (header.fold_rect, header.fold_clicked)
    };
    layout.register_rect("home.menu.fold", fold_rect);
    if fold_clicked {
        if narrow {
            ui_state.home_ui.menu_open_narrow = folded;
        } else {
            ui_state.home_menu_collapsed = !folded;
        }
    }
    ui.add_space(6.0);

    let back_title = match ui_state.session.document {
        Document::Symbol(_) => "Back to Symbol",
        Document::Schematic(_) => "Back to Schematic",
    };
    let width = ui.available_width();
    let back = if folded {
        rail_icon(ui, IconId::ArrowLeft, back_title, false, theme)
            .on_hover_text(format!("{back_title} [Esc]"))
    } else {
        rail_back_row(ui, back_title, width, theme)
    };
    if back.clicked() {
        ui_state.view = AppView::Workspace;
    }
    layout.register_rect("home.back", back.rect);
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);

    for (idx, (section, icon, label)) in NAV_ITEMS.iter().enumerate() {
        if idx == NAV_DIVIDER {
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(4.0);
        }
        let selected = ui_state.home_section == *section;
        let resp = if folded {
            rail_icon(ui, *icon, label, selected, theme).on_hover_text(*label)
        } else {
            nav_rail_item(ui, *icon, label, selected, width, theme)
        };
        if resp.clicked() {
            ui_state.home_section = *section;
        }
        layout.register_rect(format!("home.nav.{label}"), resp.rect);
        ui.add_space(2.0);
    }

    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
        if let Some(status) = ui_state.persistence_status.as_ref() {
            let resp = crate::shell::render_persistence_badge(ui, status, theme, folded);
            layout.register_rect("home.persistence_status", resp.rect);
            ui.add_space(4.0);
        }
        if !folded {
            ui.label(muted_caption(ui_state.env_status.runtime.label(), theme));
        }
    });
}

/// Name an entry of a side menu for screen readers, and say whether it is the one shown.
fn name_entry(ui: &egui::Ui, response: &egui::Response, selected: bool, label: &str) {
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
}

/// An icon-only menu entry of the folded rail.
fn rail_icon(
    ui: &mut egui::Ui,
    icon: IconId,
    label: &str,
    selected: bool,
    theme: &UiTheme,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), egui::Sense::click());
    name_entry(ui, &response, selected, label);
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        if selected || hovered {
            ui.painter().rect(
                rect,
                CornerRadius::same(6),
                theme.surface_elevated,
                Stroke::NONE,
                StrokeKind::Inside,
            );
        }
        let fg = if selected || hovered {
            theme.text_primary
        } else {
            theme.text_muted
        };
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
        paint_icon(ui.painter(), icon_rect, icon, fg);
        if selected {
            let bar = Rect::from_min_size(
                Pos2::new(rect.left() + 2.0, rect.top() + 6.0),
                Vec2::new(3.0, rect.height() - 12.0),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::same(2), theme.accent);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn show_home_start_content(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    match ui_state.workspace_name() {
        Some(name) => ui.label(page_heading(format!("Start \u{00b7} {name}"), theme)),
        None => ui.label(page_heading("Start", theme)),
    };
    ui.label(muted_caption(
        "Create a schematic or symbol, open a layout or waveforms, resume recent work or start from \
         an example.",
        theme,
    ));
    ui.add_space(12.0);

    // 1. Quick Actions row (whole-card clickable, full width)
    let avail_w = ui.available_width().max(180.0);
    let spacing = ui.spacing().item_spacing.x;
    let action_cols: usize = if avail_w >= 540.0 {
        3
    } else if avail_w >= 420.0 {
        2
    } else {
        1
    };
    let card_outer_w = ((avail_w - spacing * (action_cols.saturating_sub(1) as f32))
        / (action_cols as f32))
        .max(150.0);
    let card_inner_w = (card_outer_w - 22.0).max(128.0);
    let action_subtitle_h = (ui_state.typography.metrics().caption_size * 2.7).max(30.0);

    let actions: [(IconId, &str, &str, &str, u8); 6] = [
        (
            IconId::Plus,
            "New Blank Schematic",
            "Create an empty .lsch sheet",
            "home.new_schematic",
            0,
        ),
        (
            IconId::EditSymbol,
            "New Blank Symbol",
            "Design a custom .lsym part",
            "home.new_symbol",
            1,
        ),
        (
            IconId::Upload,
            "Open File...",
            "A design, layout, waveform or model",
            "home.open_file",
            2,
        ),
        (
            IconId::BoxSelect,
            "Open Workspace...",
            "A folder with its PDK, tools and testbenches",
            "home.open_workspace_card",
            3,
        ),
        (
            IconId::LunarLayout,
            "LunarLayout",
            "Open .gds, .def, .lef or Magic .mag chip layouts",
            "home.open_layout",
            4,
        ),
        (
            IconId::LunarWave,
            "LunarWave",
            "Open .raw, .vcd or .fst results files",
            "home.open_waveforms",
            5,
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
        Some(3) => {
            ui_state.request_open_workspace();
        }
        Some(4) => ui_state.request_open_layout(),
        Some(5) => ui_state.request_open_waveforms(),
        _ => {}
    }

    ui.add_space(8.0);

    // 2. One status line for the host's tools; the full cards are on Environment.
    show_status_line(ui_state, ui, theme, layout, avail_w);
    ui.add_space(12.0);

    crate::home::workspace::show_start_workspaces(ui_state, ui, theme, layout);
    ui.add_space(12.0);

    // 3. Recent Files (full-width multi-column flex PreviewCard grid, up to 4 + "View all")
    ui.horizontal(|ui| {
        ui.label(section_heading("Recent", theme));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if flat_section_link(ui, "View all", theme).clicked() {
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
            .recents_in_display_order()
            .into_iter()
            .take(4)
            .collect();
        render_recent_card_grid(ui_state, ui, theme, layout, &recents_preview);
    }

    ui.add_space(14.0);

    // 4. Featured Examples (full-width multi-column flex PreviewCard grid + "Browse all 6")
    let all_samples = builtin_samples();
    let featured: Vec<&'static BuiltinSample> = all_samples.iter().filter(|s| s.featured).collect();
    ui.horizontal(|ui| {
        ui.label(section_heading("Featured Examples", theme));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if flat_section_link(ui, &format!("Browse all {}", all_samples.len()), theme).clicked()
            {
                ui_state.home_section = HomeSection::Examples;
            }
        });
    });
    ui.add_space(6.0);
    render_sample_card_grid(ui_state, ui, theme, layout, &featured);
}

/// How far the download of a PDK pack is, in words.
fn pack_progress_text(received: u64, total: u64) -> String {
    let megabytes = |bytes: u64| format!("{:.1}", bytes as f64 / 1_000_000.0);
    match (received, total) {
        (0, _) => "Connecting...".to_owned(),
        (_, 0) => format!("Downloading: {} MB", megabytes(received)),
        _ if received >= total => "Checking and installing...".to_owned(),
        _ => format!(
            "Downloading: {} of {} MB",
            megabytes(received),
            megabytes(total)
        ),
    }
}

/// How far the download of a PDK pack is, with a bar when its size is known.
fn show_pack_progress(ui: &mut egui::Ui, theme: &UiTheme, received: u64, total: u64) {
    let text = pack_progress_text(received, total);
    if total == 0 {
        ui.label(muted_caption(text, theme));
        return;
    }
    let fraction = (received as f32 / total as f32).clamp(0.0, 1.0);
    let width = ui.available_width().min(320.0);
    ui.add(
        egui::ProgressBar::new(fraction)
            .desired_width(width)
            .text(text),
    );
}

fn flat_section_link(ui: &mut egui::Ui, label: &str, theme: &UiTheme) -> egui::Response {
    let probe = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        theme.text_muted,
    );
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(probe.size().x + 8.0, 22.0), egui::Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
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
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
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
    name_entry(ui, &response, selected, label);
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

        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 10.0, rect.center().y - 7.5),
            Vec2::splat(15.0),
        );
        paint_icon(ui.painter(), icon_rect, icon, fg);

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

#[cfg(test)]
mod pack_progress_tests {
    use super::pack_progress_text;

    #[test]
    fn a_pack_download_says_how_far_it_is() {
        for (received, total, text) in [
            (0, 0, "Connecting..."),
            (0, 7_200_000, "Connecting..."),
            (3_140_000, 7_200_000, "Downloading: 3.1 of 7.2 MB"),
            // The server did not say how large the file is.
            (3_140_000, 0, "Downloading: 3.1 MB"),
            (7_200_000, 7_200_000, "Checking and installing..."),
        ] {
            assert_eq!(pack_progress_text(received, total), text);
        }
    }
}
