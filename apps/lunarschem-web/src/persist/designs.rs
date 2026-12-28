// SPDX-License-Identifier: GPL-3.0-or-later
//! Designs saved in the browser's storage, where the browser lets no page write a file (ADR 0008).
//!
//! Each is one record, `design:<name>`, with every subcircuit sheet and symbol of its own. Auto-save never
//! writes there: a record holds what the user saved, and only the user deletes it.

use std::collections::{BTreeMap, VecDeque};

use lunarschem_ui_egui::{LunarSchemUi, SheetFile};
use serde::{Deserialize, Serialize};

use crate::storage_schema::{
    MAX_TEXTS_RECORD_BYTES, PersistedSheet, STORAGE_SCHEMA_VERSION, WebStorageBackend,
    WebStorageChannel, decode_record_up_to,
};

/// What the key of every saved design starts with.
pub(crate) const DESIGN_PREFIX: &str = "design:";

pub(crate) fn design_key(name: &str) -> String {
    format!("{DESIGN_PREFIX}{name}")
}

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    schema_version: u32,
    name: String,
    text: String,
    #[serde(default)]
    sheets: Vec<PersistedSheet>,
}

/// A save on its way.
#[derive(Debug)]
struct Save {
    tab_id: u64,
    save_id: u64,
    name: String,
    json: String,
    /// The tab was not saved in the browser before.
    first: bool,
}

/// What [`BrowserDesigns::deliver`] did with a record.
pub(crate) enum Delivered {
    Done,
    /// There is no design of this name, which `Recent` asked for.
    NotStored(String),
}

/// The designs of this page that are in the browser's storage, and what is on its way there.
#[derive(Debug, Default)]
pub(crate) struct BrowserDesigns {
    /// Tabs saved in the browser, by the name of their record.
    tabs: BTreeMap<u64, String>,
    /// Saves that wait to hear whether another design has their name.
    asking: Vec<Save>,
    writing: VecDeque<Save>,
}

impl BrowserDesigns {
    pub(crate) fn holds(&self, tab_id: u64) -> bool {
        self.tabs.contains_key(&tab_id)
    }

    /// `tab_id` was opened from the record `name`.
    pub(crate) fn opened(&mut self, tab_id: u64, name: &str) {
        self.tabs.insert(tab_id, name.to_owned());
    }

    pub(crate) fn forget_closed(&mut self, open: &[u64]) {
        self.tabs.retain(|id, _| open.contains(id));
    }

    /// The record `name` is gone.
    pub(crate) fn deleted(&mut self, name: &str) {
        self.tabs.retain(|_, held| held != name);
    }

    /// Store save `save_id` of `tab_id` under `name`, with `text` as its top sheet. A design of another
    /// tab or an earlier visit is replaced only when the user said so (`replace`).
    pub(crate) fn save(
        &mut self,
        ui: &mut LunarSchemUi,
        (tab_id, save_id): (u64, u64),
        (name, text): (String, String),
        replace: bool,
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) {
        let sheets = ui
            .sheets_of_tab(tab_id)
            .into_iter()
            .map(persisted)
            .collect();
        let record = Record {
            schema_version: STORAGE_SCHEMA_VERSION,
            name: name.clone(),
            text,
            sheets,
        };
        let json = serde_json::to_string(&record).map_err(|e| e.to_string());
        let json = json.and_then(|json| {
            if json.len() > MAX_TEXTS_RECORD_BYTES {
                Err("it is too large".to_owned())
            } else {
                Ok(json)
            }
        });
        let json = match json {
            Ok(json) => json,
            Err(reason) => return refuse(ui, (tab_id, save_id), &name, &reason),
        };
        let own = self.tabs.get(&tab_id);
        let known = own == Some(&name);
        let save = Save {
            tab_id,
            save_id,
            first: own.is_none(),
            name,
            json,
        };
        if known || replace {
            self.write(save, backend, channel);
        } else {
            backend.load_key(design_key(&save.name), channel.clone());
            self.asking.push(save);
        }
    }

    fn write(&mut self, save: Save, backend: &dyn WebStorageBackend, channel: &WebStorageChannel) {
        backend.put_json(design_key(&save.name), save.json.clone(), channel.clone());
        self.writing.push_back(save);
    }

    /// The record `key` was read: for a save that asked whether its name is free, or to open it.
    pub(crate) fn deliver(
        &mut self,
        ui: &mut LunarSchemUi,
        key: &str,
        value: Option<&str>,
        backend: &dyn WebStorageBackend,
        channel: &WebStorageChannel,
    ) -> Delivered {
        let name = key.strip_prefix(DESIGN_PREFIX).unwrap_or(key);
        if let Some(at) = self.asking.iter().position(|save| save.name == name) {
            let save = self.asking.remove(at);
            if value.is_some() {
                ui.ask_to_replace_stored(save.tab_id, save.save_id, name);
            } else {
                self.write(save, backend, channel);
            }
            return Delivered::Done;
        }
        let Some(raw) = value else {
            return Delivered::NotStored(name.to_owned());
        };
        // One that cannot be read stays: a newer version of the app may have written it.
        let read = decode_record_up_to::<Record>(raw, MAX_TEXTS_RECORD_BYTES, |r| r.schema_version);
        let opened = read.and_then(|record| {
            let tab_id = ui.open_document(&record.name, &record.text, Some(record.name.clone()))?;
            let sheets: Vec<SheetFile> = record.sheets.into_iter().map(sheet_file).collect();
            ui.restore_sheets_of_tab(tab_id, &sheets);
            Ok((tab_id, record.name))
        });
        match opened {
            Ok((tab_id, name)) => self.opened(tab_id, &name),
            Err(err) => {
                ui.report_error(format!("\"{name}\" could not be opened: {err}"));
            }
        }
        Delivered::Done
    }

    /// The write of `key` ended, with the reason if it failed. Whether a save was finished by it.
    pub(crate) fn written(
        &mut self,
        ui: &mut LunarSchemUi,
        key: &str,
        failed: Option<&str>,
    ) -> bool {
        let is_it = |save: &Save| design_key(&save.name) == key;
        let Some(save) = self
            .writing
            .iter()
            .position(is_it)
            .and_then(|at| self.writing.remove(at))
        else {
            return false;
        };
        let ids = (save.tab_id, save.save_id);
        if let Some(reason) = failed {
            refuse(ui, ids, &save.name, reason);
            return false;
        }
        self.tabs.insert(save.tab_id, save.name.clone());
        ui.finish_browser_save(ids.0, ids.1, &save.name, save.first)
    }
}

/// The save failed: the tab stays as it is, and the user hears what to do instead.
fn refuse(ui: &mut LunarSchemUi, (tab_id, save_id): (u64, u64), name: &str, reason: &str) {
    ui.abandon_save(tab_id, save_id);
    ui.report_error(format!(
        "\"{name}\" was not saved in this browser: {reason}. File > Download a Copy gives you a file instead."
    ));
}

pub(crate) fn persisted(sheet: SheetFile) -> PersistedSheet {
    PersistedSheet {
        name: sheet.name,
        format: sheet.format,
        text: sheet.text,
    }
}

pub(crate) fn sheet_file(sheet: PersistedSheet) -> SheetFile {
    SheetFile {
        name: sheet.name,
        format: sheet.format,
        text: sheet.text,
    }
}
