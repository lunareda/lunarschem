// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL in the browser, through the Local Bridge (`ferroschem-cli sim-bridge`).
//!
//! The browser has no compilers, so checks, digital runs and the blocks of a mixed run are
//! sent to the bridge on the user's own machine, which runs Icarus Verilog, Verilator or GHDL
//! there and sends back the output. Without a bridge the Digital panel says how to start one.

use ferroschem_engine::base64;
use ferroschem_hdl::{HdlOutput, HdlRequest};
use ferroschem_ui_egui::digital::actions::RUNS_NEED_HOST;
use ferroschem_ui_egui::{FerroSchemUi, WebSimBackendMode};

use super::{
    DEFAULT_SIM_BRIDGE_URL, MAX_WEB_RAW_BYTES, WebSimAction, WebSimHost, validate_sim_bridge_url,
};

/// What a run with Verilog or VHDL blocks says when the in-browser ngspice is chosen.
pub const BLOCKS_NEED_BRIDGE: &str = "Verilog and VHDL blocks inside an analog run need the \
     Local Bridge in the browser: start `ferroschem-cli sim-bridge` and choose Local Bridge in \
     the simulation settings";

/// A run's id and the tab its result goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunIds {
    pub run_id: u64,
    pub tab_id: u64,
}

impl WebSimHost {
    /// The bridge's address and token when the Local Bridge is chosen and set up, or what is
    /// missing.
    ///
    /// # Errors
    /// Another backend is chosen, the address is not allowed, or there is no token.
    pub fn bridge_ready(&self, ui: &FerroSchemUi) -> Result<(String, String), String> {
        let Some(cfg) = ui.web_sim.as_ref() else {
            return Err(RUNS_NEED_HOST.to_owned());
        };
        if cfg.mode != WebSimBackendMode::LocalBridge {
            return Err(RUNS_NEED_HOST.to_owned());
        }
        let url = validate_sim_bridge_url(if cfg.bridge_url.trim().is_empty() {
            DEFAULT_SIM_BRIDGE_URL
        } else {
            &cfg.bridge_url
        })?;
        let token = cfg.bridge_token.trim();
        if token.is_empty() {
            return Err(
                "Local Bridge requires a Bearer token. Start `ferroschem-cli sim-bridge` \
                 and paste its printed token in the simulation settings"
                    .to_owned(),
            );
        }
        Ok((url, token.to_owned()))
    }

    /// Route [`ferroschem_ui_egui::PlatformRequest::RunHdl`] to the Local Bridge, or answer at
    /// once with what is missing.
    pub fn dispatch_hdl(
        &mut self,
        ui: &mut FerroSchemUi,
        ids: RunIds,
        lint: bool,
        request: &HdlRequest,
    ) {
        let RunIds { run_id, tab_id } = ids;
        let ready = self.bridge_ready(ui).and_then(|(url, token)| {
            serde_json::to_string(request)
                .map(|json| (url, token, json))
                .map_err(|e| format!("could not send the request: {e}"))
        });
        match ready {
            Ok((bridge_url, token, request_json)) => self.emit_action(WebSimAction::RunBridgeHdl {
                run_id,
                tab_id,
                lint,
                request_json,
                bridge_url,
                token,
            }),
            Err(err) => ui.deliver_hdl_result(run_id, tab_id, lint, Err(err)),
        }
    }
}

/// Read the Local Bridge's answer to a check or run: the output, with the waveform decoded
/// from `dump_base64` and capped like a `.raw` file.
///
/// # Errors
/// The answer is not the bridge's output, or its waveform is too large or not base64.
pub fn parse_bridge_hdl_output(body: &str) -> Result<HdlOutput, String> {
    let json: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("invalid sim-bridge answer: {e}"))?;
    let mut output: HdlOutput = serde_json::from_value(json.clone())
        .map_err(|e| format!("invalid sim-bridge answer: {e}"))?;
    if let Some(b64) = json
        .get("dump_base64")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
    {
        if b64.len() > MAX_WEB_RAW_BYTES.saturating_mul(4) / 3 + 16 {
            return Err("sim-bridge waveform exceeds the 64 MiB limit".to_owned());
        }
        output.dump_bytes =
            base64::decode(b64).map_err(|e| format!("invalid sim-bridge waveform: {e}"))?;
    }
    Ok(output)
}
