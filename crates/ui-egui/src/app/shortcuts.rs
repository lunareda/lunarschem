// SPDX-License-Identifier: GPL-3.0-or-later
//! Keyboard shortcuts.
//!
//! Modifiers are read from each key event, not from the state at frame time: a
//! quick press and release can both arrive in one frame, and by then Ctrl is up
//! again.

use egui::{Context, Event, Key, Modifiers};

use crate::app::LunarSchemUi;
use crate::app::escape::popup_drawn;
use crate::app::file_tabs::FileTab;
use crate::app::host_keys::{KeyHost, key_host};
use crate::app::kept_history::RecoveryAnswer;
use crate::app::types::{ActiveTool, AppView, WaveformViewMode};
use crate::components::dialog::take_keys;
use crate::components::panel::{FloatingId, PanelId};
use crate::layout_checks::editing::SaveTo;
use crate::layout_checks::open_layouts::LayoutOwner;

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

    /// Run: F5, or Ctrl or Cmd with Enter, since F5 loads the page again in a browser.
    fn run(&self) -> bool {
        self.plain(Key::F5) || self.command(Key::Enter) == Some(false)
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

impl LunarSchemUi {
    /// Keys of the source in front, which work while its text is being typed. Returns whether one
    /// was pressed.
    fn source_keys(&mut self, ctx: &Context, keys: &Presses) -> bool {
        let Some(id) = self.front_source() else {
            return false;
        };
        if let Some(shift) = keys.command(Key::S) {
            self.save_source(id, false, if shift { SaveTo::Picked } else { SaveTo::Its });
        } else if keys.command(Key::W).is_some() {
            self.close_active_tab();
        } else if keys.command(Key::F) == Some(false) {
            if !self.digital.find_open {
                self.toggle_source_find();
            }
            self.digital.find_focus = true;
        } else if keys.run() {
            self.press_run_key();
        } else if !ctx.wants_keyboard_input()
            && let Some(redo) = consume_undo_redo(ctx, keys)
        {
            self.digital.step = Some(redo);
        } else {
            return false;
        }
        true
    }

    /// Keys of a panel's own OS window: those of the document and the window,
    /// never those of the canvas tools. Returns whether the window is to close.
    pub(crate) fn handle_window_keys(&mut self, ctx: &Context, window: FloatingId) -> bool {
        // The dialog in the main window blocks these too.
        if self.question_open() {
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
        if window == FloatingId::Main(PanelId::Layout)
            && let LayoutOwner::File(id) = self.open_layouts.owner
        {
            if let Some(shift) = keys.command(Key::S) {
                self.save_layout(id, false, if shift { SaveTo::Picked } else { SaveTo::Its });
            } else if !(self.layout_checks.editing && self.pointer_over_layout(ctx))
                && let Some(redo) = consume_undo_redo(ctx, &keys)
            {
                self.undo_layout(redo);
            }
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
            if keys.any(Key::Backspace)
                && viewer.cursor_a_trace.is_none()
                && viewer.cursor_b_trace.is_none()
            {
                viewer.undo();
            }
        }
        false
    }

    /// Whether a list or page lies over the document.
    const fn overlay_open(&self) -> bool {
        self.command_palette_open
            || self.component_picker.open
            || self.workspace_ui.quick_open.open
            || self.preferences_open
    }

    pub(crate) fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context) {
        self.dialog_enter = false;
        if self.path_question_open() {
            // In place of a file dialog, which would have the keyboard for itself too.
            let keys = Presses::of(ctx);
            if keys.any(Key::Escape) {
                self.cancel_path_question();
            } else {
                self.dialog_enter = keys.unshifted(Key::Enter);
            }
            return;
        }
        if self
            .recovery_offer()
            .is_some_and(|offer| offer.answer.is_none())
        {
            let keys = take_keys(ctx);
            if keys.escape {
                self.answer_recovery(RecoveryAnswer::Later);
            } else {
                self.dialog_enter = keys.enter;
            }
            return;
        }
        if self.question_open() {
            // Nothing behind a blocking dialog sees the keyboard.
            let keys = take_keys(ctx);
            if keys.escape {
                self.press_escape(ctx);
            } else {
                self.dialog_enter = keys.enter;
            }
            return;
        }
        if self.pending_pdk_sample.is_some() {
            let keys = take_keys(ctx);
            if keys.escape {
                self.pending_pdk_sample = None;
            } else {
                self.dialog_enter = keys.enter;
            }
            return;
        }
        if self.workspace_ui.trust_prompt.is_some() {
            let keys = take_keys(ctx);
            if keys.escape {
                self.answer_workspace_trust(false);
            } else {
                self.dialog_enter = keys.enter;
            }
            return;
        }
        let modal_popup_open = || self.menu_open || popup_drawn(ctx);
        if self.model_import.is_open() {
            let keys = Presses::of(ctx);
            if keys.any(Key::Escape) {
                if !modal_popup_open() {
                    self.close_model_import();
                }
            } else if keys.unshifted(Key::Enter) && !modal_popup_open() {
                self.dialog_enter = true;
            }
            return;
        }
        if self.workspace_ui.dialog.is_some() {
            let keys = Presses::of(ctx);
            if keys.any(Key::Escape) {
                if !modal_popup_open() {
                    self.workspace_ui.dialog = None;
                }
            } else if keys.unshifted(Key::Enter) && !modal_popup_open() {
                self.dialog_enter = true;
            }
            return;
        }
        if self.source_dialog.is_some() {
            let keys = Presses::of(ctx);
            if keys.any(Key::Escape) {
                if !modal_popup_open() {
                    self.source_dialog = None;
                }
            } else if keys.unshifted(Key::Enter) && !modal_popup_open() {
                self.dialog_enter = true;
            }
            return;
        }
        if self.subcircuit_dialog.is_some() {
            let keys = Presses::of(ctx);
            if keys.any(Key::Escape) {
                if !modal_popup_open() {
                    self.subcircuit_dialog = None;
                }
            } else if keys.unshifted(Key::Enter) && !modal_popup_open() {
                self.dialog_enter = true;
            }
            return;
        }
        if let Some(dialog) = &self.directive_dialog {
            let keys = Presses::of(ctx);
            let multiline = dialog.tab == crate::sim::analysis::DirectiveDialogTab::SpiceDirective
                || dialog.multiline_focused;
            if keys.any(Key::Escape) {
                if !modal_popup_open() {
                    self.directive_dialog = None;
                }
            } else if multiline {
                if keys.command(Key::Enter) == Some(false) {
                    self.dialog_enter = true;
                }
            } else if keys.unshifted(Key::Enter) && !modal_popup_open() {
                self.dialog_enter = true;
            }
            return;
        }
        if let Some(dialog) = &self.component_dialog {
            let keys = Presses::of(ctx);
            if keys.any(Key::Escape) {
                if !modal_popup_open() {
                    self.component_dialog = None;
                }
            } else if dialog.multiline_focused {
                if keys.command(Key::Enter) == Some(false) {
                    self.dialog_enter = true;
                }
            } else if keys.unshifted(Key::Enter) && !modal_popup_open() {
                self.dialog_enter = true;
            }
            return;
        }
        let panel_tab = self.active_panel_tab();
        let covered = self.document_covered();
        if self.view == AppView::Workspace
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Backtick))
        {
            self.toggle_script_console();
            return;
        }
        let keys = Presses::of(ctx);
        if keys.any(Key::Escape) {
            if !self.question_open() && self.escape_source() {
                return;
            }
            self.press_escape(ctx);
            return;
        }
        match keys.command(Key::P) {
            Some(false) => {
                self.toggle_quick_open();
                return;
            }
            Some(true) => {
                self.toggle_command_palette();
                return;
            }
            None => {}
        }
        if keys.command(Key::K).is_some() {
            self.toggle_command_palette();
            return;
        }
        if self.view == AppView::Workspace && self.source_keys(ctx, &keys) {
            return;
        }
        if ctx.wants_keyboard_input() {
            return;
        }

        if self.view == AppView::Workspace
            && (keys.plain(Key::Questionmark) || keys.shifted(Key::Slash))
        {
            self.shortcuts_overlay_open = !self.shortcuts_overlay_open;
            if self.shortcuts_overlay_open {
                self.command_palette_open = false;
                self.workspace_ui.quick_open.open = false;
            }
            return;
        }
        if self.shortcuts_overlay_open {
            return;
        }

        if keys.command(Key::Comma).is_some() {
            crate::shell::preferences_panel::toggle_preferences(self);
            return;
        }
        // These would act on the document behind what lies over it.
        if self.overlay_open() {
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
        if !covered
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
            if pointer_over_waveform || self.waveform_focused {
                if let Some(redo) = consume_undo_redo(ctx, &keys) {
                    if redo {
                        self.waveform_ui.redo();
                    } else {
                        self.waveform_ui.undo();
                    }
                    return;
                }
                if keys.any(Key::Delete) || keys.any(Key::Backspace) {
                    return;
                }
            }
        }
        // The layout beside the schematic follows its own keys while the pointer is over it, as in
        // its tab.
        if !covered
            && self.layout_checks.editing
            && !self.panels.in_window(PanelId::Layout)
            && self.pointer_over_layout(ctx)
        {
            return;
        }
        // The schematic is hidden behind a panel tab or blocked by an open overlay: nothing below may edit it.
        if !covered && self.canvas_command_keys(ctx, &keys) {
            return;
        }

        if keys.shifted(Key::W) {
            self.toggle_waveform_tab();
            return;
        }

        if let Some(tab) = self.active_file_tab().map(FileTab::panel).or(panel_tab) {
            if tab == PanelId::Layout
                && self.front_layout().is_some()
                && !(self.layout_checks.editing && self.pointer_over_layout(ctx))
                && let Some(redo) = consume_undo_redo(ctx, &keys)
            {
                // Over the drawing, the drawing takes them: there, undo first takes back a corner.
                self.undo_layout(redo);
                return;
            }
            let wf_focused = self.waveform_focused;
            if tab == PanelId::Waveforms
                && let Some(viewer) = self.viewer_mut(FloatingId::Main(tab))
            {
                if let Some(redo) = consume_undo_redo(ctx, &keys) {
                    if redo {
                        viewer.redo();
                    } else {
                        viewer.undo();
                    }
                    return;
                }
                if keys.unshifted(Key::F) {
                    viewer.reset_all_zoom();
                }
                if keys.any(Key::Backspace) && !wf_focused {
                    viewer.undo();
                }
            }
            if keys.run() {
                self.press_run_key();
            }
            return;
        }
        if self.command_palette_open
            || self.component_picker.open
            || self.workspace_ui.quick_open.open
            || self.preferences_open
        {
            return;
        }
        self.canvas_keys(ctx, &keys);
    }

    /// Keys of a schematic window: those of its document and its canvas.
    /// Returns whether the window is to close.
    pub(crate) fn handle_canvas_window_keys(&mut self, ctx: &Context) -> bool {
        // The dialog in the main window blocks these too.
        if self.question_open() {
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
            self.canvas_keys(ctx, &keys);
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
        } else if keys.command(Key::R).is_some() {
            ctx.input_mut(|i| {
                i.consume_key(Modifiers::COMMAND, Key::R);
                i.consume_key(Modifiers::CTRL, Key::R);
            });
            self.rotate_active_op_or_selection(1);
        } else if keys.command(Key::F).is_some() {
            self.open_find_replace(false);
        } else if let Some(shift) = keys.command(Key::H) {
            if shift {
                self.toggle_panel(PanelId::History);
            } else {
                self.open_find_replace(true);
            }
        } else if let Some(shift) = keys.command(Key::Z) {
            let _ = if shift { self.redo() } else { self.undo() };
        } else if keys.command(Key::Y).is_some() {
            let _ = self.redo();
        } else if keys.command(Key::A).is_some() {
            self.select_all();
        } else if keys.command(Key::Num0).is_some() {
            self.fit_to_view();
        } else if key_host() != KeyHost::Desktop {
            // Those zoom the browser's page.
            return false;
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
    fn canvas_keys(&mut self, ctx: &Context, keys: &Presses) {
        let is_schematic = self.session.document.as_schematic().is_some();
        let fit = keys.unshifted(Key::F);
        let fit_selection = keys.shifted(Key::Z);
        let flip_shift_f = keys.shifted(Key::F);
        let wire = keys.unshifted(Key::W);
        let highlight = keys.unshifted(Key::K);
        let clear_highlights = keys.shifted(Key::K);
        let grid = keys.shifted(Key::G);
        let grid_finer = keys.typed(Key::OpenBracket);
        let grid_coarser = keys.typed(Key::CloseBracket);
        let zoom_in = keys.plain(Key::Plus) || keys.plain(Key::Equals);
        let zoom_out = keys.plain(Key::Minus);
        let add_directive = is_schematic && (keys.plain(Key::S) || keys.plain(Key::Period));
        let add_comp = keys.plain(Key::A);
        let box_select = keys.plain(Key::B);
        let place = keys.plain(Key::I) && !keys.shifted(Key::I);
        let probe = keys.plain(Key::P) && !keys.shifted(Key::P);
        let draw_line = keys.shifted(Key::L) || (!is_schematic && keys.unshifted(Key::L));
        let draw_text = keys.plain(Key::T);
        let modal_move = if is_schematic {
            keys.unshifted(Key::M)
        } else {
            keys.plain(Key::M)
        };
        let modal_rubberband_move = is_schematic && keys.shifted(Key::M);
        let cycle_rubberband = is_schematic && keys.unshifted(Key::U);
        let run_sim = keys.run();
        let space = keys.plain(Key::Space);
        let rot_shift = keys.shifted(Key::R);
        let flip_x = keys.plain(Key::X);
        let flip_y = keys.plain(Key::Y);
        let cycle_rb_tab = self.drag_move.is_some() && keys.unshifted(Key::Tab);
        let backspace = keys.any(Key::Backspace);
        let del = keys.any(Key::Delete);
        self.symbol_draw.finish_polygon = keys.plain(Key::Enter);

        if is_schematic {
            let quick_part = if keys.unshifted(Key::R) {
                Some("devices/res.sym")
            } else if keys.unshifted(Key::C) {
                Some("devices/capa.sym")
            } else if keys.unshifted(Key::L) {
                Some("devices/ind.sym")
            } else if keys.unshifted(Key::D) {
                Some("devices/diode.sym")
            } else if keys.unshifted(Key::V) {
                Some("devices/vsource.sym")
            } else if keys.unshifted(Key::G) {
                Some("devices/gnd.sym")
            } else if keys.unshifted(Key::N) {
                Some("devices/lab_pin.sym")
            } else if keys.shifted(Key::N) {
                Some("devices/nmos.sym")
            } else if keys.shifted(Key::P) {
                Some("devices/pmos.sym")
            } else if keys.shifted(Key::V) {
                Some("devices/vdd.sym")
            } else if keys.shifted(Key::I) {
                Some("devices/isource.sym")
            } else {
                None
            };
            if let Some(sym) = quick_part {
                self.arm_quick_place(sym);
            }
        }

        if add_directive {
            self.open_directive_dialog(None);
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
            self.press_run_key();
        }
        if space {
            if self.active_tool == ActiveTool::Wire {
                self.wire_draw.elbow = self.wire_draw.elbow.toggle();
                self.wire_draw.elbow_locked = true;
            } else if matches!(
                self.active_tool,
                ActiveTool::Place | ActiveTool::Move | ActiveTool::Paste
            ) {
                self.rotate_active_op_or_selection(1);
            }
        }
        if fit {
            self.fit_to_view();
        }
        if fit_selection {
            self.fit_selection();
        }
        if cycle_rb_tab {
            ctx.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Tab);
                i.events
                    .retain(|e| !matches!(e, Event::Key { key: Key::Tab, .. }));
            });
            self.suppress_tab_focus = true;
            let next = self.active_move_rubberband().cycle();
            self.move_rubberband_override = Some(next);
        }
        if modal_move {
            self.begin_modal_move();
        }
        if modal_rubberband_move {
            self.begin_modal_move_with_rubberband(
                crate::canvas::clipboard::UiRubberbandMode::Orthogonal,
            );
        }
        if cycle_rubberband {
            self.cycle_rubberband_mode();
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
        if rot_shift {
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
        if self.toolbar_menu.open.is_none() {
            if keys.unshifted(Key::Enter)
                && self.active_tool != ActiveTool::DrawPolygon
                && (self.session.selection.instances.len() == 1
                    || self.session.selection.wires.len() == 1)
                && self.session.selection.len() == 1
            {
                self.open_panel(PanelId::Inspector);
                self.focus_inspector_primary_prop = true;
            }

            let arrow_dir = if let Some(s) = keys.bare(Key::ArrowLeft) {
                Some((-1.0_f64, 0.0_f64, s))
            } else if let Some(s) = keys.bare(Key::ArrowRight) {
                Some((1.0_f64, 0.0_f64, s))
            } else if let Some(s) = keys.bare(Key::ArrowUp) {
                Some((0.0_f64, -1.0_f64, s))
            } else {
                keys.bare(Key::ArrowDown).map(|s| (0.0_f64, 1.0_f64, s))
            };
            if let Some((ax, ay, shift)) = arrow_dir {
                if !shift && !self.session.selection.is_empty() {
                    let step = self.grid_spacing;
                    self.nudge_selection(ax * step, ay * step);
                } else {
                    const PAN_STEP_PX: f64 = 60.0;
                    self.camera.offset.x -= ax * PAN_STEP_PX;
                    self.camera.offset.y -= ay * PAN_STEP_PX;
                }
            }
        }
    }
}
