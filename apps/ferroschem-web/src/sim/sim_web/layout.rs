// SPDX-License-Identifier: GPL-3.0-or-later
//! DRC, LVS and extraction in the browser, through the Local Bridge (`ferroschem-cli sim-bridge`).
//!
//! The page sends the layout and the schematic's netlist; the bridge runs Magic, KLayout or Netgen
//! on its computer, with that computer's PDK, and sends the report back. What is needed to read the
//! report waits here, so a stopped check is one nobody waits for any more.

use ferroschem_ui_egui::{FerroSchemUi, LayoutTool, PreparedCheck, RemoteRun};
use serde_json::Value;

use super::{RunIds, WebSimAction, WebSimHost};

/// A check under way on the bridge.
#[derive(Debug)]
pub(super) struct WaitingCheck {
    ids: RunIds,
    run: RemoteRun,
}

/// Which layout tools the bridge's computer has, from its `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeLayoutTools {
    pub tools: Vec<(LayoutTool, bool)>,
}

impl BridgeLayoutTools {
    /// Read the `layout` part of the answer; `None` from a bridge that is too old to run checks.
    #[must_use]
    pub fn parse(layout_json: &str) -> Option<Self> {
        let json: Value = serde_json::from_str(layout_json).ok()?;
        let has = |key: &str| json.get(key)?.as_bool();
        Some(Self {
            tools: vec![
                (LayoutTool::Magic, has("magic")?),
                (LayoutTool::Klayout, has("klayout")?),
                (LayoutTool::Netgen, has("netgen")?),
            ],
        })
    }

    /// As the panel takes it, which only asks whether a tool was found.
    pub(super) fn found(&self) -> Vec<(LayoutTool, Option<String>)> {
        self.tools
            .iter()
            .map(|(tool, there)| (*tool, there.then(|| tool.label().to_owned())))
            .collect()
    }
}

impl WebSimHost {
    /// Send a prepared check to the bridge, or answer at once with what is missing.
    pub fn dispatch_layout_check(
        &mut self,
        ui: &mut FerroSchemUi,
        ids: RunIds,
        check: &PreparedCheck,
    ) {
        let Some(mut run) = check.take_remote() else {
            return;
        };
        match self.bridge_ready(ui) {
            Ok((bridge_url, token)) => {
                let request_json = run.take_request();
                self.waiting_check = Some(WaitingCheck { ids, run });
                self.emit_action(WebSimAction::RunBridgeLayout {
                    run_id: ids.run_id,
                    request_json,
                    bridge_url,
                    token,
                });
            }
            Err(e) => ui.deliver_layout_check(ids.run_id, ids.tab_id, run.answered(Err(e))),
        }
    }

    /// Stop a check: the closed connection makes the bridge end the tool.
    pub fn cancel_layout_check(&mut self, run_id: u64) {
        if self
            .waiting_check
            .as_ref()
            .is_some_and(|w| w.ids.run_id == run_id)
        {
            self.waiting_check = None;
        }
        self.emit_action(WebSimAction::CancelLayout { run_id });
    }

    /// Hand an answer to the panel, unless its check was stopped. Returns whether it was.
    pub(super) fn deliver_layout_answer(
        &mut self,
        ui: &mut FerroSchemUi,
        run_id: u64,
        answer: Result<String, String>,
    ) -> bool {
        let Some(WaitingCheck { ids, run }) =
            self.waiting_check.take_if(|w| w.ids.run_id == run_id)
        else {
            return false;
        };
        let done = run.answered(answer.as_deref().map_err(Clone::clone));
        ui.deliver_layout_check(ids.run_id, ids.tab_id, done);
        true
    }
}
