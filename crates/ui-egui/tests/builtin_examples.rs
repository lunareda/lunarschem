// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration checks for the curated Home Examples gallery.

use ferroschem_engine::Session;
use ferroschem_sim::{NativeNgspiceBackend, SimBackend, SimRequest, parse_raw_bytes};
use ferroschem_toolpaths::{Tool, probe};
use ferroschem_ui_egui::{SampleCategory, SampleDomain, SampleLevel, builtin_samples};
use serde_json::json;
use std::collections::BTreeSet;

type R = Result<(), Box<dyn std::error::Error>>;

fn ngspice_backend() -> Option<NativeNgspiceBackend> {
    let st = probe::status(Tool::Ngspice, false);
    st.found
        .then(|| NativeNgspiceBackend::with_binary(st.resolved.path))
}

#[test]
fn builtin_examples_cover_tiers_and_domains_and_simulate_cleanly() -> R {
    let samples = builtin_samples();
    assert_eq!(samples.len(), 17, "expected 17 curated examples");

    let mut ids = BTreeSet::new();
    let mut levels = BTreeSet::new();
    let mut domains = BTreeSet::new();
    for sample in samples {
        assert!(ids.insert(sample.id), "duplicate sample id {}", sample.id);
        levels.insert(sample.level.label());
        domains.insert(sample.domain.label());
    }
    for lvl in SampleLevel::all() {
        assert!(
            levels.contains(lvl.label()),
            "missing level {}",
            lvl.label()
        );
    }
    for dom in SampleDomain::all() {
        assert!(
            domains.contains(dom.label()),
            "missing domain {}",
            dom.label()
        );
    }

    let backend = ngspice_backend();

    for sample in samples {
        let mut session = Session::new();
        for &(sym_name, sym_text) in sample.symbols {
            session.execute(
                "lib.register_symbol",
                &json!({ "name": sym_name, "text": sym_text }),
            )?;
        }
        session.execute(
            "doc.load",
            &json!({ "name": sample.doc_name, "text": sample.text }),
        )?;

        if sample.category == SampleCategory::Symbol {
            continue;
        }
        if sample.requires_pdk.is_some() {
            // PDK-gated examples require the opt-in pack to resolve PDK symbols.
            assert!(
                !sample.text.trim().is_empty(),
                "{} must carry schematic source",
                sample.id
            );
            continue;
        }

        let net = session.execute("netlist.spice", &json!({}))?;
        let unresolved = net["unresolved_symbols"]
            .as_array()
            .map_or(0, |arr| arr.len());
        assert_eq!(
            unresolved, 0,
            "{} has unresolved symbols: {:?}",
            sample.id, net["unresolved_symbols"]
        );

        let erc = session.execute("erc.run", &json!({}))?;
        let empty = Vec::new();
        let issues = erc["issues"].as_array().unwrap_or(&empty);
        let severe_or_floating: Vec<_> = issues
            .iter()
            .filter(|issue| {
                let sev = issue["severity"].as_str().unwrap_or("");
                let rule = issue["rule"].as_str().unwrap_or("");
                sev == "error"
                    || matches!(
                        rule,
                        "unconnected_pin" | "floating_net" | "unresolved_symbol" | "net_short"
                    )
            })
            .collect();
        assert!(
            severe_or_floating.is_empty(),
            "{} ERC issues: {:?}",
            sample.id,
            severe_or_floating
        );

        let prepared = session.execute("sim.prepare", &json!({}))?;
        let sim_errors: Vec<_> = prepared["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| d["severity"].as_str() == Some("error"))
            .collect();
        assert!(
            sim_errors.is_empty(),
            "{} sim.prepare failed: {:?}",
            sample.id,
            sim_errors
        );
        let deck = prepared["deck"]
            .as_str()
            .ok_or("missing deck string in sim.prepare output")?;

        if let Some(ref sim) = backend {
            let out = sim.run(&SimRequest::new(deck))?;
            assert!(
                out.exit_code == 0,
                "{} ngspice failed (exit {}):\n--- DECK ---\n{}\n--- LOG ---\n{}",
                sample.id,
                out.exit_code,
                deck,
                out.log
            );
            let dataset = parse_raw_bytes(&out.raw_bytes)?;
            assert!(!dataset.plots.is_empty(), "{} produced no plots", sample.id);
            assert!(
                dataset.plots.iter().any(|p| p.point_count() > 0),
                "{} produced empty plots",
                sample.id
            );
        }
    }

    Ok(())
}
