// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL blocks in a `sim` run: build the blocks `sim.prepare` lists with the
//! installed digital simulators and put them into the deck.

use std::sync::atomic::AtomicBool;

use ferroschem_engine::build_cosim_deck;
use ferroschem_hdl::CosimJob;
use ferroschem_hdl::native::native_backends;
use ferroschem_sim::CosimRun;
use serde_json::Value;

/// The deck to run and its co-simulation settings. A deck with no blocks comes back as it is.
pub(crate) fn finish_blocks(prepared: &Value, deck: &str) -> Result<(String, CosimRun), String> {
    let Some(cosim) = prepared.get("cosim").filter(|v| !v.is_null()) else {
        return Ok((deck.to_owned(), CosimRun::default()));
    };
    let jobs: Vec<CosimJob> = serde_json::from_value(cosim["jobs"].clone())
        .map_err(|e| format!("cannot read the digital blocks to build: {e}"))?;
    let nodes: Vec<String> = serde_json::from_value(cosim["digital_nodes"].clone())
        .map_err(|e| format!("cannot read the digital nodes: {e}"))?;
    if jobs.is_empty() {
        return Ok((deck.to_owned(), CosimRun::default()));
    }
    let (finished, run, libraries) = build_cosim_deck(
        &native_backends(),
        deck,
        &jobs,
        &nodes,
        &AtomicBool::new(false),
    )
    .map_err(|e| e.to_string())?;
    for lib in &libraries {
        eprintln!(
            "digital block {} built with {}{}",
            lib.module,
            lib.simulator.id(),
            if lib.cache_hit { " (cached)" } else { "" }
        );
    }
    Ok((finished, run))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_deck_without_blocks_is_left_alone() -> Result<(), String> {
        let (deck, run) = finish_blocks(&json!({ "cosim": null }), "* d\n.end\n")?;
        assert_eq!(deck, "* d\n.end\n");
        assert!(run.is_empty());
        let bad = finish_blocks(&json!({ "cosim": { "jobs": 3 } }), "* d\n");
        assert!(bad.is_err());
        Ok(())
    }
}
