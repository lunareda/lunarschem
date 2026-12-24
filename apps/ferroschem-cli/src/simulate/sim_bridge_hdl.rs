// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL on `ferroschem-cli sim-bridge`, so the browser can check and run them
//! and run designs that hold blocks.
//!
//! - `POST /v1/hdl/lint` and `POST /v1/hdl/run` take `{ "request": HdlRequest }` and answer
//!   with the run's output, the waveform as `dump_base64`.
//! - `POST /v1/sim/run` takes an optional `cosim` (`{ "jobs": [...], "digital_nodes": [...] }`);
//!   the bridge builds the blocks with the simulators on this machine, puts them into the deck
//!   and returns the digital waveform as `digital_vcd_base64` beside the `.raw` file.
//!
//! The files come as text with project-relative paths and are staged in a fresh run folder,
//! so nothing outside it is read. Code that runs commands is refused unless the bridge was
//! started with `--trust-hdl` (decision 6), and every run keeps the bridge's time limit.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use ferroschem_engine::base64;
use ferroschem_hdl::{
    CosimJob, HdlBackend, HdlError, HdlRequest, MAX_RUN_FILES, Simulator, backend_for,
    cosim_candidates,
};
use ferroschem_sim::SimRequest;
use serde_json::{Value, json};

/// Largest HDL request body the bridge reads; the browser sends sources as text.
pub(crate) const MAX_HDL_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Most blocks one mixed run may ask the bridge to build.
const MAX_BLOCKS: usize = 64;
/// Most digital nodes one mixed run may capture.
const MAX_DIGITAL_NODES: usize = 4096;

/// An HTTP status, its reason and the JSON body.
pub(crate) type Reply = (u16, &'static str, Value);

fn bad(message: impl Into<String>) -> Reply {
    (400, "Bad Request", json!({ "error": message.into() }))
}

/// The simulators the bridge found and how it may use them.
#[derive(Debug, Clone)]
pub(crate) struct HdlBridge {
    pub(crate) backends: Vec<Arc<dyn HdlBackend>>,
    /// Allow code that runs commands (`--trust-hdl`).
    pub(crate) trust_hdl: bool,
    /// The bridge's own time limit; no run asks for more.
    pub(crate) timeout_ms: u64,
}

impl HdlBridge {
    /// What each simulator can do here, for `GET /health`.
    pub(crate) fn health(&self) -> Value {
        let mut out = serde_json::Map::new();
        for sim in [Simulator::Icarus, Simulator::Verilator, Simulator::Ghdl] {
            let Some(backend) = backend_for(&self.backends, sim) else {
                continue;
            };
            let entry = match backend.version() {
                Ok(version) => json!({
                    "version": version,
                    "blocks": backend.cosim_support().map_err(|e| e.to_string()),
                }),
                Err(err) => json!({ "error": err.to_string() }),
            };
            out.insert(sim.id().to_owned(), entry);
        }
        json!({ "simulators": out, "trusted": self.trust_hdl })
    }

    /// Hold `request` to the bridge's rules: no trusted code unless allowed, the bridge's
    /// time limit, and the request's own checks.
    fn admit(&self, request: &mut HdlRequest) -> Result<(), HdlError> {
        if request.trusted && !self.trust_hdl {
            return Err(HdlError::Invalid(
                "code that runs commands is refused here; start the bridge with --trust-hdl \
                 to allow it for a project you trust"
                    .into(),
            ));
        }
        let limit = self.timeout_ms.max(100);
        if request.timeout_ms == 0 || request.timeout_ms > limit {
            request.timeout_ms = limit;
        }
        request.validate()
    }

    /// `POST /v1/hdl/lint` (`lint`) or `POST /v1/hdl/run`.
    pub(crate) fn handle(&self, body: &[u8], lint: bool) -> Reply {
        let parsed: Value = match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return bad(format!("invalid JSON request body: {e}")),
        };
        let Some(raw) = parsed.get("request") else {
            return bad("missing field `request`");
        };
        let mut request: HdlRequest = match serde_json::from_value(raw.clone()) {
            Ok(r) => r,
            Err(e) => return bad(format!("invalid `request`: {e}")),
        };
        if let Err(err) = self.admit(&mut request) {
            return error_reply(&err);
        }
        let Some(backend) = backend_for(&self.backends, request.simulator) else {
            return (
                503,
                "Service Unavailable",
                json!({ "error": format!("{} is not set up on this bridge", request.simulator.id()) }),
            );
        };
        let cancel = AtomicBool::new(false);
        let result = if lint {
            backend.lint(&request, &cancel)
        } else {
            backend.run(&request, &cancel)
        };
        match result {
            Ok(output) => {
                let mut body = serde_json::to_value(&output).unwrap_or_else(|_| json!({}));
                if let Some(map) = body.as_object_mut() {
                    map.insert(
                        "dump_base64".into(),
                        json!(base64::encode(&output.dump_bytes)),
                    );
                }
                (200, "OK", body)
            }
            Err(err) => error_reply(&err),
        }
    }

    /// Build the blocks named in `cosim` for `req`, put them into its deck and allow only
    /// them. Returns a line per block for the run log.
    pub(crate) fn build_blocks(
        &self,
        req: &mut SimRequest,
        cosim: &Value,
    ) -> Result<String, Reply> {
        // The blocks of a mixed run, as `sim.prepare` reports them.
        let field = |key: &str| cosim.get(key).cloned().unwrap_or_else(|| json!([]));
        let mut jobs: Vec<CosimJob> = serde_json::from_value(field("jobs"))
            .map_err(|e| bad(format!("invalid `cosim.jobs`: {e}")))?;
        let digital_nodes: Vec<String> = serde_json::from_value(field("digital_nodes"))
            .map_err(|e| bad(format!("invalid `cosim.digital_nodes`: {e}")))?;
        if jobs.is_empty() {
            return Ok(String::new());
        }
        if jobs.len() > MAX_BLOCKS || digital_nodes.len() > MAX_DIGITAL_NODES {
            return Err((
                413,
                "Payload Too Large",
                json!({ "error": format!(
                    "at most {MAX_BLOCKS} blocks and {MAX_DIGITAL_NODES} digital nodes per run"
                ) }),
            ));
        }
        for job in &mut jobs {
            if job.request.files.len() > MAX_RUN_FILES {
                return Err(bad(format!("block {} stages too many files", job.module)));
            }
            // Each block is built by the first simulator that can; check the files against
            // the first one tried, since validate() needs a simulator for its language rule.
            if let Some(first) = cosim_candidates(job.language, job.request.simulator).first() {
                job.request.simulator = *first;
            }
            job.request.top = Some(job.module.clone());
            self.admit(&mut job.request).map_err(|e| error_reply(&e))?;
        }
        let (deck, run, libraries) = ferroschem_engine::build_cosim_deck(
            &self.backends,
            &req.deck,
            &jobs,
            &digital_nodes,
            &AtomicBool::new(false),
        )
        .map_err(|e| {
            (
                422,
                "Unprocessable Entity",
                json!({ "error": e.to_string() }),
            )
        })?;
        req.deck = deck;
        req.cosim = run;
        Ok(libraries
            .iter()
            .map(|lib| {
                format!(
                    "Digital block {} built with {}{}\n",
                    lib.module,
                    lib.simulator.id(),
                    if lib.cache_hit { " (cached)" } else { "" }
                )
            })
            .collect())
    }
}

fn error_reply(err: &HdlError) -> Reply {
    match err {
        HdlError::TooLarge(_) => (
            413,
            "Payload Too Large",
            json!({ "error": err.to_string() }),
        ),
        HdlError::Run(_) => (
            503,
            "Service Unavailable",
            json!({ "error": err.to_string() }),
        ),
        HdlError::NotSupported(_) => (
            422,
            "Unprocessable Entity",
            json!({ "error": err.to_string() }),
        ),
        HdlError::Parse { .. } | HdlError::Invalid(_) => bad(err.to_string()),
    }
}

#[cfg(test)]
mod tests;
