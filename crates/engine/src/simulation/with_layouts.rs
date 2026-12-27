// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulating a testbench with the wires of the layouts of its cells (`circuit` of `sim.run`).
//!
//! [`Session::layout_cells`] finds the cells of a deck that have a layout, [`Session::choose_layouts`] takes
//! those of a run, and [`Layouts::into_deck`] puts what was extracted from them in place of their
//! schematics. An extraction is kept until its layout changes (ADR 0044).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use lunarlayout_verify::{
    FileStamp, LayoutSource, PexOptions, PexReport, ToolHost, lvs::subckt_names, open_layout,
    placed_subckts, splice_extracted, with_pdk,
};
use serde::Serialize;
use serde_json::{Value, json};

use crate::check_run::{CheckKind, Outcome, VerifyDone, VerifyRun};
use crate::layout::{LoadedLayout, optional_str};
use crate::registry::CommandMeta;
use crate::remote::{RemoteRun, remote_extraction};
use crate::verify::{Job, invalid, timeout_ms};
use crate::{EngineError, Session, parse_bool_param};

mod find;
mod in_deck;
mod inner_nets;

pub(crate) use in_deck::{no_testbench, splice};
use in_deck::{of_cell, reached, without};

/// Labels of the two runs of an overlay.
pub(crate) const BEFORE: &str = "schematic";
pub(crate) const AFTER: &str = "layout";

/// Most extractions kept. Each has a netlist of some hundred kilobytes.
const MAX_KEPT: usize = 32;
/// Layout files that can be extracted, the first one preferred.
const EXTENSIONS: [&str; 4] = ["gds", "gds2", "gdsii", "mag"];

/// What a run simulates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Circuit {
    #[default]
    Schematic,
    /// Cells with a layout are what was extracted from it.
    Layout,
    /// One after the other, plotted together.
    Both,
}

impl Circuit {
    /// The name in parameters and settings.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Schematic => "schematic",
            Self::Layout => "layout",
            Self::Both => "both",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Schematic, Self::Layout, Self::Both]
            .into_iter()
            .find(|circuit| circuit.name() == name)
    }

    pub(crate) fn of(params: &Value) -> Result<Self, EngineError> {
        let name = optional_str(params, "circuit")?.unwrap_or(BEFORE);
        Self::from_name(name)
            .ok_or_else(|| invalid("`circuit` must be `schematic`, `layout` or `both`"))
    }
}

/// Which contents of which layout an extraction was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LayoutState {
    File {
        path: String,
        stamp: Option<FileStamp>,
    },
    /// An open layout that is in no file as it is.
    Open { id: u64, step: u64 },
}

/// What has to be the same for an extraction to be used again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExtractionKey {
    cell: String,
    state: LayoutState,
    resistance: bool,
    pdk: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct Extraction {
    key: ExtractionKey,
    report: Arc<PexReport>,
}

/// A cell of a testbench and its layout.
#[derive(Debug, Clone, Serialize)]
pub struct LayoutCell {
    pub cell: String,
    /// The layout's file, or its name when it has none.
    pub layout: String,
    /// It is open here.
    pub open: bool,
    /// It has changes that are in no file.
    pub unsaved: bool,
    /// Other files with a layout of this cell.
    pub others: Vec<String>,
    /// Cells of this list that hold every use of it: the layout of one of them has its wires too.
    pub within: Vec<String>,
    #[serde(skip)]
    state: LayoutState,
}

/// A layout that results were made with.
#[derive(Debug, Clone, Serialize)]
pub struct UsedLayout {
    pub cell: String,
    pub layout: String,
    pub capacitance_ff: f64,
    pub devices: usize,
    pub resistors: usize,
    /// Nets inside the cell that `.nodeset`, `.ic` or `.meas` names and that its layout has no name for.
    /// ngspice leaves these out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lost_nets: Vec<String>,
    #[serde(skip)]
    state: LayoutState,
}

impl UsedLayout {
    pub(crate) fn of(
        pex: &PexReport,
        layout: &str,
        key: Option<&ExtractionKey>,
        lost_nets: Vec<String>,
    ) -> Self {
        Self {
            cell: pex.cell.clone(),
            layout: layout.to_owned(),
            capacitance_ff: pex.total_capacitance_ff,
            devices: pex.devices,
            resistors: pex.resistors,
            lost_nets,
            // One that no open layout has: whether it changed is not known.
            state: key.map_or(LayoutState::Open { id: 0, step: 0 }, |k| k.state.clone()),
        }
    }
}

/// The circuit that results were made with.
#[derive(Debug, Clone, Default)]
pub struct SimulatedCircuit {
    pub circuit: Circuit,
    pub layouts: Vec<UsedLayout>,
}

/// The layouts of one run.
pub(crate) struct Layouts {
    pub circuit: Circuit,
    chosen: Vec<Chosen>,
    port_map: BTreeMap<String, String>,
    off_chip: BTreeMap<String, Vec<String>>,
    /// Cells that only the replaced ones use.
    unused: BTreeSet<String>,
}

struct Chosen {
    cell: LayoutCell,
    key: ExtractionKey,
    work: Work,
}

enum Work {
    Kept(Arc<PexReport>),
    Extract(Box<Job>),
    /// Still to be made, by a program elsewhere.
    Missing,
}

/// Who makes the extractions that are missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Extractor {
    Here,
    /// The Local Bridge.
    Bridge,
    /// Nobody: they were made before.
    Done,
}

/// What [`Layouts::into_deck`] gives.
pub(crate) struct WithLayouts {
    pub deck: String,
    pub used: Vec<UsedLayout>,
    /// For [`Session::keep_extractions`].
    made: Vec<Extraction>,
}

pub(crate) fn parameters() -> Value {
    json!({
        "circuit": { "type": "string", "enum": ["schematic", "layout", "both"], "description": "`layout` takes the cells that have a layout from there, with its wires; `both` runs both and overlays them" },
        "cells": { "type": "array", "items": { "type": "string" }, "description": "Cells to take from their layout; all that have one by default (sim.layouts.list)" },
        "layouts": { "type": "object", "description": "Layout file for a cell, where the one found is not the right one" },
        "resistance": { "type": "boolean", "description": "Wire resistance as well as capacitance" },
        "port_map": { "type": "object", "description": "Schematic pin for layout pins with another name" }
    })
}

/// `schema` with the parameters that choose the circuit.
pub(crate) fn with_parameters(mut schema: Value) -> Value {
    if let (Some(properties), Value::Object(more)) = (
        schema.get_mut("properties").and_then(Value::as_object_mut),
        parameters(),
    ) {
        properties.extend(more);
    }
    schema
}

pub(crate) fn catalog() -> CommandMeta {
    CommandMeta {
        id: "sim.layouts.list",
        label: "List the Cells That Have a Layout",
        category: "sim",
        mutates_document: false,
        params_schema: json!({
            "type": "object",
            "properties": {
                "deck": { "type": "string", "description": "A SPICE testbench instead of the open schematic" },
                "working_dir": { "type": "string" }
            }
        }),
    }
}

/// `port_map`, or an object of names like it.
pub(crate) fn names_param(
    params: &Value,
    key: &str,
) -> Result<BTreeMap<String, String>, EngineError> {
    let Some(raw) = params.get(key).filter(|v| !v.is_null()) else {
        return Ok(BTreeMap::new());
    };
    raw.as_object()
        .and_then(|m| {
            m.iter()
                .map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .ok_or_else(|| invalid(format!("`{key}` must be an object of names")))
}

impl Layouts {
    /// What stays of the schematics in `deck`: the digital blocks in it are those to build.
    pub(crate) fn schematics_of(&self, deck: &str) -> String {
        if self.circuit != Circuit::Layout {
            return deck.to_owned();
        }
        let chosen = self.chosen.iter().map(|chosen| chosen.key.cell.clone());
        without(deck, &self.unused.iter().cloned().chain(chosen).collect())
    }

    /// The extractions that are still to be made.
    fn into_runs(self) -> Vec<VerifyRun> {
        self.chosen
            .into_iter()
            .filter_map(|chosen| match chosen.work {
                Work::Kept(_) | Work::Missing => None,
                Work::Extract(job) => Some(VerifyRun {
                    command: "verify.pex.extract",
                    kind: CheckKind::Pex {
                        resistance: chosen.key.resistance,
                        single_reading: true,
                    },
                    job: Job {
                        extraction: Some(chosen.key),
                        ..*job
                    },
                }),
            })
            .collect()
    }

    /// Extract what has to be, and put it all into `deck`.
    pub(crate) fn into_deck(self, deck: &str) -> Result<WithLayouts, EngineError> {
        let mut out = WithLayouts {
            deck: deck.to_owned(),
            used: Vec::new(),
            made: Vec::new(),
        };
        for Chosen { cell, key, work } in self.chosen {
            let report = match work {
                Work::Kept(report) => report,
                Work::Extract(job) => {
                    let options = PexOptions {
                        timeout_ms: job.timeout_ms,
                        resistance: key.resistance,
                        // A run shows no extraction notes, so a warning would be lost.
                        single_reading: true,
                    };
                    let host = job.host.as_ref();
                    let made =
                        crate::pex::extract(host, &job.source, &job.pdk, &job.cell, options)?;
                    let report = Arc::new(made);
                    out.made.push(Extraction {
                        key: key.clone(),
                        report: Arc::clone(&report),
                    });
                    report
                }
                Work::Missing => {
                    return Err(invalid(
                        "the wires of this layout are not extracted, or it changed since: extract \
                         them first (verify.pex.extract)",
                    ));
                }
            };
            let spliced = splice(&out.deck, &report, &self.port_map, &self.off_chip)?;
            out.deck = spliced.deck;
            out.used.push(UsedLayout::of(
                &report,
                &cell.layout,
                Some(&key),
                spliced.lost,
            ));
        }
        if !out.used.is_empty() {
            out.deck = without(&out.deck, &self.unused);
        }
        Ok(out)
    }
}

impl WithLayouts {
    /// The decks of the runs, and their labels when there are two.
    pub(crate) fn decks(
        &self,
        circuit: Circuit,
        schematic: &str,
    ) -> Vec<(Option<&'static str>, String)> {
        match circuit {
            Circuit::Schematic => vec![(None, schematic.to_owned())],
            Circuit::Layout => vec![(None, self.deck.clone())],
            Circuit::Both => vec![
                (Some(BEFORE), schematic.to_owned()),
                (Some(AFTER), self.deck.clone()),
            ],
        }
    }
}

impl Session {
    /// Lend the layouts that the app has open, for runs that take a cell from its layout.
    pub fn lend_layouts(&mut self, layouts: Vec<LoadedLayout>) {
        self.lent_layouts = layouts;
    }

    fn open_layouts(&self) -> impl Iterator<Item = &LoadedLayout> {
        self.layout.iter().chain(&self.lent_layouts)
    }

    /// Which contents `l` has: those of its file, or its own.
    fn state_of(&self, l: &LoadedLayout) -> LayoutState {
        let own = LayoutState::Open {
            id: l.editor.id(),
            step: l.editor.step(),
        };
        match (&l.path, &self.tool_host) {
            // A file that another program changed since is read again, as a check does.
            (Some(path), Some(host)) if !l.is_modified() && host.resolve(path).is_some() => {
                LayoutState::File {
                    path: path.clone(),
                    stamp: host.stamp(path),
                }
            }
            _ => own,
        }
    }

    /// The cells that a run with `params` takes from their layouts. A cell inside the layout of another
    /// one has its wires there already.
    pub(crate) fn choose_layouts(
        &mut self,
        params: &Value,
        deck: &str,
        extractor: Extractor,
    ) -> Result<Layouts, EngineError> {
        let circuit = Circuit::of(params)?;
        let mut layouts = Layouts {
            circuit,
            chosen: Vec::new(),
            port_map: names_param(params, "port_map")?,
            off_chip: self.sim_off_chip.clone(),
            unused: BTreeSet::new(),
        };
        if circuit == Circuit::Schematic {
            return Ok(layouts);
        }
        let resistance = parse_bool_param(params, "resistance", false)?;
        let choice = self.pdk_choice(params)?;
        let pdk = choice.name.or(choice.project).map(str::to_owned);
        let working_dir = optional_str(params, "working_dir")?;
        let asked = names_param(params, "layouts")?;
        let mut cells = self.layout_cells(deck, &asked, working_dir)?;
        if let Some(list) = params.get("cells").filter(|v| !v.is_null()) {
            let wanted: Vec<&str> = list
                .as_array()
                .and_then(|list| list.iter().map(Value::as_str).collect())
                .ok_or_else(|| invalid("`cells` must be an array of names"))?;
            for name in &wanted {
                if !cells.iter().any(|c| c.cell.eq_ignore_ascii_case(name)) {
                    return Err(invalid(format!(
                        "no layout of `{name}` was found; name its file with `layouts`"
                    )));
                }
            }
            cells.retain(|c| wanted.iter().any(|name| c.cell.eq_ignore_ascii_case(name)));
        }
        let replaced: BTreeSet<String> =
            cells.iter().map(|c| c.cell.to_ascii_lowercase()).collect();
        let placed = placed_subckts(deck);
        let outside = reached(&placed, "", &replaced);
        let before = reached(&placed, "", &BTreeSet::new());
        layouts.unused = before.difference(&outside).cloned().collect();
        cells.retain(|c| outside.contains(&c.cell.to_ascii_lowercase()));
        if cells.is_empty() {
            return Err(invalid(
                "no cell of this testbench has a layout; put it into the folder `layout` of the \
                 workspace as `<cell>.gds`, or open it",
            ));
        }
        for cell in cells {
            let key = ExtractionKey {
                cell: cell.cell.to_ascii_lowercase(),
                state: cell.state.clone(),
                resistance,
                pdk: pdk.clone(),
            };
            // A `.mag` file refers to others, which can change without it.
            let whole = !cell.layout.to_ascii_lowercase().ends_with(".mag");
            let known = matches!(
                key.state,
                LayoutState::Open { .. } | LayoutState::File { stamp: Some(_), .. }
            );
            let kept = self.extractions.iter().find(|e| e.key == key);
            let fresh = extractor == Extractor::Done || (known && whole);
            let work = match kept.filter(|_| fresh) {
                Some(kept) => Work::Kept(Arc::clone(&kept.report)),
                None if extractor != Extractor::Here => Work::Missing,
                None => Work::Extract(Box::new(self.extraction_job(params, &cell)?)),
            };
            layouts.chosen.push(Chosen { cell, key, work });
        }
        Ok(layouts)
    }

    fn extraction_job(&self, params: &Value, cell: &LayoutCell) -> Result<Job, EngineError> {
        let host = self.require_tool_host()?;
        let choice = self.pdk_choice(params)?;
        let opened = match &cell.state {
            LayoutState::File { path, .. } => open_layout(host.as_ref(), path, choice)?,
            LayoutState::Open { id, .. } => {
                let l = self
                    .open_layouts()
                    .find(|l| l.editor.id() == *id)
                    .ok_or_else(|| invalid("the layout is not open any more"))?;
                let name = l.path.as_deref().unwrap_or(&l.layout().name);
                let bytes = l.to_gds("", None)?.bytes;
                let source = LayoutSource::unsaved(name, bytes, l.layout());
                with_pdk(host.as_ref(), source, (**l.layout()).clone(), choice)?
            }
        };
        let cells = &opened.layout.cells;
        let own = cells
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(&cell.cell))
            .map(|c| c.name.clone())
            .ok_or_else(|| invalid(format!("no cell `{}` in `{}`", cell.cell, cell.layout)))?;
        Ok(Job {
            host,
            pdk: opened.pdk,
            source: opened.source,
            layout: Arc::new(opened.layout),
            cell: own,
            timeout_ms: timeout_ms(params)?,
            open: None,
            extraction: None,
        })
    }

    /// Keep what [`Layouts::into_deck`] extracted, for the next run.
    pub(crate) fn keep_extractions(&mut self, made: &mut WithLayouts) {
        for extraction in made.made.drain(..) {
            self.keep_extraction(extraction);
        }
    }

    fn keep_extraction(&mut self, new: Extraction) {
        self.extractions
            .retain(|e| e.key.cell != new.key.cell || e.key.resistance != new.key.resistance);
        self.extractions.push(new);
        if self.extractions.len() > MAX_KEPT {
            self.extractions.remove(0);
        }
    }

    /// The extractions that a run with `params` still needs, for an app that runs them aside and hands
    /// each back to [`Self::finish_extraction`].
    ///
    /// # Errors
    /// No cell of the testbench has a layout, or one cannot be read.
    pub fn prepare_extractions(&mut self, params: &Value) -> Result<Vec<VerifyRun>, EngineError> {
        let deck = self.deck_without_traces(params)?;
        Ok(self
            .choose_layouts(params, &deck, Extractor::Here)?
            .into_runs())
    }

    /// [`Self::prepare_extractions`] for programs on another computer.
    ///
    /// # Errors
    /// Also when a layout is not open here, or too large to send.
    pub fn prepare_remote_extractions(
        &mut self,
        params: &Value,
    ) -> Result<Vec<RemoteRun>, EngineError> {
        let deck = self.deck_without_traces(params)?;
        let layouts = self.choose_layouts(params, &deck, Extractor::Bridge)?;
        let missing = layouts.chosen.into_iter();
        missing
            .filter(|chosen| matches!(chosen.work, Work::Missing))
            .map(|chosen| {
                let l = self
                    .open_layouts()
                    .find(|l| match &chosen.key.state {
                        LayoutState::Open { id, .. } => l.editor.id() == *id,
                        LayoutState::File { path, .. } => l.path.as_ref() == Some(path),
                    })
                    .ok_or_else(|| {
                        invalid(format!("open the layout of `{}` first", chosen.cell.cell))
                    })?;
                let mut cells = l.layout().cells.iter();
                let cell = cells.find(|c| c.name.eq_ignore_ascii_case(&chosen.cell.cell));
                let cell = cell.map(|c| c.name.clone()).ok_or_else(|| {
                    invalid(format!(
                        "no cell `{}` in `{}`",
                        chosen.cell.cell, chosen.cell.layout
                    ))
                })?;
                remote_extraction(params, l, cell, chosen.key)
            })
            .collect()
    }

    /// Keep an extraction of [`Self::prepare_extractions`].
    ///
    /// # Errors
    /// The tool failed, or the layout cannot be extracted.
    pub fn finish_extraction(&mut self, done: VerifyDone) -> Result<(), EngineError> {
        let (Some(key), Outcome::Pex { report }) = (done.checked.extraction, done.outcome) else {
            return Err(invalid("this is no extraction for a run"));
        };
        self.keep_extraction(Extraction {
            key,
            report: Arc::new(report?),
        });
        Ok(())
    }

    /// What tells an extraction of the loaded layout from others.
    pub(crate) fn extraction_key(
        &self,
        params: &Value,
        cell: &str,
        resistance: bool,
    ) -> Result<Option<ExtractionKey>, EngineError> {
        let choice = self.pdk_choice(params)?;
        Ok(self.loaded_layout().map(|l| ExtractionKey {
            cell: cell.to_ascii_lowercase(),
            state: self.state_of(l),
            resistance,
            pdk: choice.name.or(choice.project).map(str::to_owned),
        }))
    }

    pub(crate) fn keep_report(&mut self, key: Option<ExtractionKey>, report: &PexReport) {
        if let Some(key) = key.filter(|_| report.complete) {
            self.keep_extraction(Extraction {
                key,
                report: Arc::new(report.clone()),
            });
        }
    }

    /// The deck of `params`, leaving what the loaded results need of the last one as it is.
    fn deck_without_traces(&mut self, params: &Value) -> Result<String, EngineError> {
        let cosim = self.sim_cosim.clone();
        let prepared = self.prepare_sim_deck(params);
        self.sim_cosim = cosim;
        Ok(prepared?.0.deck)
    }

    pub(crate) fn cmd_sim_layouts_list(&mut self, params: &Value) -> Result<Value, EngineError> {
        Ok(json!({ "cells": self.find_layout_cells(params)? }))
    }

    /// What `sim.layouts.list` gives.
    ///
    /// # Errors
    /// The testbench cannot be netlisted.
    pub fn find_layout_cells(&mut self, params: &Value) -> Result<Vec<LayoutCell>, EngineError> {
        let deck = self.deck_without_traces(params)?;
        let working_dir = optional_str(params, "working_dir")?;
        self.layout_cells(&deck, &BTreeMap::new(), working_dir)
    }

    /// The circuit that the loaded results were made with.
    #[must_use]
    pub const fn simulated_circuit(&self) -> &SimulatedCircuit {
        &self.sim_circuit
    }

    /// The cells whose layout changed since the loaded results were made.
    #[must_use]
    pub fn layouts_changed_since_run(&self) -> Vec<String> {
        let changed = |used: &&UsedLayout| match &used.state {
            LayoutState::Open { id, step } => self
                .open_layouts()
                .find(|l| l.editor.id() == *id)
                .is_some_and(|l| l.editor.step() != *step),
            LayoutState::File { path, stamp } => {
                let open = self.open_layouts();
                let mut open = open.filter(|l| l.path.as_deref() == Some(path));
                let on_disk = self.tool_host.as_ref().map(|host| host.stamp(path));
                open.any(LoadedLayout::is_modified) || on_disk.is_some_and(|now| now != *stamp)
            }
        };
        let used = self.sim_circuit.layouts.iter();
        used.filter(changed).map(|used| used.cell.clone()).collect()
    }
}
