// SPDX-License-Identifier: GPL-3.0-or-later
//! Floating `Search commands [S]` command palette backed by `Session::execute("cmd.list", ...)`.

use egui::{Align, Id, Layout, Rect};
use serde::Deserialize;
use serde_json::Value;

use crate::app::host_keys::shown;
use crate::app::types::AppView;
use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::components::overlay::Overlay;
use crate::components::search_box::SearchBox;
use crate::components::select_list::{ListRow, SelectList};
use crate::components::status::empty_state;
use crate::shell::native_menu::MAKE_SYMBOL_ID;
use crate::shell::ribbon::menu_title;
use crate::shell::tool_actions;
use crate::shell::tools::{TOOLS, tool};
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;

/// How many commands the palette remembers for an empty search.
const MAX_RECENT: usize = 5;
/// Tallest the result list grows before it scrolls.
const PALETTE_LIST_HEIGHT: f32 = 280.0;

#[derive(Debug, Clone, Deserialize)]
struct PaletteEntry {
    id: String,
    label: String,
    category: String,
    enabled: bool,
    /// Why a toolbar tool is greyed, where it says.
    #[serde(skip)]
    reason: Option<&'static str>,
}

/// Engine commands a person can run from the palette with no more input.
/// The rest of `cmd.list` serves scripts and agents: they need parameters or
/// only return data, so the palette leaves them out.
const ENGINE_COMMANDS: &[&str] = &[
    "sel.all",
    "sel.clear",
    "doc.new",
    "doc.replace",
    "netlist.spice",
    "netlist.verilog",
    "netlist.vhdl",
    "script.eval",
    "sim.clear",
];

/// Opens the assistant. Listed only while AI features are on.
pub(crate) const ASSISTANT_ID: &str = "ai.assistant";
/// Opens the assistant on its list of saved chats.
pub(crate) const CHAT_HISTORY_ID: &str = "ai.chat.history";

#[derive(Debug, Clone, Deserialize)]
struct CmdListPayload {
    commands: Vec<PaletteEntry>,
}

/// What else a command is searched by: what its panel or dialog holds that its label leaves out.
fn search_terms(id: &str) -> &'static str {
    match id {
        "sim.setup" => "corners pvt simulator ngspice options output",
        "sim.directive" => "transient ac dc sweep operating point noise .tran .op .meas",
        "sim.run" => "simulate",
        "inspect.layout_checks" => "magic klayout netgen extraction pex",
        NEW_LAYOUT_ID | OPEN_LAYOUT_ID => "gds draw lunarlayout",
        OPEN_WAVEFORMS_ID => "raw vcd plot",
        MAKE_SYMBOL_ID => "hdl vhdl block convert digital",
        "inspect.erc" => "electrical rule check",
        DOCS_ID => "docs help manual guide",
        _ => "",
    }
}

/// Show the `Search commands [S]` modal palette when `ui_state.command_palette_open` is `true`.
pub fn show_command_palette(
    ui_state: &mut LunarSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.command_palette_open {
        return;
    }

    let entries = query_commands(ui_state);
    let query = ui_state.command_palette_query.trim().to_ascii_lowercase();
    let filtered: Vec<PaletteEntry> = entries
        .into_iter()
        .filter(|e| ui_state.offers_command(&e.id))
        .filter(|e| {
            query.is_empty()
                || e.id.to_ascii_lowercase().contains(&query)
                || e.label.to_ascii_lowercase().contains(&query)
                || e.category.to_ascii_lowercase().contains(&query)
                || search_terms(&e.id).contains(&query)
        })
        .collect();
    let filtered = order_entries(filtered, &ui_state.command_palette_recent, query.is_empty());

    let width = (canvas_rect.width() * 0.48).clamp(320.0, 520.0);
    let mut run_id: Option<String> = None;
    let mut close = false;

    let overlay = Overlay::top_centre(Id::new("command_palette_modal"), canvas_rect, 58.0, width)
        .backdrop(true)
        .show(ctx, theme, |ui| {
            ui.set_width(width);
            let mut keyboard_run = None;
            ui.horizontal(|ui| {
                let search = SearchBox::new(&mut ui_state.command_palette_query)
                    .hint("Search commands...")
                    .width(width - 40.0)
                    .focus_pending(&mut ui_state.command_palette_focus_pending)
                    .keep_text_on_escape()
                    .show(ui, theme);
                if search.changed {
                    ui_state.command_palette_selected = None;
                }
                layout.register_rect("palette.input", search.rect);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, IconId::Close, "Close [Esc]", theme.text_muted, true)
                        .clicked()
                    {
                        close = true;
                    }
                    layout.register("palette.close");
                });
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("command_palette_scroll")
                .max_height(PALETTE_LIST_HEIGHT)
                // The overlay's area remembers last frame's size: without this a
                // short result list keeps the palette short once the search clears.
                .min_scrolled_height(PALETTE_LIST_HEIGHT)
                .show(ui, |ui| {
                    if filtered.is_empty() {
                        empty_state(ui, "No matching commands", "Try another word.", theme);
                        return;
                    }
                    let tools: Vec<(Option<IconId>, String)> = filtered
                        .iter()
                        .map(|(e, _)| icon_and_shortcut(&e.id))
                        .map(|(icon, keys)| (icon, shown(keys)))
                        .collect();
                    let rows: Vec<ListRow<'_>> = filtered
                        .iter()
                        .zip(&tools)
                        .map(|((e, section), (icon, shortcut))| {
                            let mut row = ListRow::new(&e.label)
                                .icon(*icon)
                                .section(section)
                                .enabled(e.enabled);
                            if !shortcut.is_empty() {
                                row = row.trailing(shortcut);
                            }
                            row
                        })
                        .collect();
                    let list = SelectList::new(ui_state.command_palette_selected)
                        .keyboard(true)
                        .activate_on_click()
                        .show(ui, theme, &rows, |_, _| {});
                    if let Some(index) = list.selected {
                        ui_state.command_palette_selected = Some(index);
                    }
                    keyboard_run = list
                        .activated
                        .and_then(|i| filtered.get(i))
                        .map(|(e, _)| e.id.clone());
                    for ((entry, _), response) in filtered.iter().zip(list.rows) {
                        response
                            .on_hover_text(&entry.id)
                            .on_disabled_hover_text(format!(
                                "{}: {}",
                                entry.reason.unwrap_or_else(|| disabled_reason(&entry.id)),
                                entry.id
                            ));
                        layout.register(format!("palette.item.{}", entry.id));
                    }
                });
            if keyboard_run.is_some() {
                run_id = keyboard_run;
            }
        });

    if let Some(id) = run_id {
        // From Home it works on the workspace, which comes back into view.
        if id != DOCS_ID {
            ui_state.view = crate::app::AppView::Workspace;
        }
        remember_recent(&mut ui_state.command_palette_recent, &id);
        match tool(&id) {
            Some(found) => {
                // Panels and simulation work from a panel tab; the rest acts on
                // the document, so show it first.
                if !(id.starts_with("panel.") || id.starts_with("sim.")) {
                    ui_state.show_document_view();
                }
                tool_actions::run(ui_state, ctx, found);
            }
            None => ui_state.execute_palette_command(&id),
        }
        ui_state.command_palette_open = false;
        ui_state.command_palette_query.clear();
        ui_state.command_palette_selected = None;
    } else if close || overlay.clicked_outside {
        ui_state.command_palette_open = false;
        ui_state.command_palette_query.clear();
        ui_state.command_palette_selected = None;
    }
}

/// Run here at once: through the engine it would wait for the next frame.
pub(crate) const RESET_LAYOUT_ID: &str = "ui.layout.reset";
/// Files that open in a tab of their own, as in the File menu.
pub(crate) const NEW_LAYOUT_ID: &str = "file.new_layout";
pub(crate) const NEW_VERILOG_ID: &str = "file.new_verilog";
pub(crate) const OPEN_LAYOUT_ID: &str = "file.open_layout";
pub(crate) const OPEN_WAVEFORMS_ID: &str = "file.open_waveforms";
/// In a browser only: a file of the document in front.
pub(crate) const DOWNLOAD_COPY_ID: &str = "file.download_copy";
/// Opens Preferences. The app's own command, not the engine's.
pub(crate) const PREFERENCES_ID: &str = "ui.preferences";
/// Opens the Keyboard Shortcuts overlay.
pub(crate) const SHORTCUTS_ID: &str = "ui.shortcuts";
/// Opens the documentation in the browser.
pub(crate) const DOCS_ID: &str = "ui.docs";

fn query_commands(ui_state: &mut LunarSchemUi) -> Vec<PaletteEntry> {
    let schematic = ui_state.session.document.as_schematic().is_some();
    // Every toolbar tool, as the menus show it.
    let tools: Vec<PaletteEntry> = TOOLS
        .iter()
        .filter(|t| t.applies(schematic))
        .map(|t| {
            let state = tool_actions::enabled(ui_state, t);
            PaletteEntry {
                id: t.id.to_owned(),
                label: tool_actions::label(ui_state, t).into_owned(),
                category: menu_title(t.menu, schematic).to_ascii_lowercase(),
                enabled: state.is_ok(),
                reason: state.err(),
            }
        })
        .collect();
    let engine = ui_state
        .session
        .execute("cmd.list", &Value::Null)
        .ok()
        .and_then(|val| serde_json::from_value::<CmdListPayload>(val).ok())
        .map(|p| p.commands)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| ENGINE_COMMANDS.contains(&e.id.as_str()));
    let ws_open = ui_state.workspace_ui.root.is_some();
    let app = [
        (NEW_VERILOG_ID, "New Verilog File", "file", true),
        (
            MAKE_SYMBOL_ID,
            "Make Symbol from Verilog Module",
            "digital",
            ui_state.front_module_source().is_some(),
        ),
        (NEW_LAYOUT_ID, "New Layout", "file", true),
        (OPEN_LAYOUT_ID, "Open Layout...", "file", true),
        (OPEN_WAVEFORMS_ID, "Open Waveforms...", "file", true),
        (PREFERENCES_ID, "Preferences", "view", true),
        (SHORTCUTS_ID, "Keyboard Shortcuts", "view", true),
        (DOCS_ID, "Documentation", "view", true),
        (RESET_LAYOUT_ID, "Reset Layout", "view", true),
        (ASSISTANT_ID, "Open Assistant", "ai", true),
        (CHAT_HISTORY_ID, "Saved AI Chats", "ai", true),
        (
            "workspace.quick_open",
            "Quick Open File in Workspace",
            "workspace",
            ws_open,
        ),
        ("workspace.open", "Open Workspace...", "workspace", true),
        ("workspace.new", "New Workspace...", "workspace", true),
        (
            "workspace.add_folder",
            "Add Folder to Workspace...",
            "workspace",
            ws_open,
        ),
        (
            "workspace.search_files",
            "Search in Workspace Files",
            "workspace",
            ws_open,
        ),
        ("workspace.check", "Check Workspace", "workspace", ws_open),
        (
            "workspace.clean",
            "Clean Workspace Output",
            "workspace",
            ws_open,
        ),
        (
            "workspace.lock",
            "Update Workspace Lock File",
            "workspace",
            ws_open,
        ),
        ("workspace.close", "Close Workspace", "workspace", ws_open),
    ]
    .into_iter()
    .chain(ui_state.offers_download().then_some((
        DOWNLOAD_COPY_ID,
        "Download a Copy",
        "file",
        ui_state.view == AppView::Workspace,
    )))
    .map(|(id, label, category, enabled)| PaletteEntry {
        id: id.to_owned(),
        label: label.to_owned(),
        category: category.to_owned(),
        enabled,
        reason: None,
    });
    tools.into_iter().chain(engine).chain(app).collect()
}

/// Group by category, with this session's recent commands first when the
/// search is empty. Each entry comes with the group label drawn above it.
fn order_entries(
    entries: Vec<PaletteEntry>,
    recent: &[String],
    show_recent: bool,
) -> Vec<(PaletteEntry, String)> {
    let mut first = Vec::new();
    let mut rest = Vec::new();
    for entry in entries {
        match recent.iter().position(|id| *id == entry.id) {
            Some(rank) if show_recent => first.push((rank, entry)),
            _ => rest.push(entry),
        }
    }
    first.sort_by_key(|(rank, _)| *rank);
    rest.sort_by(|a, b| a.category.cmp(&b.category));
    first
        .into_iter()
        .map(|(_, e)| (e, "Recent".to_owned()))
        .chain(rest.into_iter().map(|e| {
            let section = category_label(&e.category);
            (e, section)
        }))
        .collect()
}

fn category_label(category: &str) -> String {
    let mut chars = category.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => "Other".to_owned(),
    }
}

/// Put `id` first in the session's recent list.
pub(crate) fn remember_recent(recent: &mut Vec<String>, id: &str) {
    recent.retain(|r| r != id);
    recent.insert(0, id.to_owned());
    recent.truncate(MAX_RECENT);
}

/// The toolbar icon and shortcut for an engine command, where it has them.
/// Commands without a toolbar entry are shown without an icon.
fn icon_and_shortcut(id: &str) -> (Option<IconId>, &'static str) {
    let extra = match id {
        "edit.undo" => Some((Some(IconId::Undo), "Ctrl/Cmd+Z")),
        "edit.redo" => Some((Some(IconId::Redo), "Ctrl/Cmd+Shift+Z")),
        "sel.all" => Some((Some(IconId::Select), "Ctrl/Cmd+A")),
        "sel.clear" => Some((None, "")),
        "edit.flip" => Some((Some(IconId::FlipH), "X")),
        "hier.ascend" => Some((Some(IconId::Ascend), "")),
        "doc.find" | "doc.replace" => Some((Some(IconId::Search), "Ctrl/Cmd+F")),
        "netlist.spice" => Some((Some(IconId::Spice), "")),
        "net.highlight.clear" => Some((None, "Shift+K")),
        "erc.run" => Some((Some(IconId::Info), "")),
        "sim.load_raw" | "wave.load" => Some((Some(IconId::Upload), "")),
        "sim.config.get" | "sim.config.set" => Some((Some(IconId::Sliders), "")),
        RESET_LAYOUT_ID => Some((Some(IconId::LayoutGrid), "")),
        PREFERENCES_ID => Some((Some(IconId::Gear), "Ctrl/Cmd+,")),
        SHORTCUTS_ID => Some((Some(IconId::Keyboard), "?")),
        DOCS_ID => Some((Some(IconId::ExternalLink), "")),
        "workspace.quick_open" => Some((Some(IconId::FileText), "Ctrl/Cmd+P")),
        "workspace.open" | "workspace.new" | "workspace.add_folder" => {
            Some((Some(IconId::Folder), ""))
        }
        "workspace.search_files" => Some((Some(IconId::Search), "Ctrl/Cmd+Shift+F")),
        "doc.new" => Some((Some(IconId::FileText), "")),
        DOWNLOAD_COPY_ID => Some((Some(IconId::Download), "")),
        _ => None,
    };
    if let Some(found) = extra {
        return found;
    }
    match tool(id) {
        Some(t) => (t.icon, t.shortcut),
        None => (None, ""),
    }
}

/// Why a greyed command can't run now. The engine only says that it can't.
fn disabled_reason(id: &str) -> &'static str {
    match id {
        "edit.undo" => "Nothing to undo",
        "edit.redo" => "Nothing to redo",
        "hier.ascend" => "Already at the top level",
        "net.highlight.clear" => "No nets are highlighted",
        _ if id.starts_with("edit.") || id.starts_with("sel.") || id.starts_with("sch.") => {
            "Select something first"
        }
        _ if id.starts_with("net.")
            || id.starts_with("erc.")
            || id.starts_with("netlist.")
            || id.starts_with("sim.") =>
        {
            "Needs a schematic"
        }
        _ => "Not available for this document",
    }
}

#[cfg(test)]
mod tests;
