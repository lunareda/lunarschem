// SPDX-License-Identifier: GPL-3.0-or-later
//! The menus as plain data, for a host that draws them in the system menu
//! bar (the Mac desktop app). Built from the same tool table as the toolbar
//! card's menus, so both always list the same commands. The host shows
//! [`FerroSchemUi::native_menus`] and hands clicks back through
//! [`FerroSchemUi::run_native_command`]; they run on the next frame.

use egui::Context;

use crate::app::FerroSchemUi;
use crate::app::types::{AppView, ToolMenu};
use crate::shell::tool_actions::{enabled, label, run, selected, toggles};
use crate::shell::tools::{menu_tools, tool};

/// One menu in the system menu bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeMenu {
    pub title: &'static str,
    pub items: Vec<NativeItem>,
}

/// A menu row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeItem {
    Command(NativeCommand),
    Separator,
}

/// A command row: what to show and the id to hand back when it is chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeCommand {
    pub id: String,
    pub label: String,
    /// The shortcut as the app shows it, for display only: egui handles keys.
    pub shortcut: String,
    pub enabled: bool,
    /// `Some` for a toggle, with its state.
    pub checked: Option<bool>,
}

const FILE_COMMANDS: [(&str, &str); 8] = [
    ("file.new", "New Schematic"),
    ("file.new_symbol", "New Symbol"),
    ("file.new_layout", "New Layout"),
    ("file.open", "Open..."),
    ("file.open_layout", "Open Layout..."),
    ("file.open_waveforms", "Open Waveforms..."),
    ("file.save", "Save"),
    ("file.save_as", "Save As..."),
];

fn command(id: &str, label: &str, shortcut: &str, enabled: bool) -> NativeItem {
    NativeItem::Command(NativeCommand {
        id: id.to_owned(),
        label: label.to_owned(),
        shortcut: shortcut.to_owned(),
        enabled,
        checked: None,
    })
}

fn file_menu(ui: &FerroSchemUi) -> NativeMenu {
    let has_doc = ui.view == AppView::Workspace;
    let ws_open = ui.workspace_ui.root.is_some();
    let mut items: Vec<NativeItem> = FILE_COMMANDS
        .iter()
        .map(|(id, text)| {
            let shortcut = match *id {
                "file.new" => "Cmd+N",
                "file.open" => "Cmd+O",
                "file.save" => "Cmd+S",
                "file.save_as" => "Shift+Cmd+S",
                _ => "",
            };
            let on = !matches!(*id, "file.save" | "file.save_as") || has_doc;
            command(id, text, shortcut, on)
        })
        .collect();
    items.insert(5, NativeItem::Separator);
    items.insert(
        6,
        command("file.new_workspace", "New Workspace...", "", true),
    );
    items.insert(
        7,
        command("file.open_workspace", "Open Workspace...", "", true),
    );
    items.insert(
        8,
        command(
            "file.add_workspace_folder",
            "Add Folder to Workspace...",
            "",
            ws_open,
        ),
    );
    items.insert(
        9,
        command("file.close_workspace", "Close Workspace", "", ws_open),
    );
    items.insert(10, NativeItem::Separator);
    items.push(NativeItem::Separator);
    items.push(command("file.close_tab", "Close Tab", "Cmd+W", true));
    NativeMenu {
        title: "File",
        items,
    }
}

fn tool_menu(ui: &FerroSchemUi, menu: ToolMenu, schematic: bool) -> NativeMenu {
    let title = match menu {
        ToolMenu::Document if schematic => "Schematic",
        ToolMenu::Document => "Symbol",
        ToolMenu::View => "View",
        ToolMenu::Edit => "Edit",
        ToolMenu::Inspect => "Inspect",
        ToolMenu::Simulate => "Simulate",
    };
    let mut items = Vec::new();
    let mut group = None;
    for tool in menu_tools(menu, schematic) {
        if group.is_some_and(|g| g != tool.group) {
            items.push(NativeItem::Separator);
        }
        group = Some(tool.group);
        items.push(NativeItem::Command(NativeCommand {
            id: tool.id.to_owned(),
            label: label(ui, tool).into_owned(),
            shortcut: tool.shortcut.to_owned(),
            enabled: ui.view == AppView::Workspace && enabled(ui, tool).is_ok(),
            checked: toggles(tool).then(|| selected(ui, tool)),
        }));
    }
    NativeMenu { title, items }
}

impl FerroSchemUi {
    /// The menus for the system menu bar: File, then the toolbar card's menus.
    #[must_use]
    pub fn native_menus(&self) -> Vec<NativeMenu> {
        let schematic = self.session.document.as_schematic().is_some();
        let mut menus = vec![file_menu(self)];
        let mut tool_menus = vec![
            ToolMenu::Document,
            ToolMenu::View,
            ToolMenu::Edit,
            ToolMenu::Inspect,
        ];
        if schematic {
            tool_menus.push(ToolMenu::Simulate);
        }
        menus.extend(
            tool_menus
                .into_iter()
                .map(|m| tool_menu(self, m, schematic)),
        );
        menus
    }

    /// Run a command chosen in the system menu bar, on the next frame.
    pub fn run_native_command(&mut self, id: &str) {
        self.native_commands.push(id.to_owned());
    }

    /// The host draws the menus in the system menu bar, so the in-window top
    /// bar leaves out its File menu.
    pub fn set_native_menu_bar(&mut self, on: bool) {
        self.native_menu_bar = on;
    }

    /// Whether the host draws the menus in the system menu bar.
    #[must_use]
    pub const fn native_menu_bar(&self) -> bool {
        self.native_menu_bar
    }

    pub(crate) fn run_native_commands(&mut self, ctx: &Context) {
        for id in std::mem::take(&mut self.native_commands) {
            match id.as_str() {
                "file.new" => {
                    self.open_new_tab();
                    self.view = AppView::Workspace;
                }
                "file.new_symbol" => {
                    let _ = self.open_new_symbol_tab();
                }
                "file.open" => {
                    self.request_open_file();
                }
                "file.new_layout" => self.new_layout(),
                "file.open_layout" => self.request_open_layout(),
                "file.open_waveforms" => self.request_open_waveforms(),
                "file.new_workspace" => {
                    self.open_new_workspace_dialog();
                }
                "file.open_workspace" => {
                    self.request_open_workspace();
                }
                "file.add_workspace_folder" => {
                    self.request_add_workspace_folder();
                }
                "file.close_workspace" => {
                    self.close_window_workspace();
                }
                "file.save" => {
                    self.request_save();
                }
                "file.save_as" => {
                    self.request_save_as();
                }
                "file.close_tab" => {
                    self.close_active_tab();
                }
                "app.update.check" => {
                    self.check_for_updates();
                }
                other => {
                    if let Some(found) = tool(other) {
                        run(self, ctx, found);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
