// SPDX-License-Identifier: GPL-3.0-or-later
//! The menus as plain data, for a host that draws them in the system menu
//! bar (the Mac desktop app). Built from the same tool table as the toolbar
//! card's menus, so both always list the same commands. The host shows
//! [`LunarSchemUi::native_menus`] and hands clicks back through
//! [`LunarSchemUi::run_native_command`]; they run on the next frame.

use egui::Context;

use crate::app::LunarSchemUi;
use crate::app::tab_close::TabCloseScope;
use crate::app::types::{AppView, HostRuntimeKind, ToolMenu};
use crate::shell::command_palette::DOWNLOAD_COPY_ID;
use crate::shell::tool_actions::{enabled, label, run, selected, toggles};
use crate::shell::tools::{menu_tools, tool};

/// Makes a symbol of the Verilog or VHDL module in front.
pub(crate) const MAKE_SYMBOL_ID: &str = "digital.make_symbol";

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

fn command(id: &str, label: &str, shortcut: &str, enabled: bool) -> NativeItem {
    NativeItem::Command(NativeCommand {
        id: id.to_owned(),
        label: label.to_owned(),
        shortcut: shortcut.to_owned(),
        enabled,
        checked: None,
    })
}

/// The rows of the File menu, for the system menu bar and for the one in the window.
pub(crate) fn file_items(ui: &LunarSchemUi) -> Vec<NativeItem> {
    let has_doc = ui.view == AppView::Workspace;
    let ws_open = ui.workspace_ui.root.is_some();
    let web = ui.env_status.runtime == HostRuntimeKind::WebWasm;
    let schematic = has_doc && ui.session.document.as_schematic().is_some();
    let module = has_doc && ui.front_module_source().is_some();
    let gap = || NativeItem::Separator;
    let mut items = vec![
        command("file.new", "New Schematic", "Cmd+N", true),
        command("file.new_symbol", "New Symbol", "", true),
    ];
    // On a phone sources are read-only.
    if !ui.panels.phone() {
        items.push(command("file.new_verilog", "New Verilog File", "", true));
    }
    items.extend([
        command("file.new_layout", "New Layout", "", true),
        gap(),
        command("file.open", "Open...", "Cmd+O", true),
        command("file.open_layout", "Open Layout...", "", true),
        command("file.open_waveforms", "Open Waveforms...", "", true),
        command("workspace.quick_open", "Quick Open...", "Cmd+P", ws_open),
        command(
            "workspace.search_files",
            "Find in Files...",
            "Shift+Cmd+F",
            ws_open,
        ),
        gap(),
    ]);
    if !web {
        items.push(command("file.new_workspace", "New Workspace...", "", true));
    }
    items.extend([
        command("file.open_workspace", "Open Workspace...", "", true),
        command(
            "file.add_workspace_folder",
            "Add Folder to Workspace...",
            "",
            ws_open,
        ),
        command("file.close_workspace", "Close Workspace", "", ws_open),
        gap(),
        command("file.save", "Save", "Cmd+S", has_doc),
        command("file.save_as", "Save As...", "Shift+Cmd+S", has_doc),
    ]);
    if ui.offers_download() {
        items.push(command(DOWNLOAD_COPY_ID, "Download a Copy", "", has_doc));
    }
    items.extend([
        gap(),
        if module {
            command(MAKE_SYMBOL_ID, "Make Symbol from Module", "", true)
        } else {
            command(
                "doc.make_symbol",
                "Make Symbol from Schematic",
                "",
                schematic,
            )
        },
        command("doc.export_spice", "Export SPICE...", "", schematic),
        command("doc.export_verilog", "Export Verilog...", "", schematic),
        command("doc.export_vhdl", "Export VHDL...", "", schematic),
        command("doc.export_xschem", "Export for xschem...", "", has_doc),
        gap(),
        command(
            "file.move_to_window",
            "Move Schematic to New Window",
            "",
            has_doc && ui.panels.os_windows(),
        ),
        command("file.close_tab", "Close Tab", "Cmd+W", has_doc),
        command("file.close_all_tabs", "Close All Tabs", "", has_doc),
    ]);
    items
}

fn tool_menu(ui: &LunarSchemUi, menu: ToolMenu, schematic: bool) -> NativeMenu {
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

impl LunarSchemUi {
    /// The menus for the system menu bar: File, then the toolbar card's menus.
    #[must_use]
    pub fn native_menus(&self) -> Vec<NativeMenu> {
        let schematic = self.session.document.as_schematic().is_some();
        let mut menus = vec![NativeMenu {
            title: "File",
            items: file_items(self),
        }];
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
            self.run_menu_command(ctx, &id);
        }
    }

    pub(crate) fn run_menu_command(&mut self, ctx: &Context, id: &str) {
        match id {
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
            "file.new_verilog" => {
                self.new_verilog_file();
            }
            MAKE_SYMBOL_ID => {
                if let Some(tab) = self.front_module_source() {
                    self.make_symbol_of_source(tab);
                }
            }
            "workspace.quick_open" => self.toggle_quick_open(),
            "workspace.search_files" => self.open_workspace_search(),
            "file.move_to_window" => {
                let _ = self.move_tab_to_window(self.active_tab_id());
            }
            "file.close_all_tabs" => {
                self.close_tabs_in_scope(0, TabCloseScope::All);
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
            DOWNLOAD_COPY_ID => self.download_copy(),
            "file.close_tab" => {
                self.close_active_tab();
            }
            "app.update.check" => {
                self.check_for_updates();
            }
            "ui.preferences" => {
                crate::shell::preferences_panel::toggle_preferences(self);
            }
            other => {
                if let Some(found) = tool(other) {
                    run(self, ctx, found);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
