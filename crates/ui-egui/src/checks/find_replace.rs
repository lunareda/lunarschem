// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the Find & Replace panel (`Ctrl/Cmd+F`, `Ctrl/Cmd+H`) supporting sheet &
//! hierarchical search, regex/case/whole-word filters, and click-to-descend jump.

use egui::{RichText, ScrollArea, Ui};
use ferroschem_core::Point;
use ferroschem_engine::FindMatch;
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::app::types::AppView;
use crate::components::panel::{PanelFrame, PanelId, PanelView};
use crate::components::search_box::SearchBox;
use crate::components::select_list::{ListRow, list_row};
use crate::components::text_access::AcceptSetValue;

/// Content of the Find & Replace panel.
#[derive(Debug, Clone, Default)]
pub struct FindReplaceState {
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
        self.open_panel(PanelId::FindReplace);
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
                self.report_error(err.to_string());
            }
        }
    }

    /// Pan the canvas so that `p` is in its middle.
    pub(crate) fn center_canvas_on(&mut self, p: Point) {
        if let Some(vp) = self.last_layout.unoccluded_rect {
            let center_world = self.camera.screen_to_world(vp.center());
            let dx_screen = (p.x - center_world.x) * self.camera.zoom;
            let dy_screen = (p.y - center_world.y) * self.camera.zoom;
            self.camera
                .pan_by_screen(Point::new(-dx_screen, -dy_screen));
            self.refit_on_viewport_change = false;
            self.pending_fit = false;
        }
    }

    /// Pan the canvas to `p` if it cannot be seen.
    pub(crate) fn bring_on_screen(&mut self, p: Point) {
        let on_screen = self.camera.world_to_screen(p);
        let seen = self
            .last_layout
            .unoccluded_rect
            .is_none_or(|view| view.contains(on_screen));
        if !seen && !self.pending_fit {
            self.center_canvas_on(p);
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
        // From a pinned panel the target may be in another document.
        self.adopt_drawn_document();
        // The target is on the schematic, which a full tab hides.
        self.show_document_view();
        // Asked from a panel window while Home was shown.
        self.view = AppView::Workspace;
        if let Err(err) = self
            .session
            .execute("hier.navigate", &json!({ "path": hier_path }))
        {
            self.report_error(err.to_string());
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
            self.center_canvas_on(p);
        } else {
            self.pending_fit = true;
        }
        self.sync_from_revision();
    }
}

pub(crate) const VIEW: PanelView<FerroSchemUi> = PanelView {
    document: FerroSchemUi::active_document_title,
    caption,
    header_lead: |_, _, _| {},
    header_actions: |_, _, _| {},
    body,
};

fn caption(ui_state: &FerroSchemUi) -> String {
    ui_state.find_replace.status_msg.clone().unwrap_or_else(|| {
        if ui_state.find_replace.replace_mode {
            "Replace".to_owned()
        } else {
            "Search".to_owned()
        }
    })
}

/// Width for a text field sharing its row with `others` points of other widgets.
fn field_width(ui: &Ui, preferred: f32, others: f32) -> f32 {
    (ui.available_width() - others).clamp(60.0, preferred)
}

fn text_width(ui: &Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        // ui-components: allow: measures text width only, never painted
        .layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE);
    galley.size().x + ui.spacing().button_padding.x * 2.0 + ui.spacing().item_spacing.x
}

fn body(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    let mut trigger_find = false;
    let mut trigger_replace = false;
    let mut jump_idx: Option<usize> = None;
    let scale = (ui_state.typography.ui_size / 15.0).max(1.0);

    ui.horizontal(|ui| {
        ui.label("Find:");
        let width = field_width(ui, (270.0 * scale).round(), text_width(ui, "Find") + 8.0);
        let fr = &mut ui_state.find_replace;
        let edit = SearchBox::new(&mut fr.query)
            .hint("Name, value, symbol, or regex...")
            .width(width)
            .focus_pending(&mut fr.focus_pending)
            .keep_text_on_escape()
            .show(ui, theme);
        frame.layout.register_rect("find.query", edit.rect);
        if edit.changed || edit.submitted {
            trigger_find = true;
        }
        let run = ui.button("Find");
        frame.layout.register_rect("find.run", run.rect);
        if run.clicked() {
            trigger_find = true;
        }
    });

    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut ui_state.find_replace.replace_mode, "Replace");
        let state = &mut ui_state.find_replace;
        for (flag, label) in [
            (&mut state.scope_hierarchy, "All sheets"),
            (&mut state.case_sensitive, "Aa"),
            (&mut state.whole_word, "Word"),
            (&mut state.use_regex, "Regex"),
        ] {
            trigger_find |= ui.checkbox(flag, label).changed();
        }
    });

    if ui_state.find_replace.replace_mode {
        ui.horizontal_wrapped(|ui| {
            ui.label("With:");
            let width = field_width(ui, (240.0 * scale).round(), text_width(ui, "Replace All"));
            ui.add(
                egui::TextEdit::singleline(&mut ui_state.find_replace.replacement)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text("Replacement text")
                    .desired_width(width),
            )
            .accept_set_value(ui, &mut ui_state.find_replace.replacement);
            let replace = ui.button("Replace All");
            frame.layout.register_rect("find.replace_all", replace.rect);
            trigger_replace = replace.clicked();
        });
    }

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Prop:").color(theme.text_muted));
        let width = field_width(ui, (220.0 * scale).round(), 0.0);
        let pk_resp = ui
            .add(
                egui::TextEdit::singleline(&mut ui_state.find_replace.prop_key)
                    .margin(crate::style::INPUT_MARGIN)
                    .hint_text("optional key (e.g. value)")
                    .desired_width(width),
            )
            .accept_set_value(ui, &mut ui_state.find_replace.prop_key);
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
            let cur = ui_state.find_replace.active_match.unwrap_or(0);
            let prev = ui.button("Prev");
            frame.layout.register_rect("find.prev", prev.rect);
            if prev.clicked() {
                jump_idx = Some(cur.checked_sub(1).unwrap_or(count - 1));
            }
            let next = ui.button("Next");
            frame.layout.register_rect("find.next", next.rect);
            if next.clicked() {
                jump_idx = Some(cur.saturating_add(1) % count);
            }
            if let Some(active) = ui_state.find_replace.active_match {
                ui.label(RichText::new(format!("{} / {count}", active + 1)).color(theme.accent));
            }
        });
    }

    ScrollArea::vertical()
        .id_salt("find_results_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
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
                if list_row(ui, &ListRow::new(&label), selected, theme).clicked() {
                    jump_idx = Some(idx);
                }
                frame.layout.register(format!("find.match.{idx}"));
            }
        });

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
