// SPDX-License-Identifier: GPL-3.0-or-later
//! Immediate-mode `egui` rendering for the floating Script Console (`Ctrl+\``)
//! and its collapsed title card.

use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Align2, CursorIcon, FontId, Frame, Id, Key, Layout, Margin, Modifiers, Order, Pos2,
    Rect, RichText, Sense, Stroke, TextEdit, Vec2,
};

use crate::app::FerroSchemUi;
use crate::icons::{IconId, icon_button, icon_label_button, paint_icon};
use crate::script_highlight::{highlight_script_layout_job, wrapped_line_number_offsets};
use crate::script_snippets::{ScriptLang, starter_snippets};
use crate::theme::UiTheme;
use crate::types::{PythonRunStatus, ShellLayoutSnapshot, primary_mod_label};

const TAB_SPACES: &str = "    ";
const EDITOR_FONT_SIZE: f32 = 13.0;
const LOG_FONT_SIZE: f32 = 12.5;

fn clamp_pos_in_canvas(pos: Pos2, canvas_rect: Rect, width: f32, height: f32) -> Pos2 {
    let max_x = (canvas_rect.right() - width - 8.0).max(canvas_rect.left() + 8.0);
    let max_y = (canvas_rect.bottom() - height - 8.0).max(canvas_rect.top() + 8.0);
    Pos2::new(
        pos.x.clamp(canvas_rect.left() + 8.0, max_x),
        pos.y.clamp(canvas_rect.top() + 8.0, max_y),
    )
}

fn insert_tab_at_cursor(ctx: &egui::Context, editor_id: Id, draft: &mut String) {
    if let Some(mut state) = TextEdit::load_state(ctx, editor_id)
        && let Some(range) = state.cursor.char_range()
    {
        let char_idx = range.primary.index.min(draft.chars().count());
        let byte_idx = draft
            .char_indices()
            .nth(char_idx)
            .map_or(draft.len(), |(b, _)| b);
        draft.insert_str(byte_idx, TAB_SPACES);
        let next_pos = char_idx + TAB_SPACES.chars().count();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(next_pos))));
        state.store(ctx, editor_id);
    } else {
        draft.push_str(TAB_SPACES);
    }
}

/// Render the resizable, collapsible floating Script Console window (or collapsed title card).
pub fn show_script_console(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.script_console.open {
        ui_state.script_console.editor_has_focus = false;
        return;
    }

    if ui_state.script_console.collapsed {
        ui_state.script_console.editor_has_focus = false;
        show_collapsed_title_card(ui_state, ctx, theme, canvas_rect, layout);
        return;
    }

    show_expanded_console_window(ui_state, ctx, theme, canvas_rect, layout);
}

fn show_collapsed_title_card(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    const COLLAPSED_W: f32 = 224.0;
    const COLLAPSED_H: f32 = 38.0;

    let fallback = Pos2::new(
        (canvas_rect.center().x - COLLAPSED_W * 0.5).max(canvas_rect.left() + 12.0),
        layout
            .nav_pill_rect
            .map_or(canvas_rect.bottom() - 96.0, |r| {
                r.top() - COLLAPSED_H - 10.0
            })
            .max(canvas_rect.top() + 56.0),
    );
    let default_pos = clamp_pos_in_canvas(
        ui_state
            .script_console
            .collapsed_pos
            .unwrap_or_else(|| ui_state.script_console.expanded_pos.unwrap_or(fallback)),
        canvas_rect,
        COLLAPSED_W,
        COLLAPSED_H,
    );

    let mut expand_clicked = false;
    let mut close_clicked = false;

    let mut win = egui::Window::new("Script Console Collapsed")
        .id(Id::new("floating_script_console_collapsed"))
        .title_bar(false)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .constrain_to(canvas_rect)
        .default_pos(default_pos)
        .fixed_size(Vec2::new(COLLAPSED_W, COLLAPSED_H))
        .frame(theme.card_frame());
    if let Some(pos) = ui_state.script_console.collapsed_pos {
        win = win.current_pos(clamp_pos_in_canvas(
            pos,
            canvas_rect,
            COLLAPSED_W,
            COLLAPSED_H,
        ));
    }

    let inner = win.show(ctx, |ui| {
        ui.set_width(COLLAPSED_W - 22.0);
        ui.horizontal(|ui| {
            let (icon_rect, icon_resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            paint_icon(ui.painter(), icon_rect, IconId::Terminal, theme.accent);
            icon_resp.on_hover_cursor(CursorIcon::Grab);

            let title_resp = ui
                .add(egui::Label::new(RichText::new("Script Console").strong()).selectable(false))
                .on_hover_cursor(CursorIcon::Grab);
            layout.register_rect("script_console.title", title_resp.rect);

            ui.add(
                egui::Label::new(
                    RichText::new(ui_state.script_console.lang.label())
                        .small()
                        .color(theme.text_muted),
                )
                .selectable(false),
            )
            .on_hover_cursor(CursorIcon::Grab);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close_resp = icon_button(
                    ui,
                    IconId::Close,
                    "Close [Esc / Ctrl+`]",
                    theme.text_muted,
                    true,
                );
                if close_resp.clicked() {
                    close_clicked = true;
                }
                layout.register_rect("script_console.close", close_resp.rect);

                let expand_resp = icon_button(
                    ui,
                    IconId::ChevronDown,
                    "Expand Script Console",
                    theme.text_primary,
                    true,
                );
                if expand_resp.clicked() {
                    expand_clicked = true;
                }
                layout.register_rect("script_console.collapse", expand_resp.rect);
            });
        });
    });

    if let Some(win_resp) = inner {
        ui_state.script_console.collapsed_pos = Some(win_resp.response.rect.min);
        layout.script_console_rect = Some(win_resp.response.rect);
    }

    if expand_clicked {
        ui_state.script_console.set_collapsed(false);
    }
    if close_clicked {
        ui_state.script_console.open = false;
        ui_state.script_console.editor_has_focus = false;
    }
}

fn show_expanded_console_window(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let span_left = layout
        .unoccluded_rect
        .map_or(canvas_rect.left(), |r| r.x as f32);
    let span_right = layout
        .unoccluded_rect
        .map_or(canvas_rect.right(), |r| (r.x + r.width) as f32);
    let unoccluded_w = (span_right - span_left).max(360.0);
    let default_w = (unoccluded_w * 0.88).clamp(360.0, 620.0);
    let default_h = (canvas_rect.height() * 0.48).clamp(260.0, 440.0);
    let top_limit = layout
        .ribbon_rect
        .map_or(canvas_rect.top() + 56.0, |r| r.bottom() + 8.0);
    let bottom_y = layout
        .nav_pill_rect
        .map_or(canvas_rect.bottom() - 56.0, |r| r.top() - 10.0);
    let center_x = (span_left + span_right) * 0.5;
    let fallback_pos = clamp_pos_in_canvas(
        Pos2::new(
            (center_x - default_w * 0.5).max(canvas_rect.left() + 12.0),
            (bottom_y - default_h).max(top_limit),
        ),
        canvas_rect,
        default_w,
        default_h,
    );

    let editor_id = Id::new("script_console_code_editor");
    let editor_has_focus = ctx.memory(|m| m.has_focus(editor_id));
    let mod_key = primary_mod_label();
    let run_shortcut = editor_has_focus
        && ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::Enter)
                || i.consume_key(Modifiers::CTRL, Key::Enter)
        });
    if editor_has_focus && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
        insert_tab_at_cursor(ctx, editor_id, ui_state.script_console.active_draft_mut());
    }

    let mut run_clicked = run_shortcut;
    let mut run_lua_file_clicked = false;
    let mut run_py_clicked = false;
    let mut cancel_py_clicked = false;
    let mut collapse_clicked = false;
    let mut close_clicked = false;
    let mut clear_clicked = false;
    let mut picked_snippet: Option<(ScriptLang, &'static str)> = None;
    let is_web = ui_state.web_sim.is_some();
    let mut next_editor_focus = false;

    let win = egui::Window::new("Script Console")
        .id(Id::new("floating_script_console"))
        .title_bar(false)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .movable(true)
        .constrain_to(canvas_rect)
        .default_pos(fallback_pos)
        .default_size(Vec2::new(default_w, default_h))
        .min_size(Vec2::new(340.0, 220.0))
        .max_size(Vec2::new(
            (canvas_rect.width() - 16.0).max(360.0),
            (canvas_rect.height() - 16.0).max(240.0),
        ))
        .frame(theme.card_frame())
        .show(ctx, |ui| {
            ui.set_min_width(316.0);

            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, IconId::Terminal, theme.accent);
                let title_resp = ui
                    .add(
                        egui::Label::new(RichText::new("Script Console").strong())
                            .selectable(false),
                    )
                    .on_hover_cursor(CursorIcon::Grab);
                layout.register_rect("script_console.title", title_resp.rect);

                ui.separator();
                for lang in [ScriptLang::Lua, ScriptLang::Tcl] {
                    let selected = ui_state.script_console.lang == lang;
                    let resp = ui.selectable_label(selected, lang.label());
                    if resp.clicked() {
                        ui_state.script_console.lang = lang;
                    }
                    layout
                        .register_rect(format!("script_console.lang.{}", lang.as_str()), resp.rect);
                }

                let snippets_resp = ui.menu_button("Snippets", |ui| {
                    for snippet in starter_snippets() {
                        if ui.button(snippet.label).clicked() {
                            picked_snippet = Some((snippet.lang, snippet.code));
                            ui.close_menu();
                        }
                        layout.register(format!("script_console.snippet.{}", snippet.id));
                    }
                });
                layout.register_rect("script_console.snippets", snippets_resp.response.rect);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close_resp = icon_button(
                        ui,
                        IconId::Close,
                        "Close [Esc / Ctrl+`]",
                        theme.text_muted,
                        true,
                    );
                    if close_resp.clicked() {
                        close_clicked = true;
                    }
                    layout.register_rect("script_console.close", close_resp.rect);

                    let collapse_resp = icon_button(
                        ui,
                        IconId::ChevronUp,
                        "Collapse to Title Card",
                        theme.text_primary,
                        true,
                    );
                    if collapse_resp.clicked() {
                        collapse_clicked = true;
                    }
                    layout.register_rect("script_console.collapse", collapse_resp.rect);
                });
            });

            ui.separator();

            let avail_h = ui.available_height().max(168.0);
            let split_avail = (avail_h - 68.0).max(100.0);
            let min_editor = 60.0_f32.min(split_avail * 0.4);
            let max_editor = (split_avail - 48.0).max(min_editor);
            let editor_h = (split_avail * ui_state.script_console.editor_fraction)
                .clamp(min_editor, max_editor);
            let log_h = (split_avail - editor_h).max(48.0);

            let editor_font = FontId::monospace(EDITOR_FONT_SIZE);
            let active_lang = ui_state.script_console.lang;
            let theme_snapshot = *theme;

            Frame::new()
                .fill(theme.surface_base)
                .stroke(Stroke::new(1.0_f32, theme.border_subtle))
                .corner_radius(egui::CornerRadius::same(4))
                .inner_margin(Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("script_console_editor_scroll")
                        .auto_shrink([false, false])
                        .min_scrolled_height(editor_h)
                        .max_height(editor_h)
                        .show(ui, |ui| {
                            let digits = ui_state
                                .script_console
                                .active_draft()
                                .split('\n')
                                .count()
                                .max(1)
                                .to_string()
                                .len()
                                .max(2);
                            let gutter_w = (digits as f32) * (EDITOR_FONT_SIZE * 0.62) + 8.0;
                            let mut layouter = |ui: &egui::Ui, buf: &str, wrap_width: f32| {
                                let job = highlight_script_layout_job(
                                    active_lang,
                                    buf,
                                    wrap_width,
                                    editor_font.clone(),
                                    &theme_snapshot,
                                );
                                ui.fonts(|f| f.layout_job(job))
                            };

                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (gutter_rect, _) = ui
                                    .allocate_exact_size(Vec2::new(gutter_w, 1.0), Sense::hover());
                                let draft = ui_state.script_console.active_draft_mut();
                                let output = TextEdit::multiline(draft)
                                    .id(editor_id)
                                    .frame(false)
                                    .font(editor_font.clone())
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(1)
                                    .layouter(&mut layouter)
                                    .show(ui);
                                if ui_state.script_console.focus_editor_pending {
                                    output.response.request_focus();
                                    ui_state.script_console.focus_editor_pending = false;
                                }
                                next_editor_focus = output.response.has_focus();
                                layout.register_rect("script_console.editor", output.response.rect);

                                let line_top = gutter_rect.top();
                                let line_bottom =
                                    output.response.rect.bottom().max(gutter_rect.bottom());
                                ui.painter().line_segment(
                                    [
                                        Pos2::new(gutter_rect.right() - 1.0, line_top),
                                        Pos2::new(gutter_rect.right() - 1.0, line_bottom),
                                    ],
                                    Stroke::new(1.0_f32, theme.border_subtle),
                                );
                                for (line_no, rel_y) in wrapped_line_number_offsets(&output.galley)
                                {
                                    ui.painter().text(
                                        Pos2::new(
                                            gutter_rect.right() - 5.0,
                                            output.galley_pos.y + rel_y,
                                        ),
                                        Align2::RIGHT_TOP,
                                        line_no.to_string(),
                                        editor_font.clone(),
                                        theme.text_muted,
                                    );
                                }
                            });
                        });
                });

            ui.add_space(4.0);

            ui.horizontal(|ui| {
                let run_resp = icon_label_button(
                    ui,
                    IconId::Play,
                    &format!("Run [{mod_key}Enter]"),
                    false,
                    theme.accent,
                );
                if run_resp.clicked() {
                    run_clicked = true;
                }
                layout.register_rect("script_console.run", run_resp.rect);

                let run_lua_resp = icon_label_button(
                    ui,
                    IconId::Upload,
                    "Run File...",
                    false,
                    theme.text_primary,
                )
                .on_hover_text("Pick and run a sandboxed .lua or .tcl script file");
                if run_lua_resp.clicked() {
                    run_lua_file_clicked = true;
                }
                layout.register_rect("script_console.run_lua", run_lua_resp.rect);

                if !is_web {
                    match &ui_state.python_runner.status {
                        PythonRunStatus::Running { script_name, .. } => {
                            ui.label(
                                RichText::new(format!("Running {script_name}..."))
                                    .small()
                                    .color(theme.accent),
                            );
                            let cancel_resp = icon_label_button(
                                ui,
                                IconId::Stop,
                                "Cancel .py",
                                false,
                                theme.danger,
                            );
                            if cancel_resp.clicked() {
                                cancel_py_clicked = true;
                            }
                            layout.register_rect("script_console.cancel_python", cancel_resp.rect);
                        }
                        _ => {
                            let py_resp = icon_label_button(
                                ui,
                                IconId::Upload,
                                "Run .py...",
                                false,
                                theme.text_primary,
                            )
                            .on_hover_text(
                                "Runs an unsandboxed local python3 script connected to this desktop session",
                            );
                            if py_resp.clicked() {
                                run_py_clicked = true;
                            }
                            layout.register_rect("script_console.run_python", py_resp.rect);
                        }
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let clear_resp =
                        icon_label_button(ui, IconId::Trash, "Clear", false, theme.text_muted);
                    if clear_resp.clicked() {
                        clear_clicked = true;
                    }
                    layout.register_rect("script_console.clear", clear_resp.rect);
                });
            });

            let (split_rect, split_resp) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().max(60.0), 8.0),
                Sense::click_and_drag(),
            );
            layout.register_rect("script_console.splitter", split_rect);
            if split_resp.hovered() || split_resp.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            }
            let grip_color = if split_resp.dragged() || split_resp.hovered() {
                theme.accent
            } else {
                theme.border_subtle
            };
            ui.painter().line_segment(
                [
                    Pos2::new(split_rect.left() + 4.0, split_rect.center().y),
                    Pos2::new(split_rect.right() - 4.0, split_rect.center().y),
                ],
                Stroke::new(1.0_f32, theme.border_subtle),
            );
            ui.painter().line_segment(
                [
                    Pos2::new(split_rect.center().x - 22.0, split_rect.center().y),
                    Pos2::new(split_rect.center().x + 22.0, split_rect.center().y),
                ],
                Stroke::new(2.5_f32, grip_color),
            );
            if split_resp.dragged() {
                let next_editor_h = editor_h + split_resp.drag_delta().y;
                ui_state.script_console.editor_fraction =
                    (next_editor_h / split_avail).clamp(0.20, 0.80);
            }

            let log_font = FontId::monospace(LOG_FONT_SIZE);
            egui::ScrollArea::vertical()
                .id_salt("script_console_log_scroll")
                .auto_shrink([false, false])
                .min_scrolled_height(log_h)
                .max_height(log_h)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if ui_state.script_console.log.is_empty() {
                        let empty_msg = if is_web {
                            "Output from sandboxed Lua and Tcl scripts appears here."
                        } else {
                            "Output from Lua, Tcl, and Python scripts appears here."
                        };
                        ui.label(
                            RichText::new(empty_msg)
                                .font(log_font.clone())
                                .color(theme.text_muted),
                        );
                        return;
                    }
                    for entry in &ui_state.script_console.log {
                        let hdr_color = if entry.is_error {
                            theme.danger
                        } else {
                            theme.accent
                        };
                        ui.label(
                            RichText::new(&entry.header)
                                .font(log_font.clone())
                                .color(hdr_color),
                        );
                        for line in &entry.lines {
                            let line_color = if entry.is_error {
                                theme.danger
                            } else {
                                theme.text_primary
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(line).font(log_font.clone()).color(line_color),
                                )
                                .wrap(),
                            );
                        }
                    }
                });
        });

    if let Some(inner) = win {
        ui_state.script_console.expanded_pos = Some(inner.response.rect.min);
        layout.script_console_rect = Some(inner.response.rect);
    }
    ui_state.script_console.editor_has_focus = next_editor_focus;

    if let Some((lang, code)) = picked_snippet {
        ui_state.script_console.load_code(lang, code);
        ui_state.script_console.focus_editor_pending = true;
    }
    if clear_clicked {
        ui_state.script_console.clear_log();
    }
    if run_clicked {
        ui_state.run_script_console();
    }
    if run_lua_file_clicked {
        ui_state.request_open_script_file();
    }
    if run_py_clicked {
        ui_state.request_run_python_script(None, 30_000);
    }
    if cancel_py_clicked {
        ui_state.request_cancel_python_script();
    }
    if collapse_clicked {
        ui_state.script_console.set_collapsed(true);
    }
    if close_clicked {
        ui_state.script_console.open = false;
        ui_state.script_console.editor_has_focus = false;
    }
}
