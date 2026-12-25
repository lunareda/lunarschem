// SPDX-License-Identifier: GPL-3.0-or-later
//! The Mac system menu bar. The menus come from
//! [`FerroSchemUi::native_menus`], built from the same tool table as the
//! toolbar card, and a chosen item goes back through
//! [`FerroSchemUi::run_native_command`]. Keys stay with egui, so the items
//! carry no key equivalents and a shortcut is never handled twice. Only Quit has
//! one: Cmd+Q has to work in every window.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui;
use ferroschem_ui_egui::{FerroSchemUi, NativeItem, NativeMenu};
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

/// Item ids per menu: when they change (a symbol has no Simulate menu), the
/// menus are built again; otherwise only labels and states are updated.
type Shape = Vec<(&'static str, Vec<Option<String>>)>;

/// Quit goes through the app, which asks about unsaved work first. The system's own Quit item ends
/// it at once.
const QUIT: &str = "app.quit";

enum Row {
    Plain(MenuItem),
    Check(CheckMenuItem),
}

pub struct MacMenuBar {
    menu: Menu,
    submenus: Vec<Submenu>,
    rows: HashMap<String, Row>,
    shape: Shape,
    shown: Vec<NativeMenu>,
    events: Receiver<String>,
}

fn shape_of(menus: &[NativeMenu]) -> Shape {
    menus
        .iter()
        .map(|menu| {
            let ids = menu
                .items
                .iter()
                .map(|item| match item {
                    NativeItem::Command(c) => Some(c.id.clone()),
                    NativeItem::Separator => None,
                })
                .collect();
            (menu.title, ids)
        })
        .collect()
}

fn app_menu() -> Result<Submenu, muda::Error> {
    let quit_key = Accelerator::new(Some(Modifiers::META), Code::KeyQ);
    let app = Submenu::new("FerroSchem", true);
    app.append_items(&[
        &PredefinedMenuItem::about(Some("About FerroSchem"), None),
        // Run like the system menu's other commands (`run_native_command`).
        &MenuItem::with_id("app.update.check", "Check for Updates...", true, None),
        &PredefinedMenuItem::separator(),
        // Cmd+, stays with egui so the shortcut is never handled twice.
        &MenuItem::with_id("ui.preferences", "Settings...", true, None),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::services(None),
        &PredefinedMenuItem::separator(),
        &PredefinedMenuItem::hide(None),
        &PredefinedMenuItem::hide_others(None),
        &PredefinedMenuItem::show_all(None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(QUIT, "Quit FerroSchem", true, Some(quit_key)),
    ])?;
    Ok(app)
}

impl MacMenuBar {
    /// Put the menus in the system menu bar. Call once the app is running.
    pub fn install(ui: &mut FerroSchemUi, ctx: &egui::Context) -> Result<Self, muda::Error> {
        let menu = Menu::new();
        menu.append(&app_menu()?)?;
        let (tx, rx) = channel();
        let wake = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = tx.send(event.id.0);
            wake.request_repaint();
        }));
        let mut bar = Self {
            menu,
            submenus: Vec::new(),
            rows: HashMap::new(),
            shape: Vec::new(),
            shown: Vec::new(),
            events: rx,
        };
        bar.rebuild(ui.native_menus())?;
        bar.menu.init_for_nsapp();
        ui.set_native_menu_bar(true);
        Ok(bar)
    }

    fn rebuild(&mut self, menus: Vec<NativeMenu>) -> Result<(), muda::Error> {
        for old in self.submenus.drain(..) {
            self.menu.remove(&old)?;
        }
        self.rows.clear();
        for native in &menus {
            let submenu = Submenu::new(native.title, true);
            for item in &native.items {
                match item {
                    NativeItem::Separator => submenu.append(&PredefinedMenuItem::separator())?,
                    NativeItem::Command(c) => {
                        if let Some(checked) = c.checked {
                            let row = CheckMenuItem::with_id(
                                c.id.as_str(),
                                &c.label,
                                c.enabled,
                                checked,
                                None,
                            );
                            submenu.append(&row)?;
                            self.rows.insert(c.id.clone(), Row::Check(row));
                        } else {
                            let row = MenuItem::with_id(c.id.as_str(), &c.label, c.enabled, None);
                            submenu.append(&row)?;
                            self.rows.insert(c.id.clone(), Row::Plain(row));
                        }
                    }
                }
            }
            self.menu.append(&submenu)?;
            self.submenus.push(submenu);
        }
        self.shape = shape_of(&menus);
        self.shown = menus;
        Ok(())
    }

    /// Hand chosen items to the app and keep labels, enabled and checked
    /// states in step. Call every frame, before the app draws. Returns whether
    /// Quit was chosen.
    pub fn sync(&mut self, ui: &mut FerroSchemUi) -> bool {
        let mut quit = false;
        while let Ok(id) = self.events.try_recv() {
            if id == QUIT {
                quit = true;
            } else {
                ui.run_native_command(&id);
            }
        }
        self.show(ui);
        quit
    }

    fn show(&mut self, ui: &FerroSchemUi) {
        let menus = ui.native_menus();
        if menus == self.shown {
            return;
        }
        if shape_of(&menus) != self.shape {
            if let Err(err) = self.rebuild(menus) {
                eprintln!("menu bar: {err}");
            }
            return;
        }
        for (new, old) in menus.iter().zip(&self.shown) {
            for (item, before) in new.items.iter().zip(&old.items) {
                let (NativeItem::Command(c), NativeItem::Command(b)) = (item, before) else {
                    continue;
                };
                if c == b {
                    continue;
                }
                match self.rows.get(&c.id) {
                    Some(Row::Plain(row)) => {
                        row.set_text(&c.label);
                        row.set_enabled(c.enabled);
                    }
                    Some(Row::Check(row)) => {
                        row.set_text(&c.label);
                        row.set_enabled(c.enabled);
                        row.set_checked(c.checked.unwrap_or(false));
                    }
                    None => {}
                }
            }
        }
        self.shown = menus;
    }
}
