// SPDX-License-Identifier: GPL-3.0-or-later
//! The `set_panel` bridge command and the `panels` snapshot key, shared by every
//! workspace panel, and `pin_panel` / `set_pinned_panel` with `pinned_panels`.

use std::collections::BTreeMap;

use lunarschem_ui_egui::components::panel::spec;
use lunarschem_ui_egui::{AppView, LunarSchemUi, PanelId, PanelPlacement};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One entry of the `panels` snapshot key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPanelState {
    /// Asked for by the user, whether or not it can be seen.
    pub open: bool,
    /// On screen now.
    pub shown: bool,
    pub placement: String,
    pub collapsed: bool,
}

/// One entry of the `pinned_panels` snapshot key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPinnedPanel {
    pub key: u64,
    pub panel: String,
    /// Title of the document the panel belongs to.
    pub document: String,
    pub tab_id: u64,
    pub collapsed: bool,
    /// `copy` for a pinned copy, `window` or `tab` for the document's own.
    pub role: String,
}

/// Stable bridge name of a panel.
const fn panel_slug(id: PanelId) -> &'static str {
    match id {
        PanelId::Browser => "browser",
        PanelId::Inspector => "inspector",
        PanelId::ScriptConsole => "script_console",
        PanelId::Netlist => "netlist",
        PanelId::Waveforms => "waveforms",
        PanelId::Erc => "erc",
        PanelId::FindReplace => "find",
        PanelId::SimSetup => "sim_setup",
        PanelId::Assistant => "assistant",
        PanelId::Digital => "digital",
        PanelId::LayoutChecks => "layout_checks",
        PanelId::Layout => "layout",
        PanelId::Workspace => "workspace",
        PanelId::History => "history",
    }
}

pub(crate) fn panel_states(ui: &LunarSchemUi) -> BTreeMap<String, WebPanelState> {
    let has_schematic = ui.session.document.as_schematic().is_some();
    PanelId::ALL
        .into_iter()
        .map(|id| {
            let state = ui.panels.get(id);
            // The active document's own window or tab, if it has one.
            let own = ui.document_placement(id);
            let in_window =
                own == Some(PanelPlacement::Window) || (own.is_none() && ui.panels.in_window(id));
            let in_view = ui.view == AppView::Workspace;
            let shown = match own {
                Some(PanelPlacement::Window) => true,
                _ => (in_view || in_window) && ui.panels.is_shown(id, has_schematic),
            };
            let entry = WebPanelState {
                open: ui.panel_open_here(id),
                shown,
                placement: own.unwrap_or(state.placement).slug().to_owned(),
                collapsed: own.is_none() && state.collapsed,
            };
            (panel_slug(id).to_owned(), entry)
        })
        .collect()
}

pub(crate) fn pinned_states(ui: &LunarSchemUi) -> Vec<WebPinnedPanel> {
    ui.pinned_panels()
        .iter()
        .map(|panel| WebPinnedPanel {
            key: panel.key(),
            panel: panel_slug(panel.kind()).to_owned(),
            document: ui.document_title(panel.tab_id()),
            tab_id: panel.tab_id(),
            collapsed: panel.collapsed(),
            role: match panel.placement() {
                _ if panel.is_copy() => "copy",
                PanelPlacement::FullTab => "tab",
                _ => "window",
            }
            .to_owned(),
        })
        .collect()
}

fn optional_bool(params: &Value, command: &str, key: &str) -> Result<Option<bool>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("`{key}` for `{command}` must be a boolean")),
    }
}

fn named_panel(params: &Value, command: &str) -> Result<PanelId, String> {
    let name = params
        .get("panel")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string `panel` for `{command}`"))?;
    PanelId::ALL
        .into_iter()
        .find(|&id| panel_slug(id) == name)
        .ok_or_else(|| format!("unknown panel `{name}`"))
}

/// Apply `pin_panel {panel}`: pin a copy for the active document.
pub(crate) fn pin_panel(ui: &mut LunarSchemUi, params: &Value) -> Result<(), String> {
    let id = named_panel(params, "pin_panel")?;
    ui.pin_panel(id).map(|_| ())
}

/// Apply `set_pinned_panel {key, open?, collapsed?}`; `open: false` closes.
pub(crate) fn set_pinned_panel(ui: &mut LunarSchemUi, params: &Value) -> Result<(), String> {
    let key = params
        .get("key")
        .and_then(Value::as_u64)
        .ok_or_else(|| "missing non-negative `key` for `set_pinned_panel`".to_owned())?;
    let open = optional_bool(params, "set_pinned_panel", "open")?;
    let collapsed = optional_bool(params, "set_pinned_panel", "collapsed")?;
    if !ui.pinned_panels().iter().any(|panel| panel.key() == key) {
        return Err(format!("no pinned panel with key {key}"));
    }
    if let Some(collapsed) = collapsed {
        ui.set_pinned_collapsed(key, collapsed);
    }
    if open == Some(false) {
        ui.close_pinned(key);
    }
    Ok(())
}

/// Apply `set_panel {panel, open?, placement?, collapsed?}`. Nothing changes
/// unless every parameter is valid.
pub(crate) fn set_panel(ui: &mut LunarSchemUi, params: &Value) -> Result<(), String> {
    let id = named_panel(params, "set_panel")?;
    let name = panel_slug(id);
    if id == PanelId::Assistant && !ui.show_ai_features {
        return Err("the assistant panel does not exist while AI features are off".to_owned());
    }
    let placement = match params.get("placement") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let raw = value
                .as_str()
                .ok_or_else(|| "`placement` for `set_panel` must be a string".to_owned())?;
            let parsed = PanelPlacement::ALL
                .into_iter()
                .find(|p| p.slug() == raw)
                .ok_or_else(|| format!("unknown placement `{raw}`"))?;
            if !spec(id).allowed.contains(&parsed) {
                return Err(format!("panel `{name}` cannot be placed in `{raw}`"));
            }
            if parsed == PanelPlacement::Window && !ui.panels.os_windows() {
                return Err(format!(
                    "placement `{raw}` is not supported here: this build cannot open \
                     separate windows"
                ));
            }
            Some(parsed)
        }
    };
    let open = optional_bool(params, "set_panel", "open")?;
    let collapsed = optional_bool(params, "set_panel", "collapsed")?;
    if open == Some(false) && !spec(id).closable {
        return Err(format!("panel `{name}` cannot be closed"));
    }

    if let Some(placement) = placement {
        ui.set_panel_placement(id, placement);
    }
    if let Some(open) = open {
        set_open(ui, id, open);
    }
    if let Some(collapsed) = collapsed {
        ui.set_panel_collapsed(id, collapsed);
    }
    Ok(())
}

/// Open or close a panel. One already on screen is left as it is, even collapsed.
pub(crate) fn set_open(ui: &mut LunarSchemUi, id: PanelId, open: bool) {
    let has_schematic = ui.session.document.as_schematic().is_some();
    if !open {
        ui.set_panel_open(id, false);
    } else if !ui.panels.is_shown(id, has_schematic)
        || ui.panels.in_window(id)
        || ui.document_window(id).is_some()
    {
        if id == PanelId::Netlist && has_schematic {
            ui.open_netlist_preview(ui.netlist_preview.format);
        } else {
            ui.open_panel(id);
        }
    }
}
