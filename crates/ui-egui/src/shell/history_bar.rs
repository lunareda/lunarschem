// SPDX-License-Identifier: GPL-3.0-or-later
//! Bottom full-width live `History` timeline scrubber bar for Desktop & Tablet,
//! plus dynamic Undo/Redo label and tooltip helpers shared across top bars and menus.

use std::borrow::Cow;

use egui::{Align, CornerRadius, CursorIcon, Layout, RichText, Stroke, Ui, Vec2};
use ferroschem_engine::EntryId;

use crate::app::FerroSchemUi;
use crate::app::types::{ShellLayoutSnapshot, primary_mod_label, shift_mod_label};
use crate::components::panel::PanelId;
use crate::components::status::{Tone, badge};
use crate::history::show_timeline_scrubber_track;
use crate::style::icons::{IconId, icon_button, icon_label_button};
use crate::style::theme::UiTheme;

/// Dynamic tooltip for Undo buttons, naming the step to be undone when available.
#[must_use]
pub(crate) fn undo_tooltip(ui_state: &FerroSchemUi) -> String {
    let mod_key = primary_mod_label();
    let hist = ui_state.session.history();
    if hist.can_undo()
        && let Some(cur) = hist.current()
    {
        format!("Undo \"{}\" [{mod_key}Z]", cur.label)
    } else {
        format!("Undo [{mod_key}Z]")
    }
}

/// Dynamic tooltip for Redo buttons, naming the step to be redone when available.
#[must_use]
pub(crate) fn redo_tooltip(ui_state: &FerroSchemUi) -> String {
    let shift_mod = shift_mod_label();
    let hist = ui_state.session.history();
    if hist.can_redo()
        && let Some(next) = hist.entries().get(hist.cursor() + 1)
    {
        format!("Redo \"{}\" [{shift_mod}Z]", next.label)
    } else {
        format!("Redo [{shift_mod}Z]")
    }
}

/// Dynamic menu label for `Edit -> Undo`.
#[must_use]
pub(crate) fn undo_menu_label(ui_state: &FerroSchemUi) -> Cow<'static, str> {
    let hist = ui_state.session.history();
    if hist.can_undo()
        && let Some(cur) = hist.current()
    {
        Cow::Owned(format!("Undo \"{}\"", cur.label))
    } else {
        Cow::Borrowed("Undo")
    }
}

/// Dynamic menu label for `Edit -> Redo`.
#[must_use]
pub(crate) fn redo_menu_label(ui_state: &FerroSchemUi) -> Cow<'static, str> {
    let hist = ui_state.session.history();
    if hist.can_redo()
        && let Some(next) = hist.entries().get(hist.cursor() + 1)
    {
        Cow::Owned(format!("Redo \"{}\"", next.label))
    } else {
        Cow::Borrowed("Redo")
    }
}

struct MarkerEntry {
    id: EntryId,
    label: String,
    diff_summary: String,
    bookmark: Option<String>,
    is_group: bool,
    step_count: usize,
}

/// Bottom full-width live `History` scrubber bar backed by `Session::history()`.
pub fn show_history_scrubber(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let metrics = ui_state.typography.metrics();
    let hier_path = ui_state.session.hier_path();
    let root_saved = hier_path
        .is_empty()
        .then_some(ui_state.saved_entry)
        .flatten();
    let panel_open = ui_state.panel_open_here(PanelId::History);

    let (len, cursor, has_archived, markers): (usize, usize, bool, Vec<MarkerEntry>) = {
        let hist = ui_state.session.history();
        let list = hist
            .entries()
            .iter()
            .map(|e| MarkerEntry {
                id: e.id,
                label: e.label.clone(),
                diff_summary: e.diff_summary.clone(),
                bookmark: e.bookmark.clone(),
                is_group: e.is_group,
                step_count: e.step_count,
            })
            .collect();
        (
            hist.len(),
            hist.cursor(),
            hist.archived_branch().is_some(),
            list,
        )
    };
    let saved_index = root_saved.and_then(|sid| markers.iter().position(|m| m.id == sid));
    let tab_id = ui_state.active_tab_id();
    let cursor_changed = ui_state.history_ui.bar_last_seen_cursor != Some((tab_id, cursor));
    ui_state.history_ui.bar_last_seen_cursor = Some((tab_id, cursor));

    let mut jump_to: Option<usize> = None;
    let mut toggle_panel = false;
    let mut hide_bar = false;

    let resp = egui::TopBottomPanel::bottom("history_scrubber_bar")
        .exact_height(metrics.history_bar_height)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Left: clickable History toggle + hierarchy sheet badge + transport controls.
                let toggle_resp = icon_label_button(
                    ui,
                    IconId::Clock,
                    "History",
                    panel_open,
                    theme.text_primary,
                )
                .on_hover_text("Toggle History timeline panel [Shift+Ctrl/Cmd+H]");
                if toggle_resp.clicked() {
                    toggle_panel = true;
                }
                layout.register_rect("history.toggle_panel", toggle_resp.rect);

                if !hier_path.is_empty() {
                    let sheet = ui_state.active_document_title();
                    badge(ui, &sheet, Tone::Info, theme);
                }

                let first_resp = icon_button(
                    ui,
                    IconId::SkipBack,
                    "First snapshot",
                    theme.text_primary,
                    cursor > 0,
                );
                if first_resp.clicked() {
                    jump_to = Some(0);
                }
                layout.register_rect("history.first", first_resp.rect);

                let prev_resp = icon_button(
                    ui,
                    IconId::StepBack,
                    "Previous snapshot",
                    theme.text_primary,
                    cursor > 0,
                );
                if prev_resp.clicked() {
                    jump_to = Some(cursor.saturating_sub(1));
                }
                layout.register_rect("history.prev", prev_resp.rect);

                let next_resp = icon_button(
                    ui,
                    IconId::StepForward,
                    "Next snapshot",
                    theme.text_primary,
                    cursor + 1 < len,
                );
                if next_resp.clicked() {
                    jump_to = Some(cursor + 1);
                }
                layout.register_rect("history.next", next_resp.rect);

                let last_resp = icon_button(
                    ui,
                    IconId::SkipForward,
                    "Latest snapshot",
                    theme.text_primary,
                    cursor + 1 < len,
                );
                if last_resp.clicked() {
                    jump_to = Some(len.saturating_sub(1));
                }
                layout.register_rect("history.last", last_resp.rect);

                ui.separator();

                // Right-side status & controls first so they never clip at large font sizes.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let hide_resp = icon_button(
                        ui,
                        IconId::Close,
                        "Hide bottom History bar (re-open from View -> History Timeline Bar)",
                        theme.text_muted,
                        true,
                    );
                    if hide_resp.clicked() {
                        hide_bar = true;
                    }
                    layout.register_rect("history.bar.hide", hide_resp.rect);

                    let step_btn = ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("Step {}/{}", cursor + 1, len.max(1)))
                                    .small()
                                    .color(theme.text_primary),
                            )
                            .corner_radius(CornerRadius::same(theme.pill_rounding))
                            .stroke(Stroke::new(1.0_f32, theme.border_subtle)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Open History panel (diffs, bookmarks, restore)");
                    if step_btn.clicked() {
                        toggle_panel = true;
                    }
                    layout.register_rect("history.step_pill", step_btn.rect);

                    let newer = len.saturating_sub(cursor + 1);
                    if newer > 0 {
                        let past_btn = ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("Past · {newer} newer"))
                                        .small()
                                        .strong()
                                        .color(theme.warning),
                                )
                                .fill(theme.warning.gamma_multiply(0.14))
                                .corner_radius(CornerRadius::same(theme.pill_rounding))
                                .stroke(Stroke::new(1.0_f32, theme.warning.gamma_multiply(0.6))),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(
                                "Viewing past snapshot — editing now replaces newer steps. Click to open History.",
                            );
                        if past_btn.clicked() {
                            toggle_panel = true;
                        }
                        layout.register_rect("history.past_pill", past_btn.rect);
                    } else if has_archived {
                        let branch_btn = ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Branch saved")
                                        .small()
                                        .color(theme.info),
                                )
                                .fill(theme.info.gamma_multiply(0.12))
                                .corner_radius(CornerRadius::same(theme.pill_rounding))
                                .stroke(Stroke::new(1.0_f32, theme.info.gamma_multiply(0.5))),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text("An overwritten branch can be recovered in History");
                        if branch_btn.clicked() {
                            toggle_panel = true;
                        }
                        layout.register_rect("history.branch_pill", branch_btn.rect);
                    }

                    // Remaining center space: optional continuous slider + auto-scrolling markers.
                    let center_w = ui.available_width().max(0.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(center_w, ui.available_height()),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                            if len > 1 && center_w >= 260.0 {
                                let slider_w = (center_w * 0.24).clamp(96.0, 160.0);
                                let (target, slider_resp) = show_timeline_scrubber_track(
                                    ui,
                                    theme,
                                    len,
                                    cursor,
                                    saved_index,
                                    slider_w,
                                    20.0,
                                );
                                if let Some(idx) = target {
                                    jump_to = Some(idx);
                                }
                                layout.register_rect("history.slider", slider_resp.rect);
                                ui.separator();
                            }

                            let scroll_w = ui.available_width().max(40.0);
                            egui::ScrollArea::horizontal()
                                .id_salt("history_markers_scroll")
                                .max_width(scroll_w)
                                .show(ui, |ui| {
                                    ui.horizontal_centered(|ui| {
                                        for (idx, entry) in markers.iter().enumerate() {
                                            let active = idx == cursor;
                                            let future = idx > cursor;
                                            let saved = Some(idx) == saved_index;
                                            let resp = draw_marker_chip(
                                                ui,
                                                theme,
                                                idx,
                                                entry,
                                                active,
                                                future,
                                                saved,
                                            );
                                            if active && cursor_changed {
                                                resp.scroll_to_me(Some(Align::Center));
                                            }
                                            if resp.clicked() {
                                                jump_to = Some(idx);
                                            }
                                            layout.register_rect(
                                                format!("history.marker.{idx}"),
                                                resp.rect,
                                            );
                                        }
                                    });
                                });
                        },
                    );
                });
            });
        });

    layout.history_bar_rect = Some(resp.response.rect);

    if hide_bar {
        ui_state.show_history_bar = false;
    }
    if toggle_panel {
        ui_state.toggle_panel(PanelId::History);
    }
    if let Some(target) = jump_to {
        ui_state.scrub_history(target);
    }
}

fn draw_marker_chip(
    ui: &mut Ui,
    theme: &UiTheme,
    idx: usize,
    entry: &MarkerEntry,
    active: bool,
    future: bool,
    saved: bool,
) -> egui::Response {
    let mut text = format!("[{}] {}", idx + 1, entry.label);
    if entry.is_group {
        text.push_str(&format!(" (x{})", entry.step_count));
    }
    if let Some(bm) = &entry.bookmark {
        text.push_str(&format!(" ★{bm}"));
    }
    if saved {
        text.push_str(" •");
    }

    let color = if active {
        theme.text_primary
    } else if future {
        theme.text_muted.gamma_multiply(0.75)
    } else {
        theme.text_primary
    };
    let mut rich = RichText::new(text).color(color);
    if active {
        rich = rich.strong();
    }

    let resp = ui
        .selectable_label(active, rich)
        .on_hover_cursor(CursorIcon::PointingHand);

    let mut tip = String::new();
    tip.push_str(&format!("#{} {}", idx + 1, entry.label));
    if !entry.diff_summary.is_empty() && entry.diff_summary != "initial" {
        tip.push_str(&format!("\n{}", entry.diff_summary));
    }
    if let Some(bm) = &entry.bookmark {
        tip.push_str(&format!("\nBookmark: {bm}"));
    }
    if saved {
        tip.push_str("\nMatches saved file");
    }
    if future {
        tip.push_str("\nFuture step (editing at cursor replaces this)");
    }
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}
