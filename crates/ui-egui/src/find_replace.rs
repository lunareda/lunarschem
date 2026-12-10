// SPDX-License-Identifier: GPL-3.0-or-later
//! Floating Find & Replace bar (`Ctrl/Cmd+F`, `Ctrl/Cmd+H`) supporting sheet &
//! hierarchical search, regex/case/whole-word filters, and click-to-descend jump.

use egui::{Align2, Key, RichText, ScrollArea};
use ferroschem_core::Point;
use ferroschem_engine::FindMatch;
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::theme::UiTheme;
use crate::types::ShellLayoutSnapshot;

/// UI state for the floating Find & Replace window.
#[derive(Debug, Clone, Default)]
pub struct FindReplaceState {
    pub open: bool,
    pub replace_mode: bool,
    pub focus_pending: bool,
    pub query: String,
    pub replacement: String,
    pub scope_hierarchy: bool,
    pub use_regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub prop_key: String,
    pub results: Vec<FindMatch>,
    pub active_match: Option<usize>,
    pub status_msg: Option<String>,
    pub truncated: bool,
}

impl FerroSchemUi {
    /// Open the Find (or Find & Replace) bar and focus the query input.
    pub fn open_find_replace(&mut self, replace_mode: bool) {
        self.find_replace.open = true;
        self.find_replace.replace_mode = replace_mode;
        self.find_replace.focus_pending = true;
    }

    /// Execute `doc.find` with current [`FindReplaceState`] options.
    pub fn run_find_query(&mut self) {
        if self.find_replace.query.is_empty() {
            self.find_replace.results.clear();
            self.find_replace.active_match = None;
            self.find_replace.status_msg = None;
            return;
        }
        let scope = if self.find_replace.scope_hierarchy {
            "hierarchy"
        } else {
            "sheet"
        };
        let mut params = json!({
            "query": self.find_replace.query,
            "scope": scope,
            "regex": self.find_replace.use_regex,
            "case_sensitive": self.find_replace.case_sensitive,
            "whole_word": self.find_replace.whole_word,
        });
        let pk = self.find_replace.prop_key.trim();
        if !pk.is_empty()
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert("prop_key".to_owned(), json!(pk));
        }

        match self.session.execute("doc.find", &params) {
            Ok(val) => {
                let matches: Vec<FindMatch> = val
                    .get("matches")
                    .and_then(|m| serde_json::from_value(m.clone()).ok())
                    .unwrap_or_default();
                let truncated = val
                    .get("truncated")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let count = matches.len();
                self.find_replace.results = matches;
                self.find_replace.truncated = truncated;
                self.find_replace.active_match = if count > 0 { Some(0) } else { None };
                self.find_replace.status_msg = Some(if truncated {
                    format!("{count}+ matches (truncated)")
                } else {
                    format!("{count} match(es)")
                });
            }
            Err(err) => {
                self.find_replace.results.clear();
                self.find_replace.active_match = None;
                self.find_replace.status_msg = Some(err.to_string());
            }
        }
    }

    /// Execute `doc.replace` across the active sheet or full hierarchy.
    pub fn run_replace_all(&mut self) {
        if self.find_replace.query.is_empty() {
            return;
        }
        let scope = if self.find_replace.scope_hierarchy {
            "hierarchy"
        } else {
            "sheet"
        };
        let mut params = json!({
            "query": self.find_replace.query,
            "replacement": self.find_replace.replacement,
            "scope": scope,
            "regex": self.find_replace.use_regex,
            "case_sensitive": self.find_replace.case_sensitive,
            "whole_word": self.find_replace.whole_word,
        });
        let pk = self.find_replace.prop_key.trim();
        if !pk.is_empty()
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert("prop_key".to_owned(), json!(pk));
        }

        match self.session.execute("doc.replace", &params) {
            Ok(val) => {
                let count = val
                    .get("replaced_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let sheets = val
                    .get("sheets_modified")
                    .and_then(|v| v.as_array())
                    .map_or(0, Vec::len);
                self.sync_from_revision();
                self.find_replace.status_msg = Some(format!(
                    "Replaced {count} occurrence(s) across {sheets} sheet(s)"
                ));
                self.run_find_query();
            }
            Err(err) => {
                self.find_replace.status_msg = Some(err.to_string());
                self.last_command_error = Some(err.to_string());
            }
        }
    }

    /// Jump to a sheet via `hier.navigate`, select `target_kind`/`index`, and pan camera to `pos`.
    pub fn navigate_to_sheet_and_target(
        &mut self,
        hier_path: &[String],
        target_kind: Option<&str>,
        index: Option<usize>,
        pos: Option<Point>,
    ) {
        if let Err(err) = self
            .session
            .execute("hier.navigate", &json!({ "path": hier_path }))
        {
            self.last_command_error = Some(err.to_string());
            return;
        }
        self.reset_transient_state();
        self.selected_net = None;
        self.inspected_net = None;

        if let (Some(kind), Some(idx)) = (target_kind, index) {
            let sel_payload = match kind {
                "instance" => Some(json!({ "instances": [idx] })),
                "wire" => Some(json!({ "wires": [idx] })),
                "pin" => Some(json!({ "pins": [idx] })),
                "line" => Some(json!({ "lines": [idx] })),
                "rect" => Some(json!({ "rects": [idx] })),
                "arc" => Some(json!({ "arcs": [idx] })),
                "polygon" => Some(json!({ "polygons": [idx] })),
                "text" => Some(json!({ "texts": [idx] })),
                _ => None,
            };
            if let Some(payload) = sel_payload {
                let _ = self.session.execute("sel.set", &payload);
            }
        }

        if let Some(p) = pos {
            if let Some(vp) = self.last_layout.unoccluded_rect {
                let center_world = self.camera.screen_to_world(vp.center());
                let dx_screen = (p.x - center_world.x) * self.camera.zoom;
                let dy_screen = (p.y - center_world.y) * self.camera.zoom;
                self.camera
                    .pan_by_screen(Point::new(-dx_screen, -dy_screen));
                self.refit_on_viewport_change = false;
                self.pending_fit = false;
            }
        } else {
            self.pending_fit = true;
        }
        self.sync_from_revision();
    }
}

/// Render the floating Find & Replace window.
pub fn show_find_replace_window(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: egui::Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.find_replace.open {
        return;
    }

    let mut open = ui_state.find_replace.open;
    let mut trigger_find = false;
    let mut trigger_replace = false;
    let mut jump_idx: Option<usize> = None;

    let scale = (ui_state.typography.ui_size / 15.0).max(1.0);
    let win = egui::Window::new("Find & Replace")
        .id(egui::Id::new("find_replace_window"))
        .open(&mut open)
        .resizable(true)
        .collapsible(true)
        .default_width((440.0 * scale).round())
        .default_height((290.0 * scale).round())
        .anchor(
            Align2::CENTER_TOP,
            egui::Vec2::new(
                canvas_rect.center().x - ctx.screen_rect().center().x,
                (canvas_rect.top() + 58.0) - ctx.screen_rect().top(),
            ),
        )
        .frame(theme.modal_frame());

    let resp = win.show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.label("Find:");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut ui_state.find_replace.query)
                    .hint_text("Name, value, symbol, or regex...")
                    .desired_width((270.0 * scale).round()),
            );
            if ui_state.find_replace.focus_pending {
                edit.request_focus();
                ui_state.find_replace.focus_pending = false;
            }
            if edit.changed() || (edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                trigger_find = true;
            }
            if ui.button("Find").clicked() {
                trigger_find = true;
            }
            layout.register("find.run");
        });

        ui.horizontal(|ui| {
            ui.checkbox(&mut ui_state.find_replace.replace_mode, "Replace");
            if ui
                .checkbox(&mut ui_state.find_replace.scope_hierarchy, "All sheets")
                .changed()
                || ui
                    .checkbox(&mut ui_state.find_replace.case_sensitive, "Aa")
                    .changed()
                || ui
                    .checkbox(&mut ui_state.find_replace.whole_word, "Word")
                    .changed()
                || ui
                    .checkbox(&mut ui_state.find_replace.use_regex, "Regex")
                    .changed()
            {
                trigger_find = true;
            }
        });

        if ui_state.find_replace.replace_mode {
            ui.horizontal(|ui| {
                ui.label("With:");
                ui.add(
                    egui::TextEdit::singleline(&mut ui_state.find_replace.replacement)
                        .hint_text("Replacement text")
                        .desired_width((240.0 * scale).round()),
                );
                if ui.button("Replace All").clicked() {
                    trigger_replace = true;
                }
                layout.register("find.replace_all");
            });
        }

        ui.horizontal(|ui| {
            ui.label(RichText::new("Prop:").color(theme.text_muted));
            let pk_resp = ui.add(
                egui::TextEdit::singleline(&mut ui_state.find_replace.prop_key)
                    .hint_text("optional key (e.g. value)")
                    .desired_width((220.0 * scale).round()),
            );
            if pk_resp.changed() {
                trigger_find = true;
            }
            if let Some(msg) = &ui_state.find_replace.status_msg {
                ui.label(RichText::new(msg).color(theme.text_muted));
            }
        });

        ui.separator();
        let count = ui_state.find_replace.results.len();
        if count > 0 {
            ui.horizontal(|ui| {
                if ui.button("Prev").clicked() {
                    let cur = ui_state.find_replace.active_match.unwrap_or(0);
                    let next = if cur == 0 { count - 1 } else { cur - 1 };
                    jump_idx = Some(next);
                }
                if ui.button("Next").clicked() {
                    let cur = ui_state.find_replace.active_match.unwrap_or(0);
                    let next = (cur + 1) % count;
                    jump_idx = Some(next);
                }
                if let Some(active) = ui_state.find_replace.active_match {
                    ui.label(
                        RichText::new(format!("{} / {count}", active + 1)).color(theme.accent),
                    );
                }
            });
        }

        ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
            for (idx, m) in ui_state.find_replace.results.iter().enumerate() {
                let selected = ui_state.find_replace.active_match == Some(idx);
                let path_prefix = if m.hier_path.is_empty() {
                    String::new()
                } else {
                    format!("{} -> ", m.hier_path.join("."))
                };
                let label = format!(
                    "{path_prefix}{} #{} [{}]: {}",
                    m.target_kind, m.index, m.field, m.matched_text
                );
                if ui.selectable_label(selected, label).clicked() {
                    jump_idx = Some(idx);
                }
                layout.register(format!("find.match.{idx}"));
            }
        });
    });

    if let Some(inner) = resp {
        layout.register_rect("find.window", inner.response.rect);
    }

    ui_state.find_replace.open = open;
    if trigger_find {
        ui_state.run_find_query();
    }
    if trigger_replace {
        ui_state.run_replace_all();
    }
    if let Some(idx) = jump_idx
        && let Some(m) = ui_state.find_replace.results.get(idx).cloned()
    {
        ui_state.find_replace.active_match = Some(idx);
        ui_state.navigate_to_sheet_and_target(
            &m.hier_path,
            Some(&m.target_kind),
            Some(m.index),
            Some(Point::new(m.pos[0], m.pos[1])),
        );
    }
}
