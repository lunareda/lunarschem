// SPDX-License-Identifier: GPL-3.0-or-later
//! The `set_panel` bridge command and the `panels` snapshot key, shared by every
//! workspace panel.

use std::collections::BTreeMap;

use ferroschem_ui_egui::components::panel::spec;
use ferroschem_ui_egui::{AppView, FerroSchemUi, PanelId, PanelPlacement};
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

/// Stable bridge name of a panel.
const fn panel_slug(id: PanelId) -> &'static str {
    match id {
        PanelId::ScriptConsole => "script_console",
        PanelId::Netlist => "netlist",
        PanelId::Waveforms => "waveforms",
        PanelId::Erc => "erc",
        PanelId::FindReplace => "find",
        PanelId::SimSetup => "sim_setup",
        PanelId::Assistant => "assistant",
    }
}

pub(crate) fn panel_states(ui: &FerroSchemUi) -> BTreeMap<String, WebPanelState> {
    let has_schematic = ui.session.document.as_schematic().is_some();
    PanelId::ALL
        .into_iter()
        .map(|id| {
            let state = ui.panels.get(id);
            let entry = WebPanelState {
                open: state.open,
                shown: ui.view == AppView::Workspace && ui.panels.is_shown(id, has_schematic),
                placement: state.placement.slug().to_owned(),
                collapsed: state.collapsed,
            };
            (panel_slug(id).to_owned(), entry)
        })
        .collect()
}

fn optional_bool(params: &Value, key: &str) -> Result<Option<bool>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("`{key}` for `set_panel` must be a boolean")),
    }
}

/// Apply `set_panel {panel, open?, placement?, collapsed?}`. Nothing changes
/// unless every parameter is valid.
pub(crate) fn set_panel(ui: &mut FerroSchemUi, params: &Value) -> Result<(), String> {
    let name = params
        .get("panel")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing string `panel` for `set_panel`".to_owned())?;
    let id = PanelId::ALL
        .into_iter()
        .find(|&id| panel_slug(id) == name)
        .ok_or_else(|| format!("unknown panel `{name}`"))?;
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
            Some(parsed)
        }
    };
    let open = optional_bool(params, "open")?;
    let collapsed = optional_bool(params, "collapsed")?;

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
pub(crate) fn set_open(ui: &mut FerroSchemUi, id: PanelId, open: bool) {
    let has_schematic = ui.session.document.as_schematic().is_some();
    if !open {
        ui.set_panel_open(id, false);
    } else if !ui.panels.is_shown(id, has_schematic) {
        if id == PanelId::Netlist && has_schematic {
            ui.open_netlist_preview(ui.netlist_preview.format);
        } else {
            ui.open_panel(id);
        }
    }
}
