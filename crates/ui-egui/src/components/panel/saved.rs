// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of a [`PanelLayout`] that survives a restart (ADR 0014).
//!
//! Both hosts store [`SavedLayout`] as JSON. Reading it never fails: a file is
//! input like any other, so each value that is missing or makes no sense is
//! dropped and that part of the panel keeps its default.

use egui::{Pos2, Vec2};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::spec::spec;
use super::state::{DockSide, PanelId, PanelLayout, PanelPlacement, PanelState};

/// Version of the stored form. A layout of another version is not read.
const SAVED_LAYOUT_VERSION: u64 = 1;
/// Positions further out than this are garbage, not a large screen.
const POSITION_LIMIT: f64 = 100_000.0;
/// Smallest and largest floating or dock size worth restoring.
const SIZE_LIMITS: (f64, f64) = (40.0, 20_000.0);
/// Entries looked at, so that a huge list costs nothing.
const MAX_ENTRIES: usize = 64;

/// One value for each side that panels dock to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(crate) struct Sides<T> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bottom: Option<T>,
}

impl<T> Default for Sides<T> {
    fn default() -> Self {
        Self {
            left: None,
            right: None,
            bottom: None,
        }
    }
}

impl<T: Copy> Sides<T> {
    pub(crate) fn get(&self, side: DockSide) -> Option<T> {
        match side {
            DockSide::Left => self.left,
            DockSide::Right => self.right,
            DockSide::Bottom => self.bottom,
        }
    }

    pub(crate) fn set(&mut self, side: DockSide, value: Option<T>) {
        match side {
            DockSide::Left => self.left = value,
            DockSide::Right => self.right = value,
            DockSide::Bottom => self.bottom = value,
        }
    }
}

/// What is kept of one main panel. `None` means the panel's default.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(crate) struct SavedPanel {
    #[serde(rename = "panel", serialize_with = "panel_key")]
    pub id: PanelId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<bool>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "placement_slug"
    )]
    pub placement: Option<PanelPlacement>,
    /// Top-left of the floating window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f32; 2]>,
    /// Outer size of the floating window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 2]>,
    /// Top-left of the collapsed title card.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_pos: Option<[f32; 2]>,
    /// The canvas edge a side card belongs to.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "side_slug")]
    pub edge: Option<DockSide>,
    /// Whether a side card stood at its own side, where a dock collapses it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_side: Option<bool>,
    /// The user's own collapse toggle while a dock beside the card was in use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock_choice: Option<bool>,
}

fn key(id: PanelId) -> &'static str {
    spec(id).id_prefix
}

fn panel_key<S: Serializer>(id: &PanelId, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(key(*id))
}

fn placement_slug<S: Serializer>(
    placement: &Option<PanelPlacement>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    placement.map(PanelPlacement::slug).serialize(serializer)
}

fn side_slug<S: Serializer>(side: &Option<DockSide>, serializer: S) -> Result<S::Ok, S::Error> {
    side.map(|side| side.placement().slug())
        .serialize(serializer)
}

fn parse_id(value: &Value) -> Option<PanelId> {
    let name = value.as_str()?;
    PanelId::ALL.into_iter().find(|&id| key(id) == name)
}

fn parse_placement(value: &Value) -> Option<PanelPlacement> {
    let name = value.as_str()?;
    PanelPlacement::ALL.into_iter().find(|p| p.slug() == name)
}

fn number(value: &Value, min: f64, max: f64) -> Option<f32> {
    value
        .as_f64()
        .filter(|n| n.is_finite() && *n >= min && *n <= max)
        .map(|n| n as f32)
}

fn pair(value: &Value, min: f64, max: f64) -> Option<[f32; 2]> {
    match value.as_array()?.as_slice() {
        [x, y] => Some([number(x, min, max)?, number(y, min, max)?]),
        _ => None,
    }
}

fn position(value: &Value) -> Option<[f32; 2]> {
    pair(value, -POSITION_LIMIT, POSITION_LIMIT)
}

/// `value` if it can be stored and read back.
pub(crate) fn dock_size(value: f32) -> Option<f32> {
    number(&Value::from(value), SIZE_LIMITS.0, SIZE_LIMITS.1)
}

impl SavedPanel {
    fn parse(value: &Value) -> Option<Self> {
        let entry = value.as_object()?;
        let field = |name: &str| entry.get(name).unwrap_or(&Value::Null);
        Some(Self {
            id: parse_id(field("panel"))?,
            open: field("open").as_bool(),
            collapsed: field("collapsed").as_bool(),
            placement: parse_placement(field("placement")),
            pos: position(field("pos")),
            size: pair(field("size"), SIZE_LIMITS.0, SIZE_LIMITS.1),
            card_pos: position(field("card_pos")),
            edge: match parse_placement(field("edge")) {
                Some(PanelPlacement::DockLeft) => Some(DockSide::Left),
                Some(PanelPlacement::DockRight) => Some(DockSide::Right),
                _ => None,
            },
            at_side: field("at_side").as_bool(),
            dock_choice: field("dock_choice").as_bool(),
        })
    }

    fn capture(id: PanelId, state: &PanelState) -> Self {
        // Windows and full tabs belong to a document (ADR 0012): keep where the
        // panel last was inside the workspace, closed.
        let elsewhere = matches!(
            state.placement,
            PanelPlacement::Window | PanelPlacement::FullTab
        );
        let placement = if elsewhere {
            state.resting
        } else {
            state.placement
        };
        let point = |p: Pos2| position(&Value::from(vec![p.x, p.y]));
        Self {
            id,
            open: Some(state.open && (!elsewhere || !spec(id).closable)),
            collapsed: Some(state.collapsed && placement == PanelPlacement::Floating),
            placement: Some(placement),
            pos: state.floating_pos.and_then(point),
            size: state
                .floating_size
                .and_then(|s| Some([dock_size(s.x)?, dock_size(s.y)?])),
            card_pos: state.collapsed_pos.and_then(point),
            edge: state.edge,
            at_side: None,
            dock_choice: None,
        }
    }

    /// Lay this over the default state of the panel.
    fn restore(&self, state: &mut PanelState) {
        let spec = spec(self.id);
        if let Some(placement) = self.placement.filter(|p| {
            spec.allowed.contains(p)
                && !matches!(p, PanelPlacement::Window | PanelPlacement::FullTab)
        }) {
            state.placement = placement;
            state.resting = placement;
        }
        state.open = !spec.closable || self.open.unwrap_or(state.open);
        state.collapsed =
            state.placement == PanelPlacement::Floating && self.collapsed.unwrap_or(false);
        state.floating_pos = self.pos.map(|[x, y]| Pos2::new(x, y));
        state.floating_size = self.size.map(|[x, y]| Vec2::new(x, y));
        state.collapsed_pos = self.card_pos.map(|[x, y]| Pos2::new(x, y));
        state.edge = self.edge;
    }
}

/// The saved layout of the main panels, dock sizes and dock tabs.
///
/// Pinned copies, document windows and tabs, and the content of any panel are
/// not part of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SavedLayout {
    version: u64,
    panels: Vec<SavedPanel>,
    dock_size: Sides<f32>,
    #[serde(serialize_with = "active_keys")]
    active: Sides<PanelId>,
    /// The toolbar's stored choices (ADR 0015), read by the app.
    #[serde(skip_serializing_if = "Option::is_none")]
    toolbar: Option<Value>,
    /// The Home menu is folded to icons (phase 6), read by the app.
    #[serde(skip_serializing_if = "Option::is_none")]
    home_menu_collapsed: Option<bool>,
}

fn active_keys<S: Serializer>(active: &Sides<PanelId>, serializer: S) -> Result<S::Ok, S::Error> {
    Sides {
        left: active.left.map(key),
        right: active.right.map(key),
        bottom: active.bottom.map(key),
    }
    .serialize(serializer)
}

impl SavedLayout {
    /// Read a stored layout, keeping whatever of it makes sense.
    #[must_use]
    pub fn from_value(value: &Value) -> Self {
        let mut saved = Self::default();
        if value.get("version").and_then(Value::as_u64) != Some(SAVED_LAYOUT_VERSION) {
            return saved;
        }
        saved.version = SAVED_LAYOUT_VERSION;
        let entries = value.get("panels").and_then(Value::as_array);
        for entry in entries.into_iter().flatten().take(MAX_ENTRIES) {
            // The first entry of a panel counts.
            if let Some(panel) = SavedPanel::parse(entry)
                && saved.panel(panel.id).is_none()
            {
                saved.panels.push(panel);
            }
        }
        for side in [DockSide::Left, DockSide::Right, DockSide::Bottom] {
            let name = side.placement().slug();
            let size = value
                .get("dock_size")
                .and_then(|sizes| sizes.get(name))
                .and_then(|n| number(n, SIZE_LIMITS.0, SIZE_LIMITS.1));
            saved.dock_size.set(side, size);
            let active = value
                .get("active")
                .and_then(|active| active.get(name))
                .and_then(parse_id);
            saved.active.set(side, active);
        }
        saved.toolbar = value.get("toolbar").filter(|v| v.is_object()).cloned();
        saved.home_menu_collapsed = value.get("home_menu_collapsed").and_then(Value::as_bool);
        saved
    }

    /// Whether the Home menu was folded, if stored.
    #[must_use]
    pub fn home_menu_collapsed(&self) -> Option<bool> {
        self.home_menu_collapsed
    }

    /// Store whether the Home menu is folded.
    pub fn set_home_menu_collapsed(&mut self, collapsed: bool) {
        self.home_menu_collapsed = Some(collapsed);
    }

    /// The toolbar's stored choices, if any.
    #[must_use]
    pub fn toolbar(&self) -> Option<&Value> {
        self.toolbar.as_ref()
    }

    /// Store the toolbar's choices with the layout.
    pub fn set_toolbar(&mut self, toolbar: Value) {
        self.toolbar = Some(toolbar);
    }

    pub(crate) fn panel(&self, id: PanelId) -> Option<&SavedPanel> {
        self.panels.iter().find(|panel| panel.id == id)
    }

    pub(crate) fn panel_mut(&mut self, id: PanelId) -> Option<&mut SavedPanel> {
        self.panels.iter_mut().find(|panel| panel.id == id)
    }
}

impl<'de> Deserialize<'de> for SavedLayout {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Value::deserialize(deserializer).map(|value| Self::from_value(&value))
    }
}

impl PanelLayout {
    /// What to store of the layout.
    #[must_use]
    pub fn to_saved(&self) -> SavedLayout {
        let mut active = Sides::default();
        for side in [DockSide::Left, DockSide::Right, DockSide::Bottom] {
            let docked = |id: &PanelId| {
                let state = self.get(*id);
                state.open && state.placement == side.placement()
            };
            active.set(side, self.chosen(side).filter(docked));
        }
        SavedLayout {
            version: SAVED_LAYOUT_VERSION,
            panels: PanelId::ALL
                .into_iter()
                .map(|id| SavedPanel::capture(id, self.get(id)))
                .collect(),
            dock_size: self.dock_sizes,
            active,
            toolbar: None,
            home_menu_collapsed: None,
        }
    }

    /// Replace the layout of the main panels by `saved`; what it does not say
    /// is the default, so an empty one resets. Pinned panels, document windows
    /// and tabs stay as they are.
    pub fn apply_saved(&mut self, saved: &SavedLayout) {
        let defaults = Self::default();
        for id in PanelId::ALL {
            let mut state = *defaults.get(id);
            if let Some(panel) = saved.panel(id) {
                panel.restore(&mut state);
            }
            *self.get_mut(id) = state;
        }
        self.restart(saved.dock_size, saved.active);
    }
}

#[cfg(test)]
mod tests;
