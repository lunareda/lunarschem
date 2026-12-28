// SPDX-License-Identifier: GPL-3.0-or-later
//! `verify.lvs.run`: compare the layout with the schematic in the session.

use std::collections::BTreeMap;

use lunarlayout_verify::{
    Difference, DifferenceKind, LvsOptions, LvsReport, LvsStatus, MAX_NETLIST, Tool, ToolHost,
    lvs::{circuit_for, first_subckt},
};
use serde_json::{Value, json};

use crate::check_run::{CheckKind, Checked, VerifyRun};
use crate::layout::optional_str;
use crate::registry::CommandMeta;
use crate::verify::{deck_options, invalid, schema, tail};
use crate::{EngineError, Session, parse_bool_param, parse_u32_param};

/// Goes with a match by KLayout. The PDKs' decks compare how the parts are wired, so two swapped pins or
/// a pin without its label pass.
const PINS_NOT_COMPARED: &str = "KLayout compares how the parts are connected, not the names of the pins. \
     A swapped pin, or one with no label, still matches here; Netgen checks the pins too";
/// Differences listed in a result unless `max_differences` says otherwise.
const DEFAULT_LISTED: u32 = 100;

pub(crate) fn catalog() -> CommandMeta {
    CommandMeta {
        id: "verify.lvs.run",
        label: "Run LVS",
        category: "verify",
        mutates_document: false,
        params_schema: schema(json!({
            "tool": { "type": "string", "enum": ["netgen", "klayout"], "description": "netgen (default): Magic finds the devices and Netgen compares; klayout: the PDK's KLayout deck does both, for a .gds" },
            "deck_options": { "type": "object", "description": "Variables for the KLayout deck" },
            "schematic_netlist": { "type": "string", "description": "A SPICE file to compare with instead of the open schematic" },
            "schematic_cell": { "type": "string", "description": "Its subcircuit; by default the one named like `cell`, or the first" },
            "lvs_format": { "type": "boolean", "description": "Use the symbols' LVS form; by default what the tool's set-up for the PDK expects" },
            "includes": { "type": "array", "items": { "type": "string" }, "description": "SPICE files with subcircuits the schematic uses; the PDK's cell libraries are found without" },
            "black_boxes": { "type": "array", "items": { "type": "string" }, "description": "Cells that may be compared by their pins only" },
            "max_differences": { "type": "integer", "minimum": 0, "description": "Most differences to list" }
        })),
    }
}

/// The schematic's side of a comparison or a simulation.
pub(crate) struct SchematicSide {
    pub spice: String,
    pub cell: String,
    /// Parts of the schematic that are missing from the netlist.
    pub problems: Vec<String>,
}

/// How many differences to list.
pub(crate) fn listed(params: &Value) -> Result<u32, EngineError> {
    parse_u32_param(params, "max_differences", DEFAULT_LISTED)
}

/// Whether the comparison takes the symbols' LVS form.
///
/// The IHP and GF180 symbols' LVS form is made for KLayout's extractor: resistors carry `$SUB=...`
/// and transistors have no `X`, so that one called `DUM1` would be a diode. Netgen's set-up expects
/// their simulation form. So does the GF180 KLayout deck, which translates it by itself.
pub(crate) fn wants_lvs_form(
    params: &Value,
    pdk: &str,
    klayout: bool,
) -> Result<bool, EngineError> {
    match params.get("lvs_format") {
        None | Some(Value::Null) => {
            Ok(pdk.starts_with("sky130") || (klayout && !pdk.starts_with("gf180mcu")))
        }
        Some(v) => v
            .as_bool()
            .ok_or_else(|| invalid("`lvs_format` must be true or false")),
    }
}

pub(crate) fn string_list(params: &Value, key: &str) -> Result<Vec<String>, EngineError> {
    let Some(raw) = params.get(key).filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    raw.as_array()
        .and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect())
        .ok_or_else(|| invalid(format!("`{key}` must be a list of strings")))
}

fn side(
    spice: String,
    cell: Option<&str>,
    problems: Vec<String>,
) -> Result<SchematicSide, EngineError> {
    let cell = match cell {
        Some(c) => c.to_owned(),
        None => first_subckt(&spice)
            .ok_or_else(|| invalid("the schematic's netlist has no subcircuit"))?,
    };
    Ok(SchematicSide {
        spice,
        cell,
        problems,
    })
}

fn netlist_text(out: &Value) -> &str {
    out.get("spice").and_then(Value::as_str).unwrap_or_default()
}

/// One line for every cause, as a missing symbol can be used hundreds of times.
fn incomplete_instances(diagnostics: Option<&Value>) -> Vec<String> {
    let mut causes: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for d in diagnostics.and_then(Value::as_array).into_iter().flatten() {
        let part = |kind: &str, key: &str| d.get(kind)?.get(key)?.as_str().map(str::to_owned);
        let (kind, cause) = if let Some(symbol) = part("UnresolvedSymbol", "symbol") {
            (
                "UnresolvedSymbol",
                format!("symbol `{symbol}` was not found"),
            )
        } else if let Some(message) = part("ScriptEvalError", "message") {
            ("ScriptEvalError", message)
        } else {
            continue;
        };
        let name = part(kind, "instance_name").unwrap_or_default();
        causes.entry(cause).or_insert((0, name)).0 += 1;
    }
    causes
        .into_iter()
        .map(|(cause, (count, first))| {
            let more = match count {
                1 => String::new(),
                n => format!(" and {} more", n - 1),
            };
            format!("the schematic's netlist is not complete: {cause} (instance `{first}`{more})")
        })
        .collect()
}

/// The name of the device that Netgen calls `model:rest`, whose first letter it took off. Several cards
/// can differ in that letter alone, such as `V1`, `C1` and `X1`.
pub(crate) fn card_of(spice: &str, model: &str, rest: &str) -> Option<String> {
    let letter = match model.to_ascii_lowercase().as_str() {
        "vsrc" => Some('V'),
        "isrc" => Some('I'),
        "vcvs" => Some('E'),
        "vccs" => Some('G'),
        "cccs" => Some('F'),
        "ccvs" => Some('H'),
        "r" | "c" | "l" => model.chars().next(),
        _ => None,
    };
    if let Some(letter) = letter {
        return Some(format!("{letter}{rest}"));
    }
    spice.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let name = words.next()?;
        let same = name.get(1..)?.eq_ignore_ascii_case(rest);
        (same && words.any(|word| word.eq_ignore_ascii_case(model))).then(|| name.to_owned())
    })
}

impl Session {
    /// The netlist of a given file or of the open schematic. `lvs_format` takes the symbols' LVS form.
    pub(crate) fn schematic_side(
        &mut self,
        host: &dyn ToolHost,
        params: &Value,
        lvs_format: bool,
        layout_name: &str,
    ) -> Result<SchematicSide, EngineError> {
        let cell = optional_str(params, "schematic_cell")?;
        let Some(file) = optional_str(params, "schematic_netlist")? else {
            let mut side = self.document_side(cell, lvs_format)?;
            // A testbench holds the cell of the layout: compare that one, not the testbench.
            let asked = optional_str(params, "cell")?.or(Some(layout_name));
            if let (None, Some(same)) = (cell, circuit_for(&side.spice, asked)) {
                side.cell = same;
            }
            return Ok(side);
        };
        let spice = String::from_utf8_lossy(&host.read_file(file, MAX_NETLIST)?).into_owned();
        // A library's netlist has many circuits: take the one of the layout cell asked for, or else
        // of the cell the layout file is named after.
        let same = circuit_for(&spice, optional_str(params, "cell")?.or(Some(layout_name)));
        side(spice, cell.or(same.as_deref()), Vec::new())
    }

    /// The open schematic's netlist.
    pub(crate) fn document_side(
        &mut self,
        cell: Option<&str>,
        lvs_format: bool,
    ) -> Result<SchematicSide, EngineError> {
        if let Some(sch) = self.document.as_schematic()
            && sch.instances.is_empty()
        {
            return Err(invalid(
                "the schematic to compare with is empty: open the one that the layout belongs to",
            ));
        }
        let out = self.cmd_netlist_spice(&json!({
            "lvs_netlist": lvs_format, "lvs_ignore": true, "top_is_subckt": true, "hdl_cells": true
        }))?;
        let mut problems = incomplete_instances(out.get("diagnostics"));
        let blocks: Vec<String> =
            serde_json::from_value(out["hdl_cells"].clone()).map_err(|e| invalid(e.to_string()))?;
        let mut spice = self.fill_blocks(netlist_text(&out).to_owned(), &blocks, &mut problems);
        for global in self.globals_above()? {
            spice.push_str(&global);
            spice.push('\n');
        }
        side(spice, cell, problems)
    }

    /// The `.GLOBAL` lines of the sheets above the one shown. A supply symbol in the testbench makes its
    /// net global in every cell below, which the netlist of one cell alone does not say.
    fn globals_above(&mut self) -> Result<Vec<String>, EngineError> {
        if self.hierarchy_stack.is_empty() {
            return Ok(Vec::new());
        }
        let whole = self.cmd_netlist_spice(&json!({ "whole_document": true }))?;
        let lines = netlist_text(&whole).lines();
        Ok(lines
            .filter(|line| line.starts_with(".GLOBAL "))
            .map(str::to_owned)
            .collect())
    }

    pub(crate) fn prepare_lvs(&mut self, params: &Value) -> Result<VerifyRun, EngineError> {
        let listed = listed(params)?;
        let includes = string_list(params, "includes")?;
        let black_boxes = string_list(params, "black_boxes")?;
        let host = self.require_tool_host()?;
        let klayout = match optional_str(params, "tool")? {
            None | Some("netgen") => false,
            Some("klayout") => true,
            Some(other) => {
                return Err(invalid(format!(
                    "unknown tool `{other}` (use netgen or klayout)"
                )));
            }
        };
        let deck_options = deck_options(params)?;
        if !klayout && !deck_options.is_empty() {
            return Err(invalid("`deck_options` need `tool` klayout"));
        }
        let to_check = self.layout_to_check(params)?;
        let lvs_format = wants_lvs_form(params, &to_check.opened.pdk.name, klayout)?;
        let name = &to_check.opened.source.stem;
        let schematic = self.schematic_side(host.as_ref(), params, lvs_format, name)?;
        let from_document = params.get("schematic_netlist").is_none_or(Value::is_null);
        let job = self.verify_opened(params, to_check, Some(&schematic.cell))?;
        let options = LvsOptions {
            timeout_ms: job.timeout_ms,
            includes,
            black_boxes,
            deck_options,
            single_reading: !parse_bool_param(params, "check_connections", true)?,
        };
        Ok(VerifyRun {
            command: "verify.lvs.run",
            job,
            kind: CheckKind::Lvs {
                klayout,
                schematic,
                from_document,
                options,
                listed,
            },
        })
    }

    pub(crate) fn finish_lvs(
        &mut self,
        checked: &Checked,
        mut report: LvsReport,
        schematic: &SchematicSide,
        from_document: bool,
        listed: u32,
    ) -> Result<Value, EngineError> {
        if !schematic.problems.is_empty() {
            report.problems.extend(schematic.problems.iter().cloned());
            if report.status == LvsStatus::Match {
                report.status = LvsStatus::Incomplete;
            }
        }
        if report.tool == Tool::Klayout && report.status == LvsStatus::Match {
            report.notes.push(PINS_NOT_COMPARED.to_owned());
        }
        let differences: Vec<Value> = report
            .differences
            .iter()
            .take(listed as usize)
            .map(|d| {
                let mut v = json!(d);
                if from_document
                    && let Some(obj) = v.as_object_mut()
                    && let Some((key, name)) = self.schematic_object(d, schematic)
                {
                    obj.insert(key.to_owned(), json!(name));
                }
                v
            })
            .collect();
        let mut out = serde_json::to_value(&report).map_err(|e| invalid(e.to_string()))?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("differences".to_owned(), json!(differences));
            obj.insert("pdk".to_owned(), json!(checked.pdk));
            obj.insert("layout".to_owned(), json!(checked.layout));
            obj.insert(
                "layout_warnings".to_owned(),
                json!(self.loaded_layout().map(|l| &l.layout().warnings)),
            );
            obj.insert("log_tail".to_owned(), json!(tail(&report.log)));
        }
        self.verify_log = Some(format!(
            "{}\n==== layout netlist ====\n{}\n==== comparison ====\n{}",
            report.log, report.layout_netlist, report.report
        ));
        self.layout_netlist = Some(report.layout_netlist);
        Ok(out)
    }

    /// What to select in the open schematic for a difference: `("instance", "M1")` or `("net", "out")`.
    fn schematic_object(
        &self,
        d: &Difference,
        side: &SchematicSide,
    ) -> Option<(&'static str, String)> {
        let name = d.schematic.as_deref()?;
        if !d.cell.eq_ignore_ascii_case(&side.cell) {
            return None;
        }
        match d.kind {
            DifferenceKind::Net | DifferenceKind::Pin => Some(("net", name.to_owned())),
            DifferenceKind::Device | DifferenceKind::Property => {
                // Netgen writes `model:M1`, or `model:x1/M1` for a cell it took apart.
                let (model, path) = name.rsplit_once(':')?;
                let first = path.split('/').next()?;
                let sch = self.document.as_schematic()?;
                let find = |wanted: &str| {
                    let instance = sch.instances.get(self.instance_in_netlist(wanted)?)?;
                    instance.instance_name().map(str::to_owned)
                };
                // SPICE puts the device letter in front, and Netgen takes one letter off again.
                find(first)
                    .or_else(|| find(&card_of(&side.spice, model, first)?))
                    // For KLayout the letter is still there: `XM1`.
                    .or_else(|| find(first.get(1..)?))
                    .map(|n| ("instance", n))
            }
        }
    }
}
