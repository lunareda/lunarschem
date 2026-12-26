// SPDX-License-Identifier: GPL-3.0-or-later
//! `sim --circuit layout|both`: extract the wires of the testbench's cells from their layouts and
//! simulate with them.

use std::path::Path;
use std::sync::Arc;

use lunarschem_engine::{Circuit, Session};
use serde_json::{Map, Value, json};

use super::next_val;
use crate::verify_cmd::{failure, list, text};

/// The flags that choose the circuit.
#[derive(Debug, Clone, Default)]
pub(crate) struct CircuitArgs {
    pub(crate) circuit: Option<Circuit>,
    cells: Vec<String>,
    layouts: Map<String, Value>,
    ports: Map<String, Value>,
    resistance: bool,
    pdk: Option<String>,
}

impl CircuitArgs {
    pub(crate) fn uses_layouts(&self) -> bool {
        self.circuit.is_some_and(|c| c != Circuit::Schematic)
    }

    /// Take in the flag at `args[i]`. `false` when it is not one of these.
    pub(super) fn take(&mut self, args: &[String], i: &mut usize) -> Result<bool, String> {
        match args.get(*i).map(String::as_str) {
            Some("--circuit") => {
                let name = next_val(args, i, "--circuit")?;
                self.circuit = Some(circuit(&name)?);
            }
            Some("--layout") => {
                let given = next_val(args, i, "--layout")?;
                let (cell, file) = match given.split_once('=') {
                    Some((cell, file)) => (cell.to_owned(), file),
                    None => (super::stem_label(Path::new(&given)), given.as_str()),
                };
                self.layouts.insert(cell, json!(file));
            }
            Some("--cells") => {
                let cells = next_val(args, i, "--cells")?;
                let cells = cells.split(',').map(str::trim).filter(|c| !c.is_empty());
                self.cells.extend(cells.map(str::to_owned));
            }
            Some("--port") => {
                let pair = next_val(args, i, "--port")?;
                let (layout, schematic) = pair
                    .split_once('=')
                    .ok_or("`--port` needs layout=schematic")?;
                self.ports.insert(layout.to_owned(), json!(schematic));
            }
            Some("--pdk") => self.pdk = Some(next_val(args, i, "--pdk")?),
            Some("--resistance") => self.resistance = true,
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(super) fn check(&self) -> Result<(), String> {
        let given = !self.cells.is_empty()
            || !self.layouts.is_empty()
            || !self.ports.is_empty()
            || self.resistance;
        if given && !self.uses_layouts() {
            return Err(
                "`--layout`, `--cells`, `--port` and `--resistance` need `--circuit layout` or `both`"
                    .to_owned(),
            );
        }
        Ok(())
    }
}

pub(crate) fn circuit(name: &str) -> Result<Circuit, String> {
    Circuit::from_name(name)
        .ok_or_else(|| format!("circuit `{name}` is not one of schematic, layout, both"))
}

/// What `sim.prepare` gives, or `sim.corners.prepare` when there are several runs, with the cells taken
/// from their layouts. Each run has its own digital blocks.
pub(super) fn prepare(
    session: &mut Session,
    args: &CircuitArgs,
    given: &Map<String, Value>,
    working_dir: Option<&str>,
    corners: bool,
) -> Result<Value, String> {
    session.set_tool_host(Some(Arc::new(lunarschem_engine::native_tool_host())));
    let mut params = given.clone();
    let name = args.circuit.unwrap_or_default().name();
    params.insert("circuit".to_owned(), json!(name));
    params.insert("resistance".to_owned(), json!(args.resistance));
    params.insert("layouts".to_owned(), json!(args.layouts));
    params.insert("port_map".to_owned(), json!(args.ports));
    params.insert("pdk".to_owned(), json!(args.pdk));
    params.insert("corners".to_owned(), json!(corners));
    params.insert("working_dir".to_owned(), json!(working_dir));
    if !args.cells.is_empty() {
        params.insert("cells".to_owned(), json!(args.cells));
    }
    let params = Value::Object(params);
    for run in session
        .prepare_extractions(&params)
        .map_err(|e| failure(&e))?
    {
        eprintln!("extracting {} from {}", run.cell(), run.layout_path());
        let done = run.run();
        session.finish_extraction(done).map_err(|e| failure(&e))?;
    }
    let mut decks = session
        .execute("verify.pex.decks", &params)
        .map_err(|e| failure(&e))?;
    for used in list(&decks, "layouts") {
        let pf = used["capacitance_ff"].as_f64().unwrap_or(0.0) / 1000.0;
        eprintln!(
            "{}: layout {} ({pf:.3} pF of wires)",
            text(used, "cell"),
            text(used, "layout"),
        );
        for net in list(used, "lost_nets") {
            eprintln!(
                "warning: the layout has no net for {}: its .nodeset, .ic or .meas is left out",
                net.as_str().unwrap_or_default(),
            );
        }
    }
    let several = decks["runs"].as_array().is_some_and(|runs| runs.len() > 1);
    let runs = decks["runs"].take();
    let Some(out) = decks.as_object_mut() else {
        return Ok(decks);
    };
    if several || corners {
        out.insert("corners".to_owned(), runs);
    } else if let Some(Value::Object(run)) = runs.as_array().and_then(|runs| runs.first()).cloned()
    {
        out.extend(run);
    }
    Ok(decks)
}
