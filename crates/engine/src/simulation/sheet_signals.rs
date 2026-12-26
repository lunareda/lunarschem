// SPDX-License-Identifier: GPL-3.0-or-later
//! What the results call the nets and devices of a sheet below the one that was simulated.
//!
//! Net `e3` on the sheet of `x1` is `x1.e3` in the results, and a net at a pin of that sheet has the
//! name of the net outside. Both are read from the document's netlist.

use crate::simulation::sim_run::SimulatedAt;
use crate::{CrossProbe, Session};

/// What [`SheetSignals`] were made from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    generation: u64,
    revision: u64,
    simulated: String,
    sheet: String,
}

/// The names of one sheet's nets and devices in the results ([`Session::sheet_signals`]).
#[derive(Debug, Clone)]
pub struct SheetSignals {
    key: Key,
    /// The simulated sheet's cell; `None` for the top sheet.
    cell: Option<String>,
    netlist: Option<CrossProbe>,
}

impl SheetSignals {
    /// The way from the simulated sheet to this one, `""` when it is the same one. `None` when this sheet
    /// is not below it, so that the results have nothing of it.
    fn below(&self) -> Option<&str> {
        self.key.sheet.strip_prefix(&self.key.simulated)
    }

    /// The name of net `name` in the results.
    #[must_use]
    pub fn net(&self, name: &str) -> Option<String> {
        self.name(name, true)
    }

    /// The name of device `name` in the results: `x1.M1`, without the letters that a simulator adds.
    #[must_use]
    pub fn device(&self, name: &str) -> Option<String> {
        self.name(name, false)
    }

    fn name(&self, name: &str, net: bool) -> Option<String> {
        let below = self.below()?;
        if below.is_empty() {
            return Some(name.to_owned());
        }
        let read = || {
            let tree = self.netlist.as_ref()?.tree();
            let within = tree.compared(self.cell.as_deref().unwrap_or_default())?;
            // Another cell stands in for one that the netlist does not have.
            let own = self.cell.as_deref();
            if own.is_some_and(|cell| !cell.eq_ignore_ascii_case(within)) {
                return None;
            }
            let steps = self.key.sheet.split('.').filter(|s| !s.is_empty());
            let sheet: Vec<String> = steps.map(str::to_owned).collect();
            if net {
                tree.net(within, &sheet, name)
            } else {
                tree.device(within, &sheet, name)
            }
        };
        Some(read().unwrap_or_else(|| format!("{below}{name}")))
    }
}

impl Session {
    /// How the results name what is on the sheet at `sheet`, a path as [`Session::hier_path`] gives it.
    /// `last` is what this gave before; it is given back while nothing has changed.
    pub fn sheet_signals(&mut self, sheet: &str, last: Option<SheetSignals>) -> SheetSignals {
        let (simulated, cell) = self.simulated_sheet();
        let key = Key {
            generation: self.document_generation(),
            revision: self.revision(),
            simulated,
            sheet: sheet.to_owned(),
        };
        if let Some(last) = last.as_ref().filter(|l| l.key == key) {
            return last.clone();
        }
        let mut signals = SheetSignals {
            key,
            cell,
            netlist: None,
        };
        if signals.below().is_some_and(|way| !way.is_empty()) {
            // Without a netlist the path alone still names what is inside.
            signals.netlist = self.cross_probe(last.and_then(|l| l.netlist)).ok();
        }
        signals
    }

    /// The state of the design now, for [`Session::results_are_of`] when a run started now has ended.
    #[must_use]
    pub fn simulated_now(&self) -> SimulatedAt {
        SimulatedAt {
            revision: self.document_revision(),
            mark: self.current_sim_mark(),
        }
    }

    /// The results just loaded are of the design as it was `at` the start of their run: it can have been
    /// edited, or another sheet opened, since.
    pub fn results_are_of(&mut self, at: SimulatedAt) {
        self.sim_document_revision = Some(at.revision);
        self.sim_mark = Some(at.mark);
        self.bump_revision();
    }
}
