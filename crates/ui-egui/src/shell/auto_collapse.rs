// SPDX-License-Identifier: GPL-3.0-or-later
//! Collapses the side cards to make room, and gives them back.
//!
//! A dock in use collapses the card standing on its side: the Browser for the
//! left one, the Inspector for the right one. A narrow canvas collapses both.
//! Docked side panels are never touched.

use egui::Rect;

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::panel::{DockSide, PanelId, PanelPlacement, SavedLayout, edge_of};

/// Each side panel and the dock that collapses it.
const PAIRS: [(PanelId, DockSide); 2] = [
    (PanelId::Browser, DockSide::Left),
    (PanelId::Inspector, DockSide::Right),
];

/// Canvases narrower than these collapse the Inspector, and the Browser too.
const NARROW_CANVAS: f32 = 760.0;
const TINY_CANVAS: f32 = 680.0;

/// What a card should be while, and after, its dock is in use.
#[derive(Debug, Clone, Copy)]
struct SideDock {
    /// The state to return to.
    before: bool,
    /// The user's toggle while the dock was on screen.
    choice: Option<bool>,
    on_screen: bool,
    /// The card stood floating at that side when the dock came into use.
    applies: bool,
}

/// State of the rule, in the order of [`PAIRS`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct SideDocks {
    records: [Option<SideDock>; 2],
    /// Whether each card stood at its side when last drawn floating.
    at_side: [bool; 2],
    /// What each card was before a narrow canvas collapsed it.
    before_narrow: [Option<bool>; 2],
    /// The user's toggle beside a dock, from a restored layout, until the
    /// first frame takes it up.
    restored_choice: [Option<bool>; 2],
}

impl Default for SideDocks {
    fn default() -> Self {
        Self {
            records: [None; 2],
            at_side: [true; 2],
            before_narrow: [None; 2],
            restored_choice: [None; 2],
        }
    }
}

impl SideDocks {
    /// The rule as it starts out with a restored layout.
    pub(crate) fn restored(saved: &SavedLayout) -> Self {
        let mut docks = Self::default();
        for (index, (panel, _)) in PAIRS.into_iter().enumerate() {
            let entry = saved.panel(panel);
            docks.at_side[index] = entry.and_then(|p| p.at_side).unwrap_or(true);
            docks.restored_choice[index] = entry.and_then(|p| p.dock_choice);
        }
        docks
    }
}

impl LunarSchemUi {
    /// The user collapsed or expanded `id`, which wins over the docks' rule.
    pub(crate) fn note_collapse_choice(&mut self, id: PanelId, collapsed: bool) {
        for ((panel, _), before) in PAIRS.into_iter().zip(&mut self.side_docks.before_narrow) {
            if panel == id {
                *before = None;
            }
        }
        for ((panel, _), record) in PAIRS.into_iter().zip(&mut self.side_docks.records) {
            let Some(record) = record.as_mut().filter(|_| panel == id) else {
                continue;
            };
            if record.on_screen {
                record.choice = Some(collapsed);
            } else {
                record.before = collapsed;
                record.choice = None;
            }
        }
    }

    /// Whether the user wants the card of pair `index` collapsed, whatever a
    /// dock or a narrow canvas has done to it for the time being.
    fn chosen_collapsed(&self, index: usize, panel: PanelId) -> bool {
        if !self.panels.get(panel).collapsed {
            return false;
        }
        let narrow = self.side_docks.before_narrow.get(index).copied().flatten();
        let dock = self.side_docks.records.get(index).copied().flatten();
        narrow
            .or_else(|| {
                dock.filter(|record| record.applies)
                    .map(|record| record.choice.unwrap_or(record.before))
            })
            .unwrap_or(true)
    }

    /// Put the user's own choices about the side cards into `saved`.
    pub(crate) fn save_side_choices(&self, saved: &mut SavedLayout) {
        for (index, ((panel, _), at_side)) in
            PAIRS.into_iter().zip(self.side_docks.at_side).enumerate()
        {
            let collapsed = self.chosen_collapsed(index, panel);
            let dock_choice = self
                .side_docks
                .records
                .get(index)
                .copied()
                .flatten()
                .filter(|record| record.applies && record.on_screen)
                .and_then(|record| record.choice)
                // Collapsed is what the dock does anyway; only an opened card needs keeping.
                .filter(|collapsed| !collapsed);
            if let Some(entry) = saved.panel_mut(panel) {
                entry.collapsed = Some(collapsed);
                entry.at_side = Some(at_side);
                entry.dock_choice = dock_choice;
            }
        }
    }

    /// Collapse a side card while another panel is docked on its side and
    /// restore it afterwards. A choice the user made meanwhile wins over both.
    pub(crate) fn sync_side_docks(&mut self) {
        if self.drawing_other_document() {
            return;
        }
        let has_schematic = self.has_schematic();
        let mut docks = self.side_docks;
        for (index, (((panel, side), slot), at_side)) in PAIRS
            .into_iter()
            .zip(&mut docks.records)
            .zip(docks.at_side)
            .enumerate()
        {
            // Taken up on the first frame after a restore, used or not.
            let restored_choice = docks.restored_choice.get_mut(index).and_then(Option::take);
            // A dock hidden behind a symbol, or by a document's own window, is
            // still in use, just not on screen.
            let in_use = PanelId::ALL.into_iter().any(|id| {
                let state = self.panels.get(id);
                id != panel && state.open && state.placement == side.placement()
            });
            let on_screen = self
                .panels
                .docked(side, has_schematic)
                .any(|id| id != panel);
            let floating = self.panels.placement(panel) == PanelPlacement::Floating;
            let collapsed = self.panels.get(panel).collapsed;
            let set = match slot {
                None if in_use => {
                    let applies = floating && at_side;
                    *slot = Some(SideDock {
                        before: collapsed,
                        choice: restored_choice,
                        on_screen,
                        applies,
                    });
                    // A toggle the user made beside the dock before a reload
                    // still wins: the card was restored as they left it.
                    (applies && on_screen && restored_choice.is_none()).then_some(true)
                }
                None => None,
                Some(record) if !in_use => {
                    let restore = record.choice.unwrap_or(record.before);
                    let applies = record.applies;
                    *slot = None;
                    applies.then_some(restore)
                }
                Some(record) => {
                    // Once docked, the card is the user's to place.
                    record.applies &= floating;
                    let changed = record.on_screen != on_screen;
                    record.on_screen = on_screen;
                    let otherwise = on_screen || record.before;
                    (changed && record.applies).then_some(record.choice.unwrap_or(otherwise))
                }
            };
            // Never takes a docked card out of its dock.
            if let Some(set) = set.filter(|_| floating) {
                self.panels.set_collapsed(panel, set);
            }
        }
        self.side_docks = docks;
    }

    /// Collapse the floating side cards when the canvas becomes narrow, or
    /// the window becomes a phone's: a phone held sideways is wide but too
    /// short for open cards beside the canvas.
    pub(crate) fn collapse_side_cards_when_narrow(&mut self, canvas_width: f32, phone: bool) {
        let is_narrow = phone || canvas_width < NARROW_CANVAS;
        if is_narrow && !self.last_narrow_viewport {
            for (index, (id, _)) in PAIRS.into_iter().enumerate() {
                let wanted = phone || id == PanelId::Inspector || canvas_width < TINY_CANVAS;
                if wanted && self.panels.placement(id) == PanelPlacement::Floating {
                    // A card already collapsed here keeps the choice behind that.
                    let chosen = self.chosen_collapsed(index, id);
                    self.panels.set_collapsed(id, true);
                    if let Some(before) = self.side_docks.before_narrow.get_mut(index) {
                        *before = Some(chosen);
                    }
                }
            }
        }
        self.last_narrow_viewport = is_narrow;
    }

    /// Room the floating side cards take from fit-to-view on the left and the
    /// right of `canvas`: only expanded ones standing at a side.
    pub(crate) fn side_card_insets(
        &mut self,
        canvas: Rect,
        layout: &ShellLayoutSnapshot,
    ) -> (f32, f32) {
        let has_schematic = self.has_schematic();
        let (mut left, mut right) = (0.0_f32, 0.0_f32);
        let rects = [layout.browser_rect, layout.inspector_rect];
        for (((panel, side), rect), at_side) in PAIRS
            .into_iter()
            .zip(rects)
            .zip(&mut self.side_docks.at_side)
        {
            let Some(rect) = rect else {
                continue;
            };
            if self.panels.placement(panel) != PanelPlacement::Floating {
                continue;
            }
            // A collapsed card is a tab, which says nothing about where it stood.
            if !self.panels.is_expanded(panel, has_schematic) {
                continue;
            }
            let edge = edge_of(rect, canvas);
            *at_side = edge == Some(side);
            let inset = rect.width() + 24.0;
            match edge {
                Some(DockSide::Left) => left = left.max(inset),
                Some(DockSide::Right) => right = right.max(inset),
                Some(DockSide::Bottom) | None => {}
            }
        }
        (left, right)
    }
}
