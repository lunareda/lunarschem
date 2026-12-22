// SPDX-License-Identifier: GPL-3.0-or-later
//! Layout versus schematic: is the circuit that was drawn the circuit that was designed?
//!
//! Magic works out the transistors and wires from the shapes, and Netgen compares that netlist with ours.
//! With [`run_klayout_lvs`] the PDK's KLayout deck does both. Both ways give the same kind of report.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::files::LayoutSource;
use crate::host::{Tool, ToolHost, ToolRequest};
use crate::netgen::{self, Difference, Verdict};
use crate::{Pdk, VerifyError, magic};

mod deck_netlist;
mod klayout;

pub use klayout::run_klayout_lvs;

/// Largest netlist read, ours or the PDK's.
pub const MAX_NETLIST: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LvsStatus {
    /// Same devices, connections, sizes and pins.
    Match,
    Mismatch,
    /// Something was not compared, so nothing can be said.
    Incomplete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SideCounts {
    pub layout: u64,
    pub schematic: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LvsReport {
    /// Who compared: Netgen or KLayout.
    pub tool: Tool,
    pub status: LvsStatus,
    pub layout_cell: String,
    pub schematic_cell: String,
    /// The tool's own words.
    pub result: String,
    /// Devices of the top cell after parallel ones were merged.
    pub devices: SideCounts,
    pub nets: SideCounts,
    pub difference_count: usize,
    pub differences: Vec<Difference>,
    /// Why the comparison is incomplete.
    pub problems: Vec<String>,
    pub notes: Vec<String>,
    pub duration_ms: u64,
    /// The netlist found in the layout.
    #[serde(default, skip_serializing)]
    pub layout_netlist: String,
    /// Netgen's complete report; empty for KLayout.
    #[serde(default, skip_serializing)]
    pub report: String,
    #[serde(default, skip_serializing)]
    pub log: String,
}

#[derive(Debug, Clone, Default)]
pub struct LvsOptions {
    pub timeout_ms: u64,
    /// More SPICE files with subcircuits the schematic uses.
    pub includes: Vec<String>,
    /// Cells that may be compared by their pins only.
    pub black_boxes: Vec<String>,
    /// Extra variables for a KLayout deck, over our defaults.
    pub deck_options: BTreeMap<String, String>,
}

/// The schematic's side.
#[derive(Debug, Clone, Copy)]
pub struct SchematicNetlist<'a> {
    pub spice: &'a str,
    pub cell: &'a str,
}

impl LvsReport {
    /// A report before anything was found out.
    fn new(tool: Tool, cell: &str, schematic: &SchematicNetlist<'_>) -> Self {
        Self {
            tool,
            status: LvsStatus::Incomplete,
            layout_cell: cell.to_owned(),
            schematic_cell: schematic.cell.to_owned(),
            result: String::new(),
            devices: SideCounts {
                layout: 0,
                schematic: 0,
            },
            nets: SideCounts {
                layout: 0,
                schematic: 0,
            },
            difference_count: 0,
            differences: Vec::new(),
            problems: Vec::new(),
            notes: Vec::new(),
            duration_ms: 0,
            layout_netlist: String::new(),
            report: String::new(),
            log: String::new(),
        }
    }
}

impl SchematicNetlist<'_> {
    /// Its text, when it holds the cell to compare.
    fn checked(&self) -> Result<String, VerifyError> {
        if Names::of(self.spice).defined.contains(&key(self.cell)) {
            return Ok(self.spice.to_owned());
        }
        Err(VerifyError::Invalid(format!(
            "the schematic netlist has no subcircuit `{}`",
            self.cell
        )))
    }
}

/// Compare `cell` of a layout with a schematic netlist through Magic and Netgen.
///
/// # Errors
/// When a tool cannot start or runs out of time. A run that fails is an incomplete report.
pub fn run_lvs(
    host: &dyn ToolHost,
    source: &LayoutSource,
    pdk: &Pdk,
    cell: &str,
    schematic: SchematicNetlist<'_>,
    options: &LvsOptions,
) -> Result<LvsReport, VerifyError> {
    let setup = pdk.netgen_setup.clone().ok_or_else(|| {
        VerifyError::Invalid(format!("PDK `{}` has no Netgen set-up file", pdk.name))
    })?;
    let setup_text = read_text(host, &setup)?;

    let mut report = LvsReport::new(Tool::Netgen, cell, &schematic);
    let mut spice = schematic.checked()?;
    for file in &options.includes {
        append(&mut spice, &read_text(host, file)?)?;
    }
    for file in add_pdk_cells(host, pdk, &setup_text, &mut spice)? {
        report.notes.push(format!("cells taken from {file}"));
    }

    let extracted = extract(host, source, pdk, cell, options.timeout_ms)?;
    report.duration_ms = extracted.duration_ms;
    report.log = extracted.log;
    report.notes.extend(extracted.notes);
    report.layout_netlist = extracted.netlist;
    if !extracted.problems.is_empty() {
        report.problems = extracted.problems;
        return Ok(report);
    }

    let own_setup = own_setup(pdk, &setup)?;
    let mut request = ToolRequest::new(Tool::Netgen);
    request.timeout_ms = options.timeout_ms;
    request.args = vec![
        "-batch".to_owned(),
        "lvs".to_owned(),
        format!("layout.spice {}", magic::tcl_word(cell)?),
        format!("schematic.spice {}", magic::tcl_word(schematic.cell)?),
        own_setup.as_ref().map_or(setup, |_| "setup.tcl".to_owned()),
        "comp.out".to_owned(),
        "-json".to_owned(),
    ];
    request.env = [
        ("PDK_ROOT".to_owned(), pdk.root.clone()),
        ("PDK".to_owned(), pdk.name.clone()),
    ]
    .into();
    request.files = vec![
        (
            "layout.spice".to_owned(),
            report.layout_netlist.clone().into_bytes(),
        ),
        ("schematic.spice".to_owned(), spice.clone().into_bytes()),
    ];
    request
        .files
        .extend(own_setup.map(|s| ("setup.tcl".to_owned(), s.into_bytes())));
    request.outputs = vec!["comp.out".to_owned(), "comp.json".to_owned()];
    let out = host.run(&request)?;
    report.duration_ms += out.duration_ms;
    report.log.push_str(&out.log);
    report.report = out.text("comp.out").unwrap_or_default();
    judge(&mut report, &out.text("comp.json").unwrap_or_default());
    for name in unexplained(&spice, &report.layout_netlist, &setup_text) {
        if options
            .black_boxes
            .iter()
            .any(|b| b.eq_ignore_ascii_case(&name))
        {
            report
                .notes
                .push(format!("`{name}` was compared by its pins only, as asked"));
        } else {
            report.problems.push(format!(
                "`{name}` has no contents on one side or on both, so only its pins were compared; \
                 pass its netlist in `includes`, or name it in `black_boxes`"
            ));
        }
    }
    if !report.problems.is_empty() && report.status == LvsStatus::Match {
        report.status = LvsStatus::Incomplete;
    }
    Ok(report)
}

/// A Netgen set-up that adds to the PDK's own, for a PDK that needs it.
///
/// Newer IHP symbols write `mm_ok` on every device: whether the simulator may vary it in a mismatch
/// run. A drawing holds no such thing, but the PDK's set-up does not say so, and every device would
/// differ. Only that one property is left out; sizes and counts are compared as before.
fn own_setup(pdk: &Pdk, setup: &str) -> Result<Option<String>, VerifyError> {
    if !pdk.name.contains("sg13g2") {
        return Ok(None);
    }
    Ok(Some(format!(
        "source {}\n\
         foreach fs_side {{1 2}} {{\n\
         foreach fs_cell [cells list -all -circuit$fs_side] {{\n\
         catch {{property \"-circuit$fs_side $fs_cell\" delete mm_ok}}\n\
         }}\n}}\n",
        magic::tcl_word(setup)?
    )))
}

/// Fill in what Netgen found. The verdict and the list of differences have to agree.
fn judge(report: &mut LvsReport, json: &str) {
    let summary = netgen::parse_summary(&report.report);
    report.result = summary.text;
    for cell in summary.not_compared {
        report
            .notes
            .push(format!("Netgen did not compare the contents of `{cell}`"));
    }
    let details = match netgen::parse_details(json) {
        Ok(d) => d,
        Err(e) => {
            report.problems.push(format!(
                "Netgen's list of differences is missing or broken: {e}"
            ));
            netgen::Details::default()
        }
    };
    report.devices = SideCounts {
        layout: details.devices.0,
        schematic: details.devices.1,
    };
    report.nets = SideCounts {
        layout: details.nets.0,
        schematic: details.nets.1,
    };
    if summary.verdict == Verdict::Match {
        // Netgen dissolved these cells into the cell above, where everything then matched.
        let cells: BTreeSet<&str> = details
            .differences
            .iter()
            .map(|d| d.cell.as_str())
            .collect();
        for cell in cells {
            report.notes.push(format!(
                "cell `{cell}` differs on its own but matches as a part of the cell above it"
            ));
        }
    } else {
        report.difference_count = details.total;
        report.differences = details.differences;
    }
    report.status = match summary.verdict {
        Verdict::Mismatch => LvsStatus::Mismatch,
        Verdict::Unknown => {
            report.problems.push(if report.result.is_empty() {
                "Netgen ended without a result".to_owned()
            } else {
                "Netgen's result is not understood".to_owned()
            });
            LvsStatus::Incomplete
        }
        Verdict::Match => {
            let top_ok = details.top.is_some_and(|(l, s)| {
                l.eq_ignore_ascii_case(&report.layout_cell)
                    && s.eq_ignore_ascii_case(&report.schematic_cell)
            });
            if !top_ok {
                report
                    .problems
                    .push("the top cells were not compared with each other".to_owned());
            }
            if details.devices.0 == 0 || details.devices.1 == 0 {
                report
                    .problems
                    .push("there are no devices to compare".to_owned());
            }
            if report.problems.is_empty() {
                LvsStatus::Match
            } else {
                LvsStatus::Incomplete
            }
        }
    };
}

/// What Magic found in a layout.
pub(crate) struct Extracted {
    pub netlist: String,
    pub problems: Vec<String>,
    pub notes: Vec<String>,
    pub duration_ms: u64,
    pub log: String,
}

fn extract(
    host: &dyn ToolHost,
    source: &LayoutSource,
    pdk: &Pdk,
    cell: &str,
    timeout_ms: u64,
) -> Result<Extracted, VerifyError> {
    let load = magic::load_steps(source, pdk, cell, false)?;
    // Without `extract path`, Magic writes next to the cells, which may be the PDK's own folder.
    let steps = format!(
        "{load}file mkdir ext\nextract path ./ext\nextract all\n\
         ext2spice lvs\next2spice subcircuit top on\next2spice -p ./ext -o layout.spice\n"
    );
    let out = magic::run(host, source, pdk, &steps, &["layout.spice"], timeout_ms)?;
    Ok(extracted(&out, cell))
}

/// Check an extraction run that wrote `layout.spice`.
pub(crate) fn extracted(out: &crate::ToolOutput, cell: &str) -> Extracted {
    let mut found = magic::findings(out);
    let netlist = out.text("layout.spice").unwrap_or_default();
    if found.problems.is_empty() && !Names::of(&netlist).defined.contains(&key(cell)) {
        found.problems.push(format!(
            "Magic wrote no netlist for `{cell}`; does the layout have labels for its pins?"
        ));
    }
    Extracted {
        netlist,
        problems: found.problems,
        notes: found.notes,
        duration_ms: out.duration_ms,
        log: out.log.clone(),
    }
}

fn read_text(host: &dyn ToolHost, path: &str) -> Result<String, VerifyError> {
    Ok(String::from_utf8_lossy(&host.read_file(path, MAX_NETLIST)?).into_owned())
}

fn append(spice: &mut String, more: &str) -> Result<(), VerifyError> {
    if spice.len() + more.len() > MAX_NETLIST {
        return Err(VerifyError::Invalid(
            "the netlists are too large".to_owned(),
        ));
    }
    spice.push('\n');
    spice.push_str(more);
    spice.push('\n');
    Ok(())
}

/// SPICE names are the same in upper and lower case.
fn key(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// The first subcircuit of a netlist, which in ours is the top.
#[must_use]
pub fn first_subckt(spice: &str) -> Option<String> {
    subckt_names(spice).into_iter().next()
}

/// The subcircuits a netlist defines, in its own order.
#[must_use]
pub fn subckt_names(spice: &str) -> Vec<String> {
    spice
        .lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            words
                .next()
                .filter(|w| w.eq_ignore_ascii_case(".subckt"))
                .and_then(|_| words.next().map(str::to_owned))
        })
        .collect()
}

/// The subcircuits a netlist defines and those it uses.
#[derive(Debug, Default)]
pub(crate) struct Names {
    pub defined: BTreeSet<String>,
    pub used: BTreeSet<String>,
}

impl Names {
    pub(crate) fn of(spice: &str) -> Self {
        let mut names = Self::default();
        for line in cards(spice) {
            let mut words = line.split_whitespace();
            let first = words.next().unwrap_or_default().to_ascii_lowercase();
            if first == ".subckt" {
                names.defined.extend(words.next().map(key));
            } else if first.starts_with('x') {
                // The name is the last word before the parameters.
                let name = words
                    .take_while(|w| !w.contains('=') && !w.starts_with('$'))
                    .filter(|w| *w != "/")
                    .last();
                names.used.extend(name.map(key));
            }
        }
        names
    }

    fn missing(&self) -> impl Iterator<Item = &String> {
        self.used.difference(&self.defined)
    }
}

/// Lines with their `+` continuations joined, without comments.
pub(crate) fn cards(spice: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in spice.lines().map(str::trim) {
        if let Some(more) = line.strip_prefix('+') {
            if let Some(last) = out.last_mut() {
                last.push(' ');
                last.push_str(more);
            }
        } else if !line.is_empty() && !line.starts_with('*') {
            // `w = 1` and `w=1` mean the same.
            out.push(line.to_owned());
        }
    }
    for card in &mut out {
        while card.contains(" =") || card.contains("= ") {
            *card = card.replace(" =", "=").replace("= ", "=");
        }
    }
    out
}

/// Add the PDK's netlist of every cell library the schematic uses. Returns the files.
fn add_pdk_cells(
    host: &dyn ToolHost,
    pdk: &Pdk,
    setup: &str,
    spice: &mut String,
) -> Result<Vec<String>, VerifyError> {
    let mut missing: BTreeSet<String> = Names::of(spice)
        .missing()
        .filter(|n| !is_device(setup, n))
        .cloned()
        .collect();
    let mut files = Vec::new();
    for file in &pdk.cell_netlists {
        if missing.is_empty() {
            break;
        }
        let text = read_text(host, file)?;
        let defined = Names::of(&text).defined;
        if missing.iter().any(|m| defined.contains(m)) {
            append(spice, &text)?;
            missing.retain(|m| !defined.contains(m));
            files.push(file.clone());
        }
    }
    Ok(files)
}

/// Netgen's set-up file lists the devices of the technology, which have no contents by nature.
fn is_device(setup: &str, name: &str) -> bool {
    setup
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w.eq_ignore_ascii_case(name))
}

/// Cells used on either side whose contents are missing on either side, without the devices.
fn unexplained(schematic: &str, layout: &str, setup: &str) -> Vec<String> {
    let (s, l) = (Names::of(schematic), Names::of(layout));
    s.missing()
        .chain(l.missing())
        .filter(|n| !is_device(setup, n))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests;
