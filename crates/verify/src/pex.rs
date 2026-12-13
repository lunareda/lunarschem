// SPDX-License-Identifier: GPL-3.0-or-later
//! Parasitic extraction: what the wires themselves add to the circuit.
//!
//! Every wire has a capacitance to its neighbours and a resistance along its length. Magic works them out
//! from the shapes, and the result takes the place of the schematic's subcircuit in a testbench.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::files::LayoutSource;
use crate::host::ToolHost;
use crate::lvs::{Extracted, cards, extracted};
use crate::{Pdk, VerifyError, magic};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PexReport {
    pub cell: String,
    /// False when `problems` says what is missing.
    pub complete: bool,
    /// Pins in the order of the extracted subcircuit.
    pub ports: Vec<String>,
    pub devices: usize,
    pub capacitors: usize,
    pub resistors: usize,
    /// All wire capacitors together, in femtofarads.
    pub total_capacitance_ff: f64,
    pub problems: Vec<String>,
    pub notes: Vec<String>,
    pub duration_ms: u64,
    #[serde(skip)]
    pub netlist: String,
    #[serde(skip)]
    pub log: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PexOptions {
    pub timeout_ms: u64,
    /// Wire resistance as well as capacitance. Slower, and only for nets where it matters.
    pub resistance: bool,
}

/// Extract the devices and wires of `cell` into one flat subcircuit.
///
/// # Errors
/// When Magic cannot start or runs out of time. A run that fails is an incomplete report.
pub fn run_pex(
    host: &dyn ToolHost,
    source: &LayoutSource,
    pdk: &Pdk,
    cell: &str,
    options: PexOptions,
) -> Result<PexReport, VerifyError> {
    let load = magic::load_steps(source, pdk, cell, false)?;
    let word = magic::tcl_word(cell)?;
    let resistance = if options.resistance {
        ("extract do resistance\n", "ext2spice extresist on\n")
    } else {
        ("", "")
    };
    // Flat, because the capacitance between a wire and the inside of a cell it crosses belongs to neither.
    let steps = format!(
        "{load}flatten fs_flat\nload fs_flat\ncellname delete {word}\ncellname rename fs_flat {word}\n\
         select top cell\nfile mkdir ext\nextract path ./ext\n{}extract all\n\
         ext2spice lvs\next2spice cthresh 0\n{}ext2spice subcircuit top on\n\
         ext2spice -p ./ext -o layout.spice\n",
        resistance.0, resistance.1
    );
    let out = magic::run(
        host,
        source,
        pdk,
        &steps,
        &["layout.spice"],
        options.timeout_ms,
    )?;
    Ok(report(extracted(&out, cell), cell, options.resistance))
}

fn report(found: Extracted, cell: &str, resistance: bool) -> PexReport {
    let mut r = PexReport {
        cell: cell.to_owned(),
        complete: false,
        ports: Vec::new(),
        devices: 0,
        capacitors: 0,
        resistors: 0,
        total_capacitance_ff: 0.0,
        problems: found.problems,
        notes: found.notes,
        duration_ms: found.duration_ms,
        netlist: found.netlist,
        log: found.log,
    };
    for card in cards(&r.netlist) {
        let words: Vec<&str> = card.split_whitespace().collect();
        let first = words.first().copied().unwrap_or_default();
        if first.eq_ignore_ascii_case(".subckt") {
            r.ports = words
                .iter()
                .skip(2)
                .take_while(|w| !w.contains('='))
                .map(|w| (*w).to_owned())
                .collect();
            continue;
        }
        // Wires are `R0 a b 12.5` and `C0 a b 1.2f`; a drawn resistor or capacitor is a device with a model.
        let value = (words.len() == 4)
            .then(|| words.get(3).and_then(|v| spice_number(v)))
            .flatten();
        match (first.chars().next().map(|c| c.to_ascii_lowercase()), value) {
            (Some('c'), Some(farad)) => {
                r.capacitors += 1;
                r.total_capacitance_ff += farad * 1e15;
            }
            (Some('r'), Some(_)) => r.resistors += 1,
            (Some('x' | 'm' | 'c' | 'r' | 'q' | 'd' | 'l'), _) => r.devices += 1,
            _ => {}
        }
    }
    if r.problems.is_empty() && r.devices == 0 {
        r.problems
            .push("no devices were found in the layout".to_owned());
    }
    if r.problems.is_empty() && resistance && r.resistors == 0 {
        r.notes
            .push("no wire had a resistance worth noting".to_owned());
    }
    r.complete = r.problems.is_empty();
    r
}

/// `1.2f` as 1.2e-15.
fn spice_number(text: &str) -> Option<f64> {
    let t = text.to_ascii_lowercase();
    let digits = t
        .find(|c: char| c.is_ascii_alphabetic() && c != 'e')
        .unwrap_or(t.len());
    let (number, unit) = t.split_at_checked(digits)?;
    let scale = match unit {
        "" => 1.0,
        u if u.starts_with("meg") => 1e6,
        u => match u.chars().next()? {
            'f' => 1e-15,
            'p' => 1e-12,
            'n' => 1e-9,
            'u' => 1e-6,
            'm' => 1e-3,
            'k' => 1e3,
            'g' => 1e9,
            _ => return None,
        },
    };
    let v = number.parse::<f64>().ok()? * scale;
    v.is_finite().then_some(v)
}

/// Is `cell` a subcircuit of this deck?
#[must_use]
pub fn has_subckt(deck: &str, cell: &str) -> bool {
    deck.lines()
        .filter_map(subckt_name)
        .any(|n| n.eq_ignore_ascii_case(cell))
}

fn subckt_name(line: &str) -> Option<&str> {
    let mut words = line.split_whitespace();
    words
        .next()
        .filter(|w| w.eq_ignore_ascii_case(".subckt"))
        .and_then(|_| words.next())
}

/// Put the extracted circuit in the place of subcircuit `cell` in `deck`.
///
/// The old header stays, so every instance in the deck still fits, and pins are joined by *name*: the
/// extracted subcircuit has its own pin order, and going by position would connect the wrong wires.
/// `port_map` names the schematic pin for layout pins that are called differently.
///
/// # Errors
/// When the deck does not use the cell, or a pin of one side has no partner on the other.
pub fn splice_extracted(
    deck: &str,
    pex: &PexReport,
    port_map: &BTreeMap<String, String>,
) -> Result<String, VerifyError> {
    let cell = pex.cell.to_ascii_lowercase();
    let lines: Vec<&str> = deck.lines().collect();
    let start = lines
        .iter()
        .position(|l| subckt_name(l).is_some_and(|n| n.to_ascii_lowercase() == cell))
        .ok_or_else(|| {
            VerifyError::Invalid(format!("the testbench does not use a cell `{}`", pex.cell))
        })?;
    let mut depth = 0usize;
    let mut end = None;
    for (i, l) in lines.iter().enumerate().skip(start) {
        let word = l
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if word == ".subckt" {
            depth += 1;
        } else if word == ".ends" {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                end = Some(i);
                break;
            }
        }
    }
    let end = end.ok_or_else(|| {
        VerifyError::Invalid(format!(
            "subcircuit `{}` has no .ends in the testbench",
            pex.cell
        ))
    })?;
    let header_end = (start + 1..end)
        .find(|i| {
            !lines
                .get(*i)
                .is_some_and(|l| l.trim_start().starts_with('+'))
        })
        .unwrap_or(end);
    let header = lines.get(start..header_end).unwrap_or(&[]).join("\n");
    let pins: Vec<String> = cards(&header)
        .first()
        .map(|c| {
            c.split_whitespace()
                .skip(2)
                .take_while(|w| !w.contains('=') && !w.eq_ignore_ascii_case("params:"))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    let mut unused: BTreeSet<String> = pins.iter().map(|p| p.to_ascii_lowercase()).collect();
    let mut nets = Vec::with_capacity(pex.ports.len());
    let mut unknown = Vec::new();
    for port in &pex.ports {
        let wanted = port_map
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(port))
            .map_or(port.as_str(), |(_, v)| v.as_str());
        match pins.iter().find(|p| p.eq_ignore_ascii_case(wanted)) {
            Some(pin) => {
                unused.remove(&pin.to_ascii_lowercase());
                nets.push(pin.clone());
            }
            None => unknown.push(port.clone()),
        }
    }
    if !unknown.is_empty() || !unused.is_empty() {
        return Err(VerifyError::Invalid(format!(
            "the pins of `{}` do not fit: only in the layout: {}; only in the schematic: {}. \
             Add the missing labels, or join them with `port_map`",
            pex.cell,
            names(&unknown),
            names(&unused.into_iter().collect::<Vec<_>>()),
        )));
    }

    let inner = format!("{}__layout", pex.cell);
    let mut out: Vec<String> = lines
        .get(..header_end)
        .unwrap_or(&[])
        .iter()
        .map(|l| (*l).to_owned())
        .collect();
    out.push("* the layout, with its wires".to_owned());
    out.push(format!("Xlayout {} {inner}", nets.join(" ")));
    out.push(".ends".to_owned());
    for line in pex.netlist.lines() {
        if subckt_name(line).is_some_and(|n| n.to_ascii_lowercase() == cell) {
            // Only the name changes; the pins follow in the same line or in `+` lines.
            let rest = line
                .trim_start()
                .get(".subckt".len()..)
                .map(str::trim_start)
                .and_then(|r| r.get(pex.cell.len()..))
                .unwrap_or_default();
            out.push(format!(".subckt {inner}{rest}"));
        } else if !line.trim().eq_ignore_ascii_case(".end") {
            out.push(line.to_owned());
        }
    }
    out.extend(
        lines
            .get(end + 1..)
            .unwrap_or(&[])
            .iter()
            .map(|l| (*l).to_owned()),
    );
    Ok(out.join("\n") + "\n")
}

fn names(list: &[String]) -> String {
    if list.is_empty() {
        "none".to_owned()
    } else {
        list.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUT: &str = "* NGSPICE file\n\n.subckt inv Y GND\n+ A VDD\nX0 Y A GND GND nfet w=1u l=0.1u\n\
        X1 Y A VDD VDD pfet w=2u l=0.1u\nR0 Y Y.t0 12.5\nC0 Y A 1.5f\nC1 Y GND 0.5f\n.ends\n\n.end\n";

    fn pex() -> PexReport {
        report(
            Extracted {
                netlist: LAYOUT.to_owned(),
                problems: Vec::new(),
                notes: Vec::new(),
                duration_ms: 0,
                log: String::new(),
            },
            "inv",
            true,
        )
    }

    #[test]
    fn the_layout_takes_the_place_of_the_cell_with_pins_joined_by_name() -> Result<(), VerifyError>
    {
        let pex = pex();
        assert_eq!((pex.devices, pex.resistors, pex.capacitors), (2, 1, 2));
        assert!((pex.total_capacitance_ff - 2.0).abs() < 1e-9);

        let deck = "x1 in out vdd 0 inv\n.subckt inv a y\n+ vdd gnd w=1\nM1 y a gnd gnd n\n.ends\n\
            .subckt other a\n.ends\n.end\n";
        let out = splice_extracted(deck, &pex, &BTreeMap::new())?;
        assert!(out.contains(".subckt inv a y\n+ vdd gnd w=1\n"), "{out}");
        assert!(out.contains("Xlayout y gnd a vdd inv__layout"), "{out}");
        assert!(
            out.contains(".subckt inv__layout Y GND\n+ A VDD\n"),
            "{out}"
        );
        assert!(
            !out.contains("M1 y a") && out.contains(".subckt other a"),
            "{out}"
        );
        assert_eq!(out.matches(".end\n").count(), 1);

        // Pins without a partner are an error, not a guess; `port_map` joins them.
        let renamed = deck
            .replace("gnd w=1", "vss w=1")
            .replace("gnd gnd", "vss vss");
        assert!(splice_extracted(&renamed, &pex, &BTreeMap::new()).is_err());
        let map = BTreeMap::from([("GND".to_owned(), "vss".to_owned())]);
        assert!(splice_extracted(&renamed, &pex, &map)?.contains("Xlayout y vss a vdd"));
        assert!(splice_extracted("x1 a b thing\n", &pex, &BTreeMap::new()).is_err());
        Ok(())
    }
}
