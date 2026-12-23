// SPDX-License-Identifier: GPL-3.0-or-later
//! Cells of PDK libraries for the layout editor in the browser, through the Local Bridge
//! (`ferroschem-cli sim-bridge`). Files that the user picked are read in the page itself.

use ferroschem_ui_egui::{CELLS_NEED_BRIDGE, CellRead, FerroSchemUi};

use super::{WebSimAction, WebSimHost};

/// Cells the bridge was asked for.
#[derive(Debug)]
pub(super) struct WaitingCells {
    id: u64,
    tab_id: u64,
    read: CellRead,
}

impl WebSimHost {
    /// Answer from what the page has, or ask the bridge, or say at once that it is missing.
    pub fn dispatch_cells(&mut self, ui: &mut FerroSchemUi, tab_id: u64, read: CellRead) {
        let request_json = match read.answer_or_ask() {
            Err(request) => request,
            Ok(answer) => {
                if let Some(answer) = answer {
                    ui.deliver_cells(tab_id, answer);
                }
                return;
            }
        };
        match self.bridge_ready(ui) {
            Ok((bridge_url, token)) => {
                self.next_cells = self.next_cells.wrapping_add(1);
                let id = self.next_cells;
                self.waiting_cells.push(WaitingCells { id, tab_id, read });
                self.emit_action(WebSimAction::ReadCells {
                    id,
                    request_json,
                    bridge_url,
                    token,
                });
            }
            Err(_) => {
                if let Some(answer) = read.answered(Err(CELLS_NEED_BRIDGE.to_owned())) {
                    ui.deliver_cells(tab_id, answer);
                }
            }
        }
    }

    /// Hand the bridge's answer to the layout that asked. Returns whether one did.
    pub(super) fn deliver_cells(
        &mut self,
        ui: &mut FerroSchemUi,
        id: u64,
        answer: &Result<String, String>,
    ) -> bool {
        let Some(at) = self.waiting_cells.iter().position(|w| w.id == id) else {
            return false;
        };
        let WaitingCells { tab_id, read, .. } = self.waiting_cells.remove(at);
        let answer = read.answered(answer.as_deref().map_err(Clone::clone));
        if let Some(answer) = answer {
            ui.deliver_cells(tab_id, answer);
        }
        true
    }
}
