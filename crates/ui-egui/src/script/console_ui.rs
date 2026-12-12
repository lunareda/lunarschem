// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the Script Console panel (`Ctrl+\``).

use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Align2, CursorIcon, Frame, Id, Key, Layout, Margin, Modifiers, Pos2, RichText, Sense,
    Stroke, TextEdit, Ui, Vec2,
};

use crate::app::FerroSchemUi;
use crate::app::types::{PythonRunStatus, primary_mod_label};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::menu::menu_button;
use crate::components::panel::{PanelFrame, PanelView, SlotRoom, slots_fit_header};
use crate::script::highlight::{highlight_script_layout_job, wrapped_line_number_offsets};
use crate::script::snippets::{ScriptLang, starter_snippets};
use crate::style::icons::{IconId, icon_label_button};
use crate::style::typography::{code_font_id, small_mono_font_id};

const TAB_SPACES: &str = "    ";

pub(crate) const VIEW: PanelView<FerroSchemUi> = PanelView {
    document: FerroSchemUi::active_document_title,
    caption,
    header_lead,
    header_actions: |_, _, _| {},
    body,
};

fn caption(ui_state: &FerroSchemUi) -> String {
    ui_state.script_console.lang.label().to_owned()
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

/// Room the header needs before it can take this panel's slots.
const SLOT_ROOM: SlotRoom = SlotRoom {
    ems: 26.0,
    points: 60.0,
};

fn header_lead(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    if slots_fit_header(ui, frame.width, SLOT_ROOM) {
        ui.separator();
        language_controls(ui_state, ui, frame);
    }
}

/// `Lua | Tcl` pills and the starter snippet menu.
fn language_controls(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let mut picked: Option<(ScriptLang, &'static str)> = None;
    for lang in [ScriptLang::Lua, ScriptLang::Tcl] {
        let selected = ui_state.script_console.lang == lang;
        let resp = ui.selectable_label(selected, lang.label());
        if resp.clicked() {
            ui_state.script_console.lang = lang;
        }
        frame
            .layout
            .register_rect(format!("script_console.lang.{}", lang.as_str()), resp.rect);
    }

    let snippets = menu_button(ui, "Snippets", |ui| {
        for snippet in starter_snippets() {
            if ui.button(snippet.label).clicked() {
                picked = Some((snippet.lang, snippet.code));
                ui.close_menu();
            }
            frame
                .layout
                .register(format!("script_console.snippet.{}", snippet.id));
        }
    });
    frame
        .layout
        .register_rect("script_console.snippets", snippets.response.rect);

    if let Some((lang, code)) = picked {
        ui_state.script_console.load_code(lang, code);
        ui_state.script_console.focus_editor_pending = true;
    }
}

fn body(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    if !slots_fit_header(ui, frame.width, SLOT_ROOM) {
        ui.horizontal_wrapped(|ui| language_controls(ui_state, ui, frame));
    }
    let layout = &mut *frame.layout;

    let editor_id = Id::new("script_console_code_editor");
    let editor_has_focus = ui.ctx().memory(|m| m.has_focus(editor_id));
    let mod_key = primary_mod_label();
    let run_shortcut = editor_has_focus
        && ui.ctx().input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::Enter)
                || i.consume_key(Modifiers::CTRL, Key::Enter)
        });
    if editor_has_focus
        && ui
            .ctx()
            .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab))
    {
        insert_tab_at_cursor(
            ui.ctx(),
            editor_id,
            ui_state.script_console.active_draft_mut(),
        );
    }

    let mut run_clicked = run_shortcut;
    let mut run_lua_file_clicked = false;
    let mut run_py_clicked = false;
    let mut cancel_py_clicked = false;
    let mut clear_clicked = false;
    let is_web = ui_state.web_sim.is_some();
    let mut next_editor_focus = false;

    ui.separator();

    let avail_h = ui.available_height();
    let chrome_h = (ui.spacing().interact_size.y * 3.0 + 30.0).max(88.0);
    let split_avail = (avail_h - chrome_h).max(48.0);
    let min_editor = 60.0_f32.min(split_avail * 0.4);
    let max_editor = (split_avail - 48.0).max(min_editor);
    let editor_h =
        (split_avail * ui_state.script_console.editor_fraction).clamp(min_editor, max_editor);

    let editor_font = code_font_id(ui);
    let editor_font_size = editor_font.size;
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
                    let gutter_w = (digits as f32) * (editor_font_size * 0.62) + 8.0;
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
                        let (gutter_rect, _) =
                            ui.allocate_exact_size(Vec2::new(gutter_w, 1.0), Sense::hover());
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
                        // Register what can be seen and clicked, not the scrolled-away rows.
                        layout.register_rect(
                            "script_console.editor",
                            output.response.rect.intersect(ui.clip_rect()),
                        );

                        let line_top = gutter_rect.top();
                        let line_bottom = output.response.rect.bottom().max(gutter_rect.bottom());
                        ui.painter().line_segment(
                            [
                                Pos2::new(gutter_rect.right() - 1.0, line_top),
                                Pos2::new(gutter_rect.right() - 1.0, line_bottom),
                            ],
                            Stroke::new(1.0_f32, theme.border_subtle),
                        );
                        for (line_no, rel_y) in wrapped_line_number_offsets(&output.galley) {
                            ui.painter().text(
                                Pos2::new(gutter_rect.right() - 5.0, output.galley_pos.y + rel_y),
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

    ui.horizontal_wrapped(|ui| {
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
                    let cancel_resp = UiButton::new()
                        .icon(IconId::Stop)
                        .label("Cancel .py")
                        .variant(ButtonVariant::Danger)
                        .show(ui, theme);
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

        let mut clear = |ui: &mut Ui| {
            let resp = icon_label_button(ui, IconId::Trash, "Clear", false, theme.text_muted);
            if resp.clicked() {
                clear_clicked = true;
            }
            layout.register_rect("script_console.clear", resp.rect);
        };
        // Right-aligned when the row has room, otherwise it wraps with the rest.
        let clear_w = egui::TextStyle::Button.resolve(ui.style()).size * 4.0 + 30.0;
        if ui.available_size_before_wrap().x >= clear_w {
            ui.with_layout(Layout::right_to_left(Align::Center), clear);
        } else {
            clear(ui);
        }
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
        ui_state.script_console.editor_fraction = (next_editor_h / split_avail).clamp(0.20, 0.80);
    }

    let log_font = small_mono_font_id(ui);
    // The log takes whatever height is left.
    let log_h = ui.available_height().max(16.0);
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

    ui_state.script_console.editor_has_focus = next_editor_focus;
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
}
