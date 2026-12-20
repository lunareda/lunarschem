// SPDX-License-Identifier: GPL-3.0-or-later
//! Layout versus schematic with the PDK's own KLayout deck.
//!
//! Here one program does both halves: KLayout finds the devices in the shapes and compares them with our
//! netlist. It knows devices Magic does not extract, such as the n-well resistor of GF180MCU.
//!
//! The decks disagree on how to end: one fails on a mismatch, the others report success. So a match needs
//! three witnesses that agree: the exit code, the deck's closing words and every single pair in the report.

use std::collections::BTreeMap;

use super::{
    LvsOptions, LvsReport, LvsStatus, SchematicNetlist, SideCounts, add_pdk_cells, append,
    deck_netlist::DeckNetlist, read_text,
};
use crate::drc::klayout_errors;
use crate::files::{LayoutFormat, LayoutSource};
use crate::host::{RUN_DIR, Tool, ToolHost, ToolOutput, ToolRequest};
use crate::lvsdb::{Circuit, CircuitPair, LvsDb, Pair, PairStatus, Part, parse_lvsdb};
use crate::netgen::{Details, DifferenceKind};
use crate::{Pdk, VerifyError};

const REPORT: &str = "report.lvsdb";
const LAYOUT_NETLIST: &str = "layout.cir";
/// Hints of KLayout shown as notes; a bad layout gives thousands.
const MAX_HINTS: usize = 20;

/// The GF180 deck logs its memory use through `pmap`, a Linux program, and stops where there is none.
/// This gives it an empty answer instead.
const PMAP_STAND_IN: &str = r#"module Kernel
  alias_method :ferroschem_shell, :`
  def `(command)
    found = ferroschem_shell(command)
    command.start_with?("pmap ") && found.strip.empty? ? " total                0K" : found
  end
end
"#;

/// Compare `cell` of a GDSII layout with a schematic netlist through the PDK's KLayout deck.
///
/// # Errors
/// When the run cannot start or runs out of time. A run that fails is an incomplete report.
pub fn run_klayout_lvs(
    host: &dyn ToolHost,
    source: &LayoutSource,
    pdk: &Pdk,
    cell: &str,
    schematic: SchematicNetlist<'_>,
    options: &LvsOptions,
) -> Result<LvsReport, VerifyError> {
    source.require_uncompressed()?;
    if source.format != LayoutFormat::Gds {
        return Err(VerifyError::Invalid(
            "the KLayout decks compare GDSII files; use Netgen for a .mag layout".to_owned(),
        ));
    }
    let deck = pdk.klayout_lvs.clone().ok_or_else(|| {
        VerifyError::Invalid(format!("PDK `{}` has no KLayout LVS deck", pdk.name))
    })?;
    let mut report = LvsReport::new(Tool::Klayout, cell, &schematic);
    let mut spice = schematic.checked()?;
    for file in &options.includes {
        append(&mut spice, &read_text(host, file)?)?;
    }
    let setup = match &pdk.netgen_setup {
        Some(file) => read_text(host, file)?,
        None => String::new(),
    };
    for file in add_pdk_cells(host, pdk, &setup, &mut spice)? {
        report.notes.push(format!("cells taken from {file}"));
    }
    let mut netlist = DeckNetlist::new(&spice, schematic.cell);
    if netlist.name_top_as(schematic.cell, cell) {
        report.notes.push(format!(
            "the schematic cell `{}` was compared with the layout cell `{cell}`",
            schematic.cell
        ));
    }
    if netlist.joined > 0 {
        report.notes.push(format!(
            "{} sources of 0 V were taken as plain wires",
            netlist.joined
        ));
    }
    report.problems.clone_from(&netlist.problems);

    let mut request = ToolRequest::new(Tool::Klayout);
    request.timeout_ms = options.timeout_ms;
    request.args = vec!["-b".to_owned()];
    if pdk.name.starts_with("gf180mcu") {
        request.args.push("-rm".to_owned());
        request.args.push(format!("{RUN_DIR}/pmap.rb"));
        request
            .files
            .push(("pmap.rb".to_owned(), PMAP_STAND_IN.as_bytes().to_vec()));
    }
    request.args.extend(["-r".to_owned(), deck]);
    let mut vars = deck_variables(pdk, cell, &netlist);
    vars.extend(options.deck_options.clone());
    for (name, value) in &vars {
        request.args.push("-rd".to_owned());
        request.args.push(format!("{name}={value}"));
    }
    request.env = [
        ("PDK_ROOT".to_owned(), pdk.root.clone()),
        ("PDK".to_owned(), pdk.name.clone()),
    ]
    .into();
    request.links = vec![("design.gds".to_owned(), source.path.clone())];
    request.files.push((
        "schematic.spice".to_owned(),
        netlist.text.clone().into_bytes(),
    ));
    request.outputs = vec![REPORT.to_owned(), LAYOUT_NETLIST.to_owned()];
    let out = host.run(&request)?;
    judge(&mut report, &out, &netlist, &options.black_boxes);
    Ok(report)
}

/// What the decks have to be told. They name the same things differently; a variable a deck does not
/// know is ignored.
fn deck_variables(pdk: &Pdk, cell: &str, netlist: &DeckNetlist) -> BTreeMap<String, String> {
    let mut vars: BTreeMap<String, String> = [
        ("input", format!("{RUN_DIR}/design.gds")),
        ("schematic", format!("{RUN_DIR}/schematic.spice")),
        ("report", format!("{RUN_DIR}/{REPORT}")),
        ("target_netlist", format!("{RUN_DIR}/{LAYOUT_NETLIST}")),
        ("log", format!("{RUN_DIR}/deck.log")),
        ("topcell", cell.to_owned()),
        ("top_cell", cell.to_owned()),
        // Cell by cell. In `flat` mode the names of nets inside the cells end up on the pins.
        ("run_mode", "deep".to_owned()),
        ("top_lvl_pins", "true".to_owned()),
        ("combine", "true".to_owned()),
    ]
    .map(|(k, v)| (k.to_owned(), v))
    .into();
    let mut set = |pairs: &[(&str, &str)]| {
        vars.extend(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        );
    };
    if pdk.name.starts_with("sky130") {
        // The symbols write `X` in front of devices and sizes in micrometres without a unit.
        set(&[
            ("convert_subckts", "true"),
            ("schematic_simplify", "true"),
            ("scale", "true"),
        ]);
    } else if let Some(variant) = pdk.name.strip_prefix("gf180mcu") {
        // The variants differ in their metal layers; the deck's default is none of them.
        let (top, level, mim) = match variant {
            "A" => ("30K", "3LM", "A"),
            "B" => ("11K", "4LM", "B"),
            "C" => ("9K", "5LM", "B"),
            _ => ("11K", "5LM", "B"),
        };
        set(&[
            ("metal_top", top),
            ("metal_level", level),
            ("mim_option", mim),
            ("poly_res", "1k"),
            ("mim_cap", "2"),
            ("schematic_translate", "true"),
        ]);
    } else if pdk.name.contains("sg13g2") && !netlist.uses(&["ptap1", "ntap1"]) {
        // The deck makes a resistor of every labelled well contact. Without one in the schematic they
        // are plain contacts, as for Netgen.
        set(&[("disable_tap_extraction", "true")]);
    }
    vars
}

/// The deck's closing words, if it came that far.
fn closing_words(log: &str) -> Option<(bool, String)> {
    log.lines().rev().find_map(|line| {
        let equal = line.contains("Netlists match");
        let differ = line.contains("Netlists don't match");
        (equal || differ).then(|| {
            let words = if equal {
                "Netlists match."
            } else {
                "Netlists don't match."
            };
            (equal, words.to_owned())
        })
    })
}

fn judge(report: &mut LvsReport, out: &ToolOutput, netlist: &DeckNetlist, black_boxes: &[String]) {
    report.duration_ms = out.duration_ms;
    report.log.clone_from(&out.log);
    report.layout_netlist = out.text(LAYOUT_NETLIST).unwrap_or_default();
    report.report = out.text(REPORT).unwrap_or_default();
    let words = closing_words(&out.log);
    report.result = words.clone().map(|(_, w)| w).unwrap_or_default();
    let db = if report.report.is_empty() {
        Err("KLayout wrote no report".to_owned())
    } else {
        parse_lvsdb(&report.report).map_err(|e| e.to_string())
    };
    // It holds every shape of the layout again, so it is not kept for the log.
    report.report.clear();
    let db = match db {
        Ok(db) => db,
        Err(e) => {
            report.problems.push(e);
            report.problems.extend(klayout_errors(&out.log));
            return;
        }
    };
    let mut found = Details::default();
    for pair in &db.pairs {
        differences(&mut found, &db, pair, netlist);
    }
    let top = db.pairs.iter().find(|p| {
        let is = |side: &Option<String>, name: &str| {
            side.as_ref().is_some_and(|s| s.eq_ignore_ascii_case(name))
        };
        let schematic = p.schematic.as_ref().map(|s| netlist.cell_name(s));
        is(&p.layout, &report.layout_cell) && is(&schematic, &report.schematic_cell)
    });
    let parts = |circuits: &BTreeMap<String, Circuit>, name: Option<&String>| {
        name.and_then(|n| circuits.get(n))
            .map_or(0, |c| (c.devices.len() + c.cells.len()) as u64)
    };
    let devices = (
        parts(&db.layout, top.and_then(|t| t.layout.as_ref())),
        parts(&db.schematic, top.and_then(|t| t.schematic.as_ref())),
    );
    // Only nets that were compared: a layout has thousands of loose pieces, such as fill shapes.
    let nets = |side: fn(&Pair) -> Option<u64>| {
        top.map_or(0, |t| t.nets.iter().filter_map(side).count() as u64)
    };
    report.devices = SideCounts {
        layout: devices.0,
        schematic: devices.1,
    };
    report.nets = SideCounts {
        layout: nets(|p| p.layout),
        schematic: nets(|p| p.schematic),
    };
    let hints = db.pairs.iter().flat_map(|p| &p.hints).chain(&db.warnings);
    report
        .notes
        .extend(hints.take(MAX_HINTS).map(|h| format!("KLayout: {h}")));
    // KLayout leaves cells without contents out of the comparison and says nothing.
    for name in netlist.without_contents(&db.schematic_devices) {
        if black_boxes.iter().any(|b| b.eq_ignore_ascii_case(&name)) {
            report
                .notes
                .push(format!("`{name}` was not compared, as asked"));
        } else {
            report.problems.push(format!(
                "`{name}` has no contents in the schematic's netlist, so it was not compared; \
                 pass its netlist in `includes`, or name it in `black_boxes`"
            ));
        }
    }

    report.problems.extend(db.errors.iter().cloned());
    if found.total > 0 {
        let top = netlist.cell_name(&report.schematic_cell);
        if found.differences.iter().all(|d| d.cell != top) {
            report.notes.push(
                "only cells inside the top cell differ. KLayout compares every cell on its own, so one \
                 whose wires join in the cell above it counts as different; Netgen takes such a cell apart"
                    .to_owned(),
            );
        }
        report.status = LvsStatus::Mismatch;
        report.difference_count = found.total;
        report.differences = found.differences;
        return;
    }
    if out.exit_code != Some(0) {
        report.problems.push(match out.exit_code {
            Some(code) => format!("KLayout ended with exit code {code}"),
            None => "KLayout crashed".to_owned(),
        });
        report.problems.extend(klayout_errors(&out.log));
    }
    if !words.is_some_and(|(equal, _)| equal) {
        report
            .problems
            .push("the deck did not say that the netlists match".to_owned());
    }
    if !top.is_some_and(|t| t.status == PairStatus::Equal) {
        report
            .problems
            .push("the top cells were not compared with each other".to_owned());
    }
    if db.pairs.iter().any(|p| p.status != PairStatus::Equal) {
        report
            .problems
            .push("some cells were not compared".to_owned());
    }
    if devices.0 == 0 || devices.1 == 0 {
        report
            .problems
            .push("there are no devices to compare".to_owned());
    }
    if report.problems.is_empty() {
        report.status = LvsStatus::Match;
    }
}

/// The differences inside one pair of cells, in the same form as Netgen's.
fn differences(found: &mut Details, db: &LvsDb, pair: &CircuitPair, netlist: &DeckNetlist) {
    let empty = Circuit::default();
    let layout = pair.layout.as_ref().and_then(|n| db.layout.get(n));
    let schematic = pair.schematic.as_ref().and_then(|n| db.schematic.get(n));
    let (l, s) = (layout.unwrap_or(&empty), schematic.unwrap_or(&empty));
    let schematic_cell = pair.schematic.clone().unwrap_or_default();
    let cell = match (&pair.schematic, &pair.layout) {
        (Some(s), _) => netlist.cell_name(s),
        (None, Some(l)) => l.clone(),
        (None, None) => String::new(),
    };
    let before = found.total;
    let differs = |p: &&Pair| p.status == PairStatus::Different;

    // Parts first: a wrong size also marks every net at that part.
    let devices = pair.devices.iter().map(|p| (p, &l.devices, &s.devices));
    let cells = pair.cells.iter().map(|p| (p, &l.cells, &s.cells));
    for (p, l, s) in devices.chain(cells) {
        // A warning on a device is a wrong size. On a net it only says that another choice was as good.
        if !matches!(p.status, PairStatus::Different | PairStatus::Warning) {
            continue;
        }
        let a = p.layout.and_then(|id| l.get(&id));
        let b = p.schematic.and_then(|id| s.get(&id));
        let sizes = match (a, b) {
            (Some(a), Some(b)) => sizes(a, b),
            _ => String::new(),
        };
        let is_size = !sizes.is_empty();
        let detail = if is_size || a.is_none() || b.is_none() {
            sizes
        } else {
            "connected to other nets, or another model".to_owned()
        };
        found.push(
            &cell,
            if is_size {
                DifferenceKind::Property
            } else {
                DifferenceKind::Device
            },
            p.layout.zip(a).map(
                |(id, a)| match a.name.as_deref().filter(|n| !n.is_empty()) {
                    Some(n) => format!("{}:{n}", a.class),
                    None => format!("{}:${id}", a.class),
                },
            ),
            p.schematic.zip(b).map(|(id, b)| {
                let name = b.name.clone().unwrap_or_else(|| format!("${id}"));
                netlist.part_name(&schematic_cell, &b.class, &name)
            }),
            detail,
        );
    }
    let net = |c: &Circuit, id: u64| {
        c.nets
            .get(&id)
            .cloned()
            .flatten()
            .unwrap_or_else(|| format!("${id}"))
    };
    for p in pair.nets.iter().filter(differs) {
        found.push(
            &cell,
            DifferenceKind::Net,
            p.layout.map(|id| net(l, id)),
            p.schematic
                .map(|id| netlist.net_name(&schematic_cell, &net(s, id))),
            String::new(),
        );
    }
    if found.total > before {
        return;
    }
    // With different nets, the pins differ as a consequence. Only on their own are they news.
    let pin = |pins: &[Option<String>], id: u64| {
        usize::try_from(id)
            .ok()
            .and_then(|i| pins.get(i).cloned().flatten())
            .unwrap_or_else(|| format!("${id}"))
    };
    for p in pair.pins.iter().filter(differs) {
        found.push(
            &cell,
            DifferenceKind::Pin,
            p.layout.map(|id| pin(&l.pins, id)),
            p.schematic
                .map(|id| netlist.net_name(&schematic_cell, &pin(&s.pins, id))),
            String::new(),
        );
    }
    if found.total > before {
        return;
    }
    if pair.status == PairStatus::Skipped {
        // A cell inside it differs, and that one is in the list.
        return;
    }
    for error in &pair.errors {
        // `Port mismatch 'a' vs. 'b'`: the drawing's label is not the schematic's pin.
        let names: Vec<&str> = error.split('\'').collect();
        let (layout, schematic) = match names.as_slice() {
            [text, a, _, b, _] if text.starts_with("Port mismatch") => (
                (*a).to_owned(),
                Some(netlist.net_name(&schematic_cell, b)).filter(|b| !b.is_empty()),
            ),
            _ => (cell.clone(), None),
        };
        found.push(
            &cell,
            DifferenceKind::Pin,
            Some(layout),
            schematic,
            error.clone(),
        );
    }
    if found.total == before && pair.status == PairStatus::Different {
        found.push(
            &cell,
            DifferenceKind::Device,
            pair.layout.clone(),
            pair.schematic.as_deref().map(|s| netlist.cell_name(s)),
            "KLayout gives no details".to_owned(),
        );
    }
}

/// The parameters that are not the same.
fn sizes(a: &Part, b: &Part) -> String {
    let other = |name: &str| {
        b.parameters
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| *v)
    };
    let list: Vec<String> = a
        .parameters
        .iter()
        .filter_map(|(name, x)| Some((name, *x, other(name)?)))
        .filter(|(name, _, y)| match name.to_ascii_uppercase().as_str() {
            // Measured around source and drain in the layout; the decks do not compare them.
            "AS" | "AD" | "PS" | "PD" => false,
            // Follow from the size, and a schematic often leaves them out.
            "R" | "C" | "A" | "P" => *y != 0.0,
            _ => true,
        })
        .filter(|(_, x, y)| (x - y).abs() > 1e-6 * x.abs().max(y.abs()))
        .map(|(name, x, y)| format!("{name}: layout {x}, schematic {y}"))
        .collect();
    list.join("; ")
}
