// SPDX-License-Identifier: GPL-3.0-or-later
//! Dockable & mobile-sheet `History` timeline panel (`PanelId::History`) and
//! shared continuous timeline scrubber track.

pub(crate) mod diff_view;

use egui::{
    Align, CornerRadius, CursorIcon, Frame, Key, Margin, Pos2, Rect, Response, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2,
};
use ferroschem_engine::EntryId;

use crate::app::FerroSchemUi;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::panel::{PanelFrame, PanelView, SlotRoom, slots_fit_header};
use crate::components::search_box::SearchBox;
use crate::components::segmented::{Segment, Segmented};
use crate::components::status::{Tone, badge, empty_state};
use crate::shell::phone::{is_phone, keep_focused_field_in_view};
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

use crate::components::text_access::AcceptSetValue;
use diff_view::{CachedHistoryDiff, show_inline_diff_drawer};

/// Filter mode for entries in the History panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistoryFilter {
    #[default]
    All,
    Bookmarks,
    Grouped,
}

/// UI state for the `History` panel.
#[derive(Debug, Clone, Default)]
pub struct HistoryUiState {
    pub query: String,
    pub filter: HistoryFilter,
    pub expanded_diff: Option<EntryId>,
    pub diff_compare_current: bool,
    pub editing_bookmark: Option<(usize, String)>,
    /// Clear History was pressed and waits for its confirmation.
    pub confirm_clear: bool,
    pub(crate) last_seen_cursor: Option<(u64, usize)>,
    pub(crate) bar_last_seen_cursor: Option<(u64, usize)>,
    pub(crate) diff_cache: Option<CachedHistoryDiff>,
}

pub(crate) const VIEW: PanelView<FerroSchemUi> = PanelView {
    caption,
    document: FerroSchemUi::active_document_title,
    header_lead,
    header_actions,
    body,
};

fn caption(ui_state: &FerroSchemUi) -> String {
    let hist = ui_state.session.history();
    format!("Step {}/{}", hist.cursor() + 1, hist.len().max(1))
}

/// Room the header needs before it can hold both the step badge and quick undo/redo actions.
const SLOT_ROOM: SlotRoom = SlotRoom {
    ems: 16.0,
    points: 60.0,
};

fn header_lead(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if !slots_fit_header(ui, frame.width, SLOT_ROOM) {
        return;
    }
    let hist = ui_state.session.history();
    let label = format!("{}/{}", hist.cursor() + 1, hist.len().max(1));
    let tone = if hist.can_redo() {
        Tone::Warning
    } else {
        Tone::Neutral
    };
    badge(ui, &label, tone, frame.theme);
}

fn header_actions(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if !slots_fit_header(ui, frame.width, SLOT_ROOM) {
        return;
    }
    let hist = ui_state.session.history();
    let cursor = hist.cursor();
    let len = hist.len();
    let redo_resp = icon_button(
        ui,
        IconId::Redo,
        "Redo",
        frame.theme.text_primary,
        cursor + 1 < len,
    );
    if redo_resp.clicked() {
        let _ = ui_state.redo();
    }
    let undo_resp = icon_button(
        ui,
        IconId::Undo,
        "Undo",
        frame.theme.text_primary,
        cursor > 0,
    );
    if undo_resp.clicked() {
        let _ = ui_state.undo();
    }
}

/// Paint and interact with a continuous timeline scrubber track (`0..len`).
///
/// Returns `(Some(target_index), response)` when the user clicks or drags to a
/// different snapshot index.
pub(crate) fn show_timeline_scrubber_track(
    ui: &mut Ui,
    theme: &UiTheme,
    len: usize,
    cursor: usize,
    saved_index: Option<usize>,
    width: f32,
    height: f32,
) -> (Option<usize>, Response) {
    let width = width.max(48.0);
    let height = height.max(18.0);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
    let response = response.on_hover_cursor(if len > 1 {
        CursorIcon::PointingHand
    } else {
        CursorIcon::Default
    });

    let pad_x = 8.0_f32;
    let track_left = rect.left() + pad_x;
    let track_right = (rect.right() - pad_x).max(track_left + 1.0);
    let track_w = track_right - track_left;
    let cy = rect.center().y;
    let track_h = 4.0_f32;

    let pos_for = |idx: usize| -> f32 {
        if len <= 1 {
            track_right
        } else {
            let t = idx.min(len - 1) as f32 / (len - 1) as f32;
            track_left + t * track_w
        }
    };

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let full_track = Rect::from_min_max(
            Pos2::new(track_left, cy - track_h * 0.5),
            Pos2::new(track_right, cy + track_h * 0.5),
        );
        painter.rect_filled(full_track, CornerRadius::same(2), theme.border_subtle);

        let cur_x = pos_for(cursor);
        let past_track = Rect::from_min_max(
            Pos2::new(track_left, cy - track_h * 0.5),
            Pos2::new(cur_x, cy + track_h * 0.5),
        );
        painter.rect_filled(
            past_track,
            CornerRadius::same(2),
            theme.accent.gamma_multiply(0.85),
        );

        if len > 1 && cursor + 1 < len {
            let future_track = Rect::from_min_max(
                Pos2::new(cur_x, cy - track_h * 0.5),
                Pos2::new(track_right, cy + track_h * 0.5),
            );
            painter.rect_filled(
                future_track,
                CornerRadius::same(2),
                theme.text_muted.gamma_multiply(0.32),
            );
        }

        if len > 1 && len <= 32 {
            for idx in 0..len {
                let x = pos_for(idx);
                painter.circle_filled(
                    Pos2::new(x, cy),
                    1.5,
                    if idx <= cursor {
                        theme.text_primary.gamma_multiply(0.45)
                    } else {
                        theme.text_muted.gamma_multiply(0.45)
                    },
                );
            }
        }

        if let Some(saved_idx) = saved_index.filter(|&i| i < len) {
            let sx = pos_for(saved_idx);
            painter.line_segment(
                [Pos2::new(sx, cy - 6.0), Pos2::new(sx, cy + 6.0)],
                Stroke::new(2.0_f32, theme.success),
            );
        }

        let thumb_r = if response.hovered() || response.dragged() {
            6.5
        } else {
            5.5
        };
        painter.circle_filled(Pos2::new(cur_x, cy), thumb_r, theme.accent);
        painter.circle_stroke(
            Pos2::new(cur_x, cy),
            thumb_r,
            Stroke::new(1.5_f32, theme.surface_base),
        );
    }

    let mut target = None;
    if len > 1
        && (response.clicked() || response.dragged())
        && let Some(ptr) = response.interact_pointer_pos()
    {
        let t = ((ptr.x - track_left) / track_w).clamp(0.0, 1.0);
        let idx = ((t * (len - 1) as f32).round() as usize).min(len - 1);
        if idx != cursor {
            target = Some(idx);
        }
    }

    (target, response)
}

struct RowSummary {
    index: usize,
    id: EntryId,
    label: String,
    source: String,
    diff_summary: String,
    bookmark: Option<String>,
    is_group: bool,
    step_count: usize,
    has_library_deltas: bool,
}

fn body(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    let phone = is_phone(ui.ctx());
    let hier_path = ui_state.session.hier_path();
    let sheet_title = ui_state.active_document_title();
    let root_saved = hier_path
        .is_empty()
        .then_some(ui_state.saved_entry)
        .flatten();

    let (len, cursor, max_entries, archived_info, rows): (
        usize,
        usize,
        usize,
        Option<(String, usize)>,
        Vec<RowSummary>,
    ) = {
        let hist = ui_state.session.history();
        let rows = hist
            .entries()
            .iter()
            .enumerate()
            .map(|(index, entry)| RowSummary {
                index,
                id: entry.id,
                label: entry.label.clone(),
                source: entry.source.clone(),
                diff_summary: entry.diff_summary.clone(),
                bookmark: entry.bookmark.clone(),
                is_group: entry.is_group,
                step_count: entry.step_count,
                has_library_deltas: !entry.library_deltas.is_empty(),
            })
            .collect();
        let archived = hist
            .archived_branch()
            .map(|b| (b.parent_label.clone(), b.entries.len()));
        (
            hist.len(),
            hist.cursor(),
            hist.max_entries(),
            archived,
            rows,
        )
    };

    let saved_index = root_saved.and_then(|sid| rows.iter().position(|r| r.id == sid));
    let tab_id = ui_state.active_tab_id();
    let cursor_changed = ui_state.history_ui.last_seen_cursor != Some((tab_id, cursor));
    ui_state.history_ui.last_seen_cursor = Some((tab_id, cursor));

    // 1. Sheet & transport header
    ui.horizontal_wrapped(|ui| {
        let scope_text = if hier_path.is_empty() {
            sheet_title
        } else {
            format!("{hier_path}{sheet_title}")
        };
        ui.label(section_heading(&scope_text, theme));
        ui.label(muted_caption(
            format!("Step {}/{} (cap {max_entries})", cursor + 1, len.max(1)).as_str(),
            theme,
        ));
    });

    let mut jump_to: Option<usize> = None;
    ui.horizontal_wrapped(|ui| {
        let first_r = icon_button(
            ui,
            IconId::SkipBack,
            "First snapshot [Home]",
            theme.text_primary,
            cursor > 0,
        );
        if first_r.clicked() {
            jump_to = Some(0);
        }
        frame
            .layout
            .register_rect("history.panel.first", first_r.rect);

        let prev_r = icon_button(
            ui,
            IconId::StepBack,
            "Previous snapshot [Up]",
            theme.text_primary,
            cursor > 0,
        );
        if prev_r.clicked() {
            jump_to = Some(cursor.saturating_sub(1));
        }
        frame
            .layout
            .register_rect("history.panel.prev", prev_r.rect);

        let next_r = icon_button(
            ui,
            IconId::StepForward,
            "Next snapshot [Down]",
            theme.text_primary,
            cursor + 1 < len,
        );
        if next_r.clicked() {
            jump_to = Some(cursor + 1);
        }
        frame
            .layout
            .register_rect("history.panel.next", next_r.rect);

        let last_r = icon_button(
            ui,
            IconId::SkipForward,
            "Latest snapshot [End]",
            theme.text_primary,
            cursor + 1 < len,
        );
        if last_r.clicked() {
            jump_to = Some(len.saturating_sub(1));
        }
        frame
            .layout
            .register_rect("history.panel.last", last_r.rect);

        let clear_r = icon_button(
            ui,
            IconId::Trash,
            "Clear history: keep only the current state",
            theme.text_muted,
            ui_state.session.is_enabled("edit.history.clear"),
        );
        if clear_r.clicked() {
            ui_state.history_ui.confirm_clear = true;
        }
        frame
            .layout
            .register_rect("history.panel.clear", clear_r.rect);
    });

    if ui_state.history_ui.confirm_clear {
        show_clear_confirm(ui_state, ui, theme, frame);
    }

    // 2. Continuous timeline slider
    if len > 1 {
        let track_h = if phone { 28.0 } else { 22.0 };
        let (slider_target, slider_resp) = show_timeline_scrubber_track(
            ui,
            theme,
            len,
            cursor,
            saved_index,
            ui.available_width(),
            track_h,
        );
        if let Some(t) = slider_target {
            jump_to = Some(t);
        }
        frame
            .layout
            .register_rect("history.panel.slider", slider_resp.rect);
    }

    // 3. Past-state safety banner
    let newer_count = len.saturating_sub(cursor + 1);
    if newer_count > 0 {
        ui.add_space(4.0);
        Frame::new()
            .fill(theme.warning.gamma_multiply(0.14))
            .stroke(Stroke::new(1.0_f32, theme.warning.gamma_multiply(0.6)))
            .corner_radius(CornerRadius::same(theme.pill_rounding))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                let noun = if newer_count == 1 { "step" } else { "steps" };
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "Viewing past state: editing now replaces {newer_count} newer {noun}."
                        ))
                        .small()
                        .color(theme.text_primary),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let latest = UiButton::new()
                        .label("Jump to Latest")
                        .variant(ButtonVariant::Secondary)
                        .show(ui, theme);
                    frame
                        .layout
                        .register_rect("history.panel.jump_latest", latest.rect);
                    if latest.clicked() {
                        jump_to = Some(len.saturating_sub(1));
                    }

                    let restore = UiButton::new()
                        .label("Restore as New Edit")
                        .variant(ButtonVariant::Primary)
                        .show(ui, theme);
                    frame
                        .layout
                        .register_rect("history.panel.restore_current", restore.rect);
                    if restore.clicked() {
                        let _ = ui_state.restore_history_snapshot(cursor);
                    }
                });
            });
    }

    // 4. Archived overwritten-branch recovery banner
    if let Some((parent_label, branch_len)) = archived_info {
        ui.add_space(4.0);
        Frame::new()
            .fill(theme.info.gamma_multiply(0.12))
            .stroke(Stroke::new(1.0_f32, theme.info.gamma_multiply(0.5)))
            .corner_radius(CornerRadius::same(theme.pill_rounding))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                let noun = if branch_len == 1 { "step" } else { "steps" };
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "Replaced {branch_len} {noun} from \"{parent_label}\""
                            ))
                            .small()
                            .color(theme.text_primary),
                        )
                        .wrap(),
                    );
                    let recover = UiButton::new()
                        .label("Recover Branch")
                        .variant(ButtonVariant::Secondary)
                        .show(ui, theme);
                    frame
                        .layout
                        .register_rect("history.panel.restore_branch", recover.rect);
                    if recover.clicked() {
                        let _ = ui_state.restore_archived_history_branch();
                    }
                });
            });
    }

    ui.add_space(4.0);
    // 5. Search & Filter row
    let search = SearchBox::new(&mut ui_state.history_ui.query)
        .hint("Filter steps, diffs, bookmarks...")
        .show(ui, theme);
    frame
        .layout
        .register_rect("history.panel.search", search.rect);

    ui.add_space(4.0);
    let bookmark_count = rows.iter().filter(|r| r.bookmark.is_some()).count();
    let grouped_count = rows.iter().filter(|r| r.is_group).count();
    let filter_seg = Segmented::new(Some(ui_state.history_ui.filter))
        .segments([
            Segment::new(HistoryFilter::All, "All").badge(rows.len()),
            Segment::new(HistoryFilter::Bookmarks, "Bookmarks").badge(bookmark_count),
            Segment::new(HistoryFilter::Grouped, "Grouped").badge(grouped_count),
        ])
        .show(ui, theme);
    if let Some(picked) = filter_seg.picked {
        ui_state.history_ui.filter = picked;
    }

    ui.separator();

    let needle = ui_state.history_ui.query.trim().to_ascii_lowercase();
    let filter = ui_state.history_ui.filter;
    let filtered: Vec<&RowSummary> = rows
        .iter()
        .filter(|row| match filter {
            HistoryFilter::All => true,
            HistoryFilter::Bookmarks => row.bookmark.is_some(),
            HistoryFilter::Grouped => row.is_group,
        })
        .filter(|row| {
            needle.is_empty()
                || row.label.to_ascii_lowercase().contains(&needle)
                || row.diff_summary.to_ascii_lowercase().contains(&needle)
                || row
                    .bookmark
                    .as_deref()
                    .is_some_and(|b| b.to_ascii_lowercase().contains(&needle))
        })
        .collect();

    if filtered.is_empty() {
        empty_state(
            ui,
            "No matching snapshots",
            "Clear the search box or switch the filter to All.",
            theme,
        );
        if let Some(target) = jump_to {
            ui_state.scrub_history(target);
        }
        return;
    }

    let mut toggle_diff_for: Option<EntryId> = None;
    let mut start_bookmark_for: Option<(usize, String)> = None;
    let mut save_bookmark: Option<(usize, Option<String>)> = None;
    let mut cancel_bookmark = false;
    let mut restore_idx: Option<usize> = None;

    // 6. Vertical timeline list
    let scroll_out = ScrollArea::vertical()
        .id_salt("history_panel_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let total_rows = filtered.len();
            for (pos, row) in filtered.iter().enumerate() {
                let active = row.index == cursor;
                let future = row.index > cursor;
                let saved = Some(row.index) == saved_index;
                let row_fill = if active {
                    ui.visuals().selection.bg_fill
                } else {
                    egui::Color32::TRANSPARENT
                };
                let row_stroke = if active {
                    Stroke::new(1.0_f32, theme.accent.gamma_multiply(0.65))
                } else {
                    Stroke::NONE
                };

                let card = Frame::new()
                    .fill(row_fill)
                    .stroke(row_stroke)
                    .corner_radius(CornerRadius::same(theme.pill_rounding))
                    .inner_margin(Margin::symmetric(6, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            // Vertical timeline rail + node dot
                            let (rail_rect, _) =
                                ui.allocate_exact_size(Vec2::new(14.0, 22.0), Sense::hover());
                            if ui.is_rect_visible(rail_rect) {
                                let p = ui.painter();
                                let cx = rail_rect.center().x;
                                let cy = rail_rect.center().y;
                                let line_col = theme.border_subtle;
                                if pos > 0 {
                                    p.line_segment(
                                        [
                                            Pos2::new(cx, rail_rect.top() - 5.0),
                                            Pos2::new(cx, cy - 4.0),
                                        ],
                                        Stroke::new(1.5_f32, line_col),
                                    );
                                }
                                if pos + 1 < total_rows {
                                    p.line_segment(
                                        [
                                            Pos2::new(cx, cy + 4.0),
                                            Pos2::new(cx, rail_rect.bottom() + 6.0),
                                        ],
                                        Stroke::new(1.5_f32, line_col),
                                    );
                                }
                                if active {
                                    p.circle_filled(Pos2::new(cx, cy), 4.5, theme.accent);
                                    p.circle_stroke(
                                        Pos2::new(cx, cy),
                                        6.5,
                                        Stroke::new(1.2_f32, theme.accent.gamma_multiply(0.55)),
                                    );
                                } else if future {
                                    p.circle_stroke(
                                        Pos2::new(cx, cy),
                                        3.5,
                                        Stroke::new(1.4_f32, theme.text_muted),
                                    );
                                } else {
                                    p.circle_filled(Pos2::new(cx, cy), 3.5, theme.text_muted);
                                }
                            }

                            ui.vertical(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let text_col = if future {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    };
                                    let title_text = format!("#{} {}", row.index + 1, row.label);
                                    let title_rich = if active {
                                        RichText::new(title_text).strong().color(text_col)
                                    } else {
                                        RichText::new(title_text).color(text_col)
                                    };
                                    let title_resp = ui
                                        .add(
                                            egui::Label::new(title_rich)
                                                .wrap()
                                                .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand);
                                    if title_resp.clicked() {
                                        jump_to = Some(row.index);
                                    }
                                    frame.layout.register_rect(
                                        format!("history.panel.item.{}", row.index),
                                        title_resp.rect,
                                    );

                                    if saved {
                                        badge(ui, "Saved", Tone::Success, theme);
                                    }
                                    if row.source == "ai" {
                                        badge(ui, "AI", Tone::Info, theme);
                                    } else if row.source == "script" {
                                        badge(ui, "Script", Tone::Info, theme);
                                    }
                                    if row.is_group {
                                        badge(
                                            ui,
                                            &format!("x{}", row.step_count),
                                            Tone::Neutral,
                                            theme,
                                        );
                                    }
                                    if row.has_library_deltas {
                                        badge(ui, "Subckt", Tone::Warning, theme);
                                    }
                                    if let Some(bm) = &row.bookmark {
                                        badge(ui, bm, Tone::Info, theme);
                                    }
                                });

                                if !row.diff_summary.is_empty() && row.diff_summary != "initial" {
                                    ui.add(
                                        egui::Label::new(muted_caption(&row.diff_summary, theme))
                                            .wrap(),
                                    );
                                }

                                // Touch & pointer accessible row actions (no hover/right-click gate).
                                ui.horizontal_wrapped(|ui| {
                                    let diff_open =
                                        ui_state.history_ui.expanded_diff == Some(row.id);
                                    let diff_btn = UiButton::new()
                                        .label(if diff_open { "Hide Diff" } else { "Diff" })
                                        .selected(diff_open)
                                        .show(ui, theme);
                                    frame.layout.register_rect(
                                        format!("history.panel.diff.{}", row.index),
                                        diff_btn.rect,
                                    );
                                    if diff_btn.clicked() {
                                        toggle_diff_for = Some(row.id);
                                    }

                                    let bm_label = if row.bookmark.is_some() {
                                        "Edit Tag"
                                    } else {
                                        "Bookmark"
                                    };
                                    let bm_btn = UiButton::new().label(bm_label).show(ui, theme);
                                    frame.layout.register_rect(
                                        format!("history.panel.bookmark.{}", row.index),
                                        bm_btn.rect,
                                    );
                                    if bm_btn.clicked() {
                                        start_bookmark_for = Some((
                                            row.index,
                                            row.bookmark.clone().unwrap_or_default(),
                                        ));
                                    }

                                    if row.index + 1 < len {
                                        let rest_btn = UiButton::new()
                                            .label("Restore")
                                            .tooltip(
                                                "Restore this snapshot as a new edit at the tip",
                                            )
                                            .show(ui, theme);
                                        frame.layout.register_rect(
                                            format!("history.panel.restore.{}", row.index),
                                            rest_btn.rect,
                                        );
                                        if rest_btn.clicked() {
                                            restore_idx = Some(row.index);
                                        }
                                    }
                                });
                            });
                        });
                    });

                if active && cursor_changed {
                    card.response.scroll_to_me(Some(Align::Center));
                }

                // Inline bookmark editor
                if let Some((edit_idx, draft)) = &mut ui_state.history_ui.editing_bookmark
                    && *edit_idx == row.index
                {
                    ui.horizontal_wrapped(|ui| {
                        let te = ui
                            .add(
                                TextEdit::singleline(draft)
                                    .hint_text("Checkpoint name...")
                                    .desired_width(150.0),
                            )
                            .accept_set_value(ui, draft);
                        if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            save_bookmark = Some((row.index, Some(draft.clone())));
                        }
                        if ui.button("Save").clicked() {
                            save_bookmark = Some((row.index, Some(draft.clone())));
                        }
                        if row.bookmark.is_some() && ui.button("Clear").clicked() {
                            save_bookmark = Some((row.index, None));
                        }
                        if ui.button("Cancel").clicked() {
                            cancel_bookmark = true;
                        }
                    });
                }

                // Expandable inline diff drawer
                if ui_state.history_ui.expanded_diff == Some(row.id) {
                    show_inline_diff_drawer(ui_state, ui, theme, row.index, cursor);
                }

                ui.add_space(2.0);
            }

            if phone {
                let visible = ui.clip_rect();
                keep_focused_field_in_view(ui, visible);
            }
        });

    // Keyboard navigation while pointer is inside the History timeline list and no input is active
    if !phone && !ui.ctx().wants_keyboard_input() {
        let hovered = ui.ctx().input(|i| {
            i.pointer
                .hover_pos()
                .is_some_and(|p| scroll_out.inner_rect.contains(p))
        });
        if hovered {
            let (up, down, home, end) = ui.ctx().input(|i| {
                (
                    i.key_pressed(Key::ArrowUp),
                    i.key_pressed(Key::ArrowDown),
                    i.key_pressed(Key::Home),
                    i.key_pressed(Key::End),
                )
            });
            if up && cursor > 0 {
                jump_to = Some(cursor - 1);
            } else if down && cursor + 1 < len {
                jump_to = Some(cursor + 1);
            } else if home && cursor > 0 {
                jump_to = Some(0);
            } else if end && cursor + 1 < len {
                jump_to = Some(len - 1);
            }
        }
    }

    if let Some(id) = toggle_diff_for {
        ui_state.history_ui.expanded_diff = if ui_state.history_ui.expanded_diff == Some(id) {
            None
        } else {
            Some(id)
        };
    }
    if let Some((idx, initial)) = start_bookmark_for {
        ui_state.history_ui.editing_bookmark = Some((idx, initial));
    }
    if let Some((idx, name)) = save_bookmark {
        let _ = ui_state.bookmark_history_snapshot(idx, name.as_deref());
        ui_state.history_ui.editing_bookmark = None;
    } else if cancel_bookmark {
        ui_state.history_ui.editing_bookmark = None;
    }
    if let Some(idx) = restore_idx {
        let _ = ui_state.restore_history_snapshot(idx);
    }
    if let Some(target) = jump_to {
        ui_state.scrub_history(target);
    }
}

/// The question asked before every step but the current one is dropped.
fn show_clear_confirm(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    frame: &mut PanelFrame<'_>,
) {
    ui.add_space(4.0);
    Frame::new()
        .fill(theme.warning.gamma_multiply(0.14))
        .stroke(Stroke::new(1.0_f32, theme.warning.gamma_multiply(0.6)))
        .corner_radius(CornerRadius::same(theme.pill_rounding))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Clear history? Undo starts again from here, on every sheet of this \
                         document, and the kept copy goes too.",
                    )
                    .small()
                    .color(theme.text_primary),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let clear = UiButton::new()
                    .label("Clear History")
                    .variant(ButtonVariant::Danger)
                    .show(ui, theme);
                frame
                    .layout
                    .register_rect("history.panel.clear_confirm", clear.rect);
                let keep = UiButton::new()
                    .label("Keep")
                    .variant(ButtonVariant::Secondary)
                    .show(ui, theme);
                frame
                    .layout
                    .register_rect("history.panel.clear_keep", keep.rect);
                if clear.clicked() {
                    ui_state.history_ui.confirm_clear = false;
                    let _ = ui_state.clear_history();
                } else if keep.clicked() {
                    ui_state.history_ui.confirm_clear = false;
                }
            });
        });
}
