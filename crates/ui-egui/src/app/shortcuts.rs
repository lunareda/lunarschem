// SPDX-License-Identifier: GPL-3.0-or-later
//! Keyboard shortcuts.
//!
//! Modifiers are read from each key event, not from the state at frame time: a
//! quick press and release can both arrive in one frame, and by then Ctrl is up
//! again.

use egui::{Context, Event, Key, Modifiers};

use crate::app::FerroSchemUi;
use crate::app::escape::popup_drawn;
use crate::app::types::{ActiveTool, AppView, WaveformViewMode};
use crate::components::dialog::take_keys;
use crate::components::panel::{FloatingId, PanelId};

/// The keys pressed this frame, each with the modifiers it was pressed with.
struct Presses(Vec<(Key, Modifiers)>);

impl Presses {
    fn of(ctx: &Context) -> Self {
        Self(ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers)),
                    _ => None,
                })
                .collect()
        }))
    }

    /// Shift of a press of `key` with Ctrl or Cmd, if there was one.
    fn command(&self, key: Key) -> Option<bool> {
        self.find(key, true)
    }

    /// Shift of a press of `key` without Ctrl, Cmd or Alt, if there was one.
    fn bare(&self, key: Key) -> Option<bool> {
        self.find(key, false)
    }

    /// A press of `key` as a character: some layouts need AltGr or Option to
    /// type it, so Alt is allowed, with or without the Ctrl that AltGr adds.
    fn typed(&self, key: Key) -> bool {
        self.0
            .iter()
            .any(|(k, m)| *k == key && !m.mac_cmd && (m.alt || !(m.ctrl || m.command)))
    }

    /// A press of `key` whatever is held.
    fn any(&self, key: Key) -> bool {
        self.0.iter().any(|(k, _)| *k == key)
    }

    fn find(&self, key: Key, command: bool) -> Option<bool> {
        self.0
            .iter()
            .find(|(k, m)| {
                // Windows reports AltGr as Ctrl+Alt, which is not a command.
                let alt_gr = m.ctrl && m.alt && !m.mac_cmd;
                let with_command = !alt_gr && (m.command || m.ctrl || m.mac_cmd);
                *k == key && with_command == command && (command || !m.alt)
            })
            .map(|(_, m)| m.shift)
    }

    /// A plain shortcut, where Shift makes no difference.
    fn plain(&self, key: Key) -> bool {
        self.bare(key).is_some()
    }

    fn shifted(&self, key: Key) -> bool {
        self.bare(key) == Some(true)
    }

    fn unshifted(&self, key: Key) -> bool {
        self.bare(key) == Some(false)
    }
}

fn consume_undo_redo(ctx: &Context, keys: &Presses) -> Option<bool> {
    if let Some(shift) = keys.command(Key::Z) {
        ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
            i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
            i.consume_key(Modifiers::COMMAND, Key::Z);
            i.consume_key(Modifiers::CTRL, Key::Z);
        });
        Some(shift)
    } else if keys.command(Key::Y).is_some() {
        ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::Y);
            i.consume_key(Modifiers::CTRL, Key::Y);
        });
        Some(true)
    } else {
        None
    }
}

impl FerroSchemUi {
    /// Keys of a panel's own OS window: those of the document and the window,
    /// never those of the canvas tools. Returns whether the window is to close.
    pub(crate) fn handle_window_keys(&mut self, ctx: &Context, window: FloatingId) -> bool {
        // The dialog in the main window blocks these too.
        if self.pending_tab_close.is_some() {
            return false;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Backtick)) {
            self.toggle_script_console();
            return false;
        }
        let keys = Presses::of(ctx);
        if keys.any(Key::Escape) {
            // egui closes menus and leaves text fields by itself. A press that
            // closes a menu does nothing else.
            let menu = self.popup_windows.contains(&window) || popup_drawn(ctx);
            if !menu && let Some(viewer) = self.viewer_mut(window) {
                viewer.axis_dialog = None;
            }
            return false;
        }
        if keys.command(Key::W).is_some() {
            return true;
        }
        if ctx.wants_keyboard_input() {
            return false;
        }
        // Save acts on the document; undo/redo act on the viewer when this window is a viewer.
        let is_viewer = self.viewer_mut(window).is_some();
        if is_viewer && let Some(redo) = consume_undo_redo(ctx, &keys) {
            if let Some(viewer) = self.viewer_mut(window) {
                if redo {
                    viewer.redo();
                } else {
                    viewer.undo();
                }
            }
            return false;
        }
        let document_key = |ui: &mut Self| {
            if let Some(shift) = keys.command(Key::S) {
                if shift {
                    ui.request_save_as();
                } else {
                    ui.request_save();
                }
            } else if let Some(shift) = keys.command(Key::Z) {
                let _ = if shift { ui.redo() } else { ui.undo() };
            } else if keys.command(Key::Y).is_some() {
                let _ = ui.redo();
            } else {
                return false;
            }
            true
        };
        let handled = match window {
            FloatingId::Pinned(key) => self.with_document_of(key, document_key) == Some(true),
            FloatingId::Main(_) => document_key(self),
        };
        if !handled && let Some(viewer) = self.viewer_mut(window) {
            if keys.unshifted(Key::F) {
                viewer.reset_all_zoom();
            }
            if keys.any(Key::Backspace) {
                viewer.undo();
            }
        }
        false
    }

    pub(crate) fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context) {
        self.dialog_enter = false;
        if self.pending_tab_close.is_some() {
            // Nothing behind a blocking dialog sees the keyboard.
            let keys = take_keys(ctx);
            if keys.escape {
                self.press_escape(ctx);
            } else {
                self.dialog_enter = keys.enter;
            }
            return;
        }
        if self.model_import.is_open() {
            let keys = take_keys(ctx);
            if keys.escape {
                self.close_model_import();
            } else {
                self.dialog_enter = keys.enter;
            }
            return;
        }
        if self.workspace_ui.dialog.is_some() {
            let keys = Presses::of(ctx);
            if keys.any(Key::Escape) {
                self.workspace_ui.dialog = None;
            } else if keys.unshifted(Key::Enter) {
                self.dialog_enter = true;
            }
            return;
        }
        let panel_tab = self.active_panel_tab();
        if self.view == AppView::Workspace
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Backtick))
        {
            self.toggle_script_console();
            return;
        }
        let keys = Presses::of(ctx);
        if keys.any(Key::Escape) {
            self.press_escape(ctx);
            return;
        }
        if keys.command(Key::P).is_some() {
            self.toggle_quick_open();
            return;
        }
        if ctx.wants_keyboard_input() {
            return;
        }

        if keys.command(Key::N).is_some() {
            self.open_new_tab();
            return;
        }
        if keys.command(Key::O).is_some() {
            self.request_open_file();
            return;
        }
        if keys.command(Key::Comma).is_some() {
            crate::shell::preferences_panel::toggle_preferences(self);
            return;
        }
        if self.view == AppView::Workspace
            && keys.command(Key::F) == Some(true)
            && self.workspace_ui.root.is_some()
        {
            self.open_workspace_search();
            return;
        }

        if self.view == AppView::Workspace {
            if let Some(shift) = keys.command(Key::S) {
                if shift {
                    self.request_save_as();
                } else {
                    self.request_save();
                }
                return;
            }
            if keys.command(Key::W).is_some() {
                self.close_active_tab();
                return;
            }
        }

        if self.view != AppView::Workspace {
            return;
        }
        // When waveforms sit beside/floating over the schematic and the pointer or focus is there,
        // Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y drive the waveform undo stack instead of the schematic.
        if panel_tab.is_none()
            && matches!(
                self.waveform_mode(),
                WaveformViewMode::SplitRight
                    | WaveformViewMode::SplitBottom
                    | WaveformViewMode::Floating
            )
        {
            let pointer_over_waveform = self.last_layout.waveform_rect.is_some_and(|r| {
                ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p)))
            });
            if (pointer_over_waveform || self.waveform_focused)
                && let Some(redo) = consume_undo_redo(ctx, &keys)
            {
                if redo {
                    self.waveform_ui.redo();
                } else {
                    self.waveform_ui.undo();
                }
                return;
            }
        }
        // The schematic is hidden behind a panel tab: nothing below may edit it.
        if panel_tab.is_none() && self.canvas_command_keys(ctx, &keys) {
            return;
        }

        if keys.shifted(Key::W) {
            self.toggle_waveform_tab();
            return;
        }

        if let Some(tab) = panel_tab {
            if tab == PanelId::Waveforms {
                if let Some(redo) = consume_undo_redo(ctx, &keys) {
                    if redo {
                        self.waveform_ui.redo();
                    } else {
                        self.waveform_ui.undo();
                    }
                    return;
                }
                if keys.unshifted(Key::F) {
                    self.waveform_ui.reset_all_zoom();
                }
                if keys.any(Key::Backspace) {
                    self.waveform_ui.undo();
                }
            }
            if keys.plain(Key::F5) {
                self.trigger_run_sim();
            }
            if keys.plain(Key::S) {
                self.toggle_command_palette();
            }
            return;
        }
        self.canvas_keys(&keys);
    }

    /// Keys of a schematic window: those of its document and its canvas.
    /// Returns whether the window is to close.
    pub(crate) fn handle_canvas_window_keys(&mut self, ctx: &Context) -> bool {
        // The dialog in the main window blocks these too.
        if self.pending_tab_close.is_some() {
            return false;
        }
        let keys = Presses::of(ctx);
        if keys.any(Key::Escape) {
            // egui closes menus and leaves text fields by itself.
            if !popup_drawn(ctx) && !ctx.wants_keyboard_input() {
                self.escape_on_canvas();
            }
            return false;
        }
        if keys.command(Key::W).is_some() {
            return true;
        }
        if ctx.wants_keyboard_input() {
            return false;
        }
        if let Some(shift) = keys.command(Key::S) {
            if shift {
                self.request_save_as();
            } else {
                self.request_save();
            }
            return false;
        }
        if !self.canvas_command_keys(ctx, &keys) {
            self.canvas_keys(&keys);
        }
        false
    }

    /// Esc on a canvas with no menu or field open: end the work in hand,
    /// else the tool, else the selection.
    fn escape_on_canvas(&mut self) {
        let working = self.wire_draw.start.is_some()
            || self.symbol_draw.has_in_progress()
            || self.probe_diff_drag.is_some()
            || self.marquee_anchor.is_some()
            || self.paste_tool.is_some()
            || self.drag_move.is_some();
        if working {
            self.cancel_canvas_work();
        } else if self.active_tool != ActiveTool::Select {
            self.set_tool(ActiveTool::Select);
        } else {
            self.clear_selection();
            self.select_net(None);
        }
    }

    /// Ctrl or Cmd shortcuts that edit or move the schematic on screen.
    /// Returns whether one was used.
    fn canvas_command_keys(&mut self, ctx: &Context, keys: &Presses) -> bool {
        // Desktop sends the clipboard shortcuts as events instead of keys;
        // the web sends both in one frame.
        let (mut copy, mut cut, mut pasted) = (false, false, None);
        ctx.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::Copy => copy = true,
                    egui::Event::Cut => cut = true,
                    egui::Event::Paste(text) => pasted = Some(text.clone()),
                    _ => {}
                }
            }
        });
        let selected = !self.session.selection.is_empty();
        if (copy || keys.command(Key::C).is_some()) && selected {
            let _ = self.copy_selection(Some(ctx));
        } else if (cut || keys.command(Key::X).is_some()) && selected {
            let _ = self.cut_selection(Some(ctx));
        } else if pasted.is_some() || keys.command(Key::V).is_some() {
            let _ = self.begin_paste(pasted.as_deref());
        } else if keys.command(Key::D).is_some() && selected {
            let _ = self.duplicate_selection();
        } else if keys.command(Key::F).is_some() {
            self.open_find_replace(false);
        } else if keys.command(Key::H).is_some() {
            self.open_find_replace(true);
        } else if let Some(shift) = keys.command(Key::Z) {
            let _ = if shift { self.redo() } else { self.undo() };
        } else if keys.command(Key::Y).is_some() {
            let _ = self.redo();
        } else if keys.command(Key::A).is_some() {
            self.select_all();
        } else if keys.command(Key::Num0).is_some() {
            self.fit_to_view();
        } else if keys.command(Key::Plus).is_some() || keys.command(Key::Equals).is_some() {
            self.zoom_center(1.25);
        } else if keys.command(Key::Minus).is_some() {
            self.zoom_center(0.8);
        } else {
            return false;
        }
        true
    }

    /// Single keys of the canvas tools.
    fn canvas_keys(&mut self, keys: &Presses) {
        let fit = keys.unshifted(Key::F);
        let flip_shift_f = keys.shifted(Key::F);
        let wire = keys.unshifted(Key::W);
        let highlight = keys.unshifted(Key::K);
        let clear_highlights = keys.shifted(Key::K);
        let grid = keys.plain(Key::G);
        let grid_finer = keys.typed(Key::OpenBracket);
        let grid_coarser = keys.typed(Key::CloseBracket);
        let zoom_in = keys.plain(Key::Plus) || keys.plain(Key::Equals);
        let zoom_out = keys.plain(Key::Minus);
        let search = keys.plain(Key::S);
        let add_comp = keys.plain(Key::A);
        let box_select = keys.plain(Key::B);
        let place = keys.plain(Key::I);
        let probe = keys.plain(Key::P);
        let draw_line = keys.plain(Key::L);
        let draw_text = keys.plain(Key::T);
        let modal_move = keys.plain(Key::M);
        let run_sim = keys.plain(Key::F5);
        let space = keys.plain(Key::Space);
        let rot = keys.plain(Key::R);
        let flip_x = keys.plain(Key::X);
        let flip_y = keys.plain(Key::Y);
        let backspace = keys.any(Key::Backspace);
        let del = keys.any(Key::Delete);

        if search {
            self.toggle_command_palette();
        }
        if add_comp {
            self.open_component_picker();
        }
        if box_select {
            self.set_tool(ActiveTool::BoxSelect);
        }
        if wire {
            self.set_tool(ActiveTool::Wire);
        }
        if place {
            self.set_tool(ActiveTool::Place);
        }
        if probe {
            if self.session.document.as_symbol().is_some() {
                self.set_tool(ActiveTool::DrawPin);
            } else {
                self.set_tool(ActiveTool::Probe);
            }
        }
        if draw_line {
            self.set_tool(ActiveTool::DrawLine);
        }
        if draw_text {
            self.set_tool(ActiveTool::DrawText);
        }
        if run_sim {
            self.trigger_run_sim();
        }
        if space && self.active_tool == ActiveTool::Wire {
            self.wire_draw.elbow = self.wire_draw.elbow.toggle();
            self.wire_draw.elbow_locked = true;
        }
        if fit {
            self.fit_to_view();
        }
        if modal_move {
            self.begin_modal_move();
        }
        if clear_highlights {
            self.clear_highlighted_nets();
        }
        if highlight && let Some(net_name) = self.resolve_highlight_net_target() {
            self.toggle_highlight_net(&net_name);
        }
        if grid {
            self.show_grid = !self.show_grid;
        }
        if grid_finer {
            self.step_grid_spacing(false);
        }
        if grid_coarser {
            self.step_grid_spacing(true);
        }
        if zoom_in {
            self.zoom_center(1.25);
        }
        if zoom_out {
            self.zoom_center(0.8);
        }
        if rot {
            self.rotate_active_op_or_selection(1);
        }
        if flip_x || flip_shift_f {
            self.flip_active_op_or_selection("x");
        }
        if flip_y {
            self.flip_active_op_or_selection("y");
        }
        if (del || backspace) && !self.session.selection.is_empty() {
            let _ = self.delete_selection();
        }
    }
}
