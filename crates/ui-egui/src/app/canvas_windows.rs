// SPDX-License-Identifier: GPL-3.0-or-later
//! Documents shown in an OS window of their own: schematic windows.
//!
//! Such a document stays a tab of the main window, and its tab there brings
//! its window to the front, but its canvas is drawn only in its own window.
//! The main window never shows a document that has a window.
//!
//! A window is drawn like a pinned panel ([`pinned`](super::pinned)): its tab
//! is swapped into the live fields with none of the side effects of a tab
//! switch. The canvas tools are swapped as well, so that a wire started in one
//! window does not show in another, and each window keeps its own scene cache,
//! whose key only holds a document's revision.

use std::mem;
use std::sync::Arc;

use egui::Vec2;
use ferroschem_core::Point;
use ferroschem_render::IndexedScene;

use crate::app::FerroSchemUi;
use crate::app::SceneCacheKey;
use crate::app::auto_fit::FitSettle;
use crate::app::types::{
    ActiveTool, AppView, DragLabelState, DragMoveState, PlaceToolState, ShellLayoutSnapshot,
    SymbolDrawState, ToolbarMenuState, WireDrawState,
};
use crate::canvas::clipboard::{PasteToolState, UiRubberbandMode};
use crate::canvas::probe::ProbeDiffDrag;
use crate::canvas::snap::HitTarget;
use crate::components::panel::WindowGeometry;
use crate::components::toast::Severity;

/// Most documents in windows of their own at once.
pub const MAX_CANVAS_WINDOWS: usize = 8;

/// Size of a new schematic window.
pub(crate) const CANVAS_WINDOW_SIZE: Vec2 = Vec2::new(960.0, 680.0);

/// Smallest schematic window.
pub(crate) const CANVAS_WINDOW_MIN: Vec2 = Vec2::new(480.0, 360.0);

/// What a window draws with in place of the main window's canvas state.
#[derive(Default)]
pub(crate) struct CanvasTools {
    toolbar_menu: ToolbarMenuState,
    active_tool: ActiveTool,
    wire_draw: WireDrawState,
    place_tool: PlaceToolState,
    paste_tool: Option<PasteToolState>,
    symbol_draw: SymbolDrawState,
    drag_move: Option<DragMoveState>,
    move_rubberband_override: Option<UiRubberbandMode>,
    selected_label: Option<(usize, usize)>,
    drag_label: Option<DragLabelState>,
    probe_diff_drag: Option<ProbeDiffDrag>,
    marquee_anchor: Option<Point>,
    hovered_world: Option<Point>,
    hovered_hit: HitTarget,
    scene_cache: Option<(SceneCacheKey, Arc<IndexedScene>)>,
    fit_settle: Option<FitSettle>,
    last_layout: ShellLayoutSnapshot,
}

impl CanvasTools {
    fn swap(&mut self, ui: &mut FerroSchemUi) {
        mem::swap(&mut self.toolbar_menu, &mut ui.toolbar_menu);
        mem::swap(&mut self.active_tool, &mut ui.active_tool);
        mem::swap(&mut self.wire_draw, &mut ui.wire_draw);
        mem::swap(&mut self.place_tool, &mut ui.place_tool);
        mem::swap(&mut self.paste_tool, &mut ui.paste_tool);
        mem::swap(&mut self.symbol_draw, &mut ui.symbol_draw);
        mem::swap(&mut self.drag_move, &mut ui.drag_move);
        mem::swap(
            &mut self.move_rubberband_override,
            &mut ui.move_rubberband_override,
        );
        mem::swap(&mut self.selected_label, &mut ui.selected_label);
        mem::swap(&mut self.drag_label, &mut ui.drag_label);
        mem::swap(&mut self.probe_diff_drag, &mut ui.probe_diff_drag);
        mem::swap(&mut self.marquee_anchor, &mut ui.marquee_anchor);
        mem::swap(&mut self.hovered_world, &mut ui.hovered_world);
        mem::swap(&mut self.hovered_hit, &mut ui.hovered_hit);
        mem::swap(&mut self.scene_cache, &mut ui.scene_cache);
        mem::swap(&mut self.fit_settle, &mut ui.fit_settle);
        mem::swap(&mut self.last_layout, &mut ui.last_layout);
    }
}

/// A document shown in a window of its own.
pub(crate) struct CanvasWindow {
    pub(crate) tab_id: u64,
    /// What the window was created with: eframe would fight the user over a
    /// size or position that changes later.
    pub(crate) opening: WindowGeometry,
    /// Where the window was last seen.
    pub(crate) geometry: WindowGeometry,
    pub(crate) tools: CanvasTools,
    /// Bring the window to the front when next drawn.
    pub(crate) focus: bool,
}

impl FerroSchemUi {
    /// Whether the document in `tab_id` is shown in a window of its own.
    #[must_use]
    pub fn in_canvas_window(&self, tab_id: u64) -> bool {
        self.canvas_windows.iter().any(|w| w.tab_id == tab_id)
    }

    /// The tabs whose documents have a window of their own, oldest first.
    #[must_use]
    pub fn canvas_window_tabs(&self) -> Vec<u64> {
        self.canvas_windows.iter().map(|w| w.tab_id).collect()
    }

    /// The tab whose window is being drawn, if one is.
    #[must_use]
    pub const fn drawing_canvas_window(&self) -> Option<u64> {
        self.canvas_window
    }

    /// Show the document in `tab_id` in a window of its own. The main window
    /// moves to another document first. Returns whether it has a window now.
    pub fn move_tab_to_window(&mut self, tab_id: u64) -> bool {
        if self.in_canvas_window(tab_id) {
            self.focus_canvas_window(tab_id);
            return true;
        }
        if self.canvas_window.is_some() {
            return false;
        }
        if !self.panels.os_windows() {
            self.report_error("Windows of their own need the desktop app.");
            return false;
        }
        if self.canvas_windows.len() >= MAX_CANVAS_WINDOWS {
            self.report_error(format!(
                "At most {MAX_CANVAS_WINDOWS} documents can have windows of their own."
            ));
            return false;
        }
        let Some(index) = self.find_tab_index_by_id(tab_id) else {
            return false;
        };
        if tab_id == self.active_tab_id {
            let Some(other) = self.main_window_neighbor(index) else {
                self.toasts.push(
                    Severity::Warning,
                    "Open another tab first, so that the main window keeps a document.",
                );
                return false;
            };
            if !self.switch_tab(other) {
                return false;
            }
        }
        let tools = CanvasTools::default();
        let opening = WindowGeometry {
            pos: None,
            size: Some(CANVAS_WINDOW_SIZE),
        };
        self.canvas_windows.push(CanvasWindow {
            tab_id,
            opening,
            geometry: opening,
            tools,
            focus: true,
        });
        true
    }

    /// Put the document in `tab_id` back in the main window and show it there.
    pub fn return_tab_to_main(&mut self, tab_id: u64) -> bool {
        if self.canvas_window.is_some() || !self.in_canvas_window(tab_id) {
            return false;
        }
        self.canvas_windows.retain(|w| w.tab_id != tab_id);
        self.view = AppView::Workspace;
        if let Some(index) = self.find_tab_index_by_id(tab_id) {
            let _ = self.switch_tab(index);
        }
        true
    }

    /// Bring the window of `tab_id` to the front when it is next drawn.
    pub(crate) fn focus_canvas_window(&mut self, tab_id: u64) {
        if let Some(window) = self.canvas_windows.iter_mut().find(|w| w.tab_id == tab_id) {
            window.focus = true;
        }
    }

    /// The nearest tab after `index`, else before it, that the main window can
    /// show.
    pub(crate) fn main_window_neighbor(&self, index: usize) -> Option<usize> {
        let ids: Vec<Option<u64>> = (0..self.tabs.len()).map(|i| self.tab_id_at(i)).collect();
        let free = |i: &usize| {
            *i != index
                && ids
                    .get(*i)
                    .copied()
                    .flatten()
                    .is_some_and(|id| !self.in_canvas_window(id))
        };
        (index + 1..ids.len())
            .find(free)
            .or_else(|| (0..index).rev().find(free))
    }

    /// Forget the window of a tab that is closing or coming back.
    pub(crate) fn forget_canvas_window(&mut self, tab_id: u64) {
        self.canvas_windows.retain(|w| w.tab_id != tab_id);
    }

    /// Run `act` with the document of the window of `tab_id` and that
    /// window's canvas tools in the live fields.
    pub(crate) fn with_canvas_window<R>(
        &mut self,
        tab_id: u64,
        act: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        let index = self
            .canvas_windows
            .iter()
            .position(|w| w.tab_id == tab_id)?;
        let mut tools = mem::take(&mut self.canvas_windows.get_mut(index)?.tools);
        let tabs_before = self.tabs.len();
        let out = self.with_tab(tab_id, |ui| {
            tools.swap(ui);
            ui.canvas_window = Some(tab_id);
            let out = act(ui);
            ui.canvas_window = None;
            tools.swap(ui);
            out
        });
        // The window may have gone while drawn, for example by closing its tab.
        if let Some(window) = self.canvas_windows.iter_mut().find(|w| w.tab_id == tab_id) {
            window.tools = tools;
        }
        // A document opened from the window, such as a symbol just made from
        // it, is shown in the main window.
        if self.tabs.len() > tabs_before {
            let _ = self.switch_tab(self.tabs.len().saturating_sub(1));
        }
        out
    }

    /// Asked from a schematic window for a panel: a panel that belongs to one
    /// document opens as that document's own window, any other is refused
    /// with a note, as it would show the main window's document. Returns
    /// whether the request was handled here.
    pub(crate) fn panel_from_canvas_window(
        &mut self,
        id: crate::components::panel::PanelId,
        toggle: bool,
    ) -> bool {
        use crate::app::document_panels::document_bound;
        use crate::components::panel::{PanelPlacement, spec};
        if self.canvas_window.is_none() {
            return false;
        }
        if document_bound(id) {
            if toggle && self.document_window(id).is_some() {
                self.close_panel(id);
            } else {
                self.open_document_panel(id, PanelPlacement::Window);
            }
        } else {
            self.note_main_window_only(spec(id).short_title);
        }
        true
    }

    /// Tell the user that `what` is only in the main window.
    pub(crate) fn note_main_window_only(&mut self, what: &str) {
        self.toasts.push_in(
            self.active_tab_id,
            "canvas_window",
            Severity::Info,
            format!("{what} is in the main window, for the document shown there."),
        );
    }
}
