// SPDX-License-Identifier: GPL-3.0-or-later
//! The results of a deck's own `.meas` statements.
//!
//! ngspice skips every `.meas` in batch mode when the raw file is named with `-r`. A deck
//! with `.meas` and one analysis is therefore run with a small control block instead, which
//! runs it, writes the raw file and quits ([`with_measure_capture`]); ngspice then prints
//! each result to its log, where [`parse_meas_results`] reads them back.

use std::collections::BTreeMap;

use crate::SimError;
use crate::cosim::{deck_has_control, insert_before_end};
use crate::safety::output_file;

/// Most `.meas` results read from one log.
const MAX_MEAS_RESULTS: usize = 4096;

/// The analysis cards ngspice runs. `write` in a control block keeps only the last plot,
/// so a deck with more than one is left to `-r`, which keeps them all.
const ANALYSIS_CARDS: [&str; 11] = [
    ".op", ".tran", ".ac", ".dc", ".noise", ".tf", ".pz", ".disto", ".sens", ".sp", ".pss",
];

fn first_word(line: &str) -> Option<String> {
    line.split_ascii_whitespace()
        .next()
        .map(str::to_ascii_lowercase)
}

/// Whether `deck` has a `.meas` (or `.measure`) statement.
#[must_use]
pub fn deck_has_measures(deck: &str) -> bool {
    deck.lines()
        .filter_map(first_word)
        .any(|w| w == ".meas" || w == ".measure")
}

/// `deck` with a control block that runs it, writes `raw_path` and quits, when it has
/// `.meas` statements, exactly one analysis and no control block of its own; `None` when it
/// should run as before, with `-r`.
///
/// # Errors
/// [`SimError::UnsafeDeck`] when `raw_path` has characters that would break the command.
pub fn with_measure_capture(deck: &str, raw_path: &str) -> Result<Option<String>, SimError> {
    if !deck_has_measures(deck) || deck_has_control(deck) {
        return Ok(None);
    }
    let analyses = deck
        .lines()
        .filter_map(first_word)
        .filter(|w| ANALYSIS_CARDS.contains(&w.as_str()))
        .count();
    if analyses != 1 {
        return Ok(None);
    }
    let (set_raw, raw) = output_file("lunarschem_raw", raw_path)?;
    // `quit` ends the run here: without it, batch mode runs the circuit a second time.
    let control = format!(".control\n{set_raw}run\nwrite {raw}\nquit\n.endc\n");
    Ok(Some(insert_before_end(deck, &control)))
}

/// What ngspice says when `write` saved nothing: one of the saved vectors, such as a current
/// `savecurrents` asked of a device that has none, has no values.
pub const NOTHING_WRITTEN: &str = "no writable vector found";

/// What ngspice up to 42 says instead, and only that.
pub const EMPTY_VECTOR: &str = "is not available or has zero length";

/// `deck` with `remzerovec` before each `write` of its control blocks, for a run that wrote
/// nothing. `None` when there is no such `write`.
#[must_use]
pub fn without_empty_vectors(deck: &str) -> Option<String> {
    let mut control = false;
    let mut changed = false;
    let mut out = String::with_capacity(deck.len());
    for line in deck.lines() {
        match first_word(line).as_deref() {
            Some(".control") => control = true,
            Some(".endc") => control = false,
            Some("write") if control => {
                out.push_str("remzerovec\n");
                changed = true;
            }
            _ => {}
        }
        out.push_str(line);
        out.push('\n');
    }
    changed.then_some(out)
}

/// The `.meas` results in an ngspice log, by lower-case name: the value, or `None` for a
/// measurement ngspice reports as failed. Lines outside a "Measurements for ..." section
/// are not read, so other `name = value` output is not taken for a result.
#[must_use]
pub fn parse_meas_results(log: &str) -> BTreeMap<String, Option<f64>> {
    let mut out = BTreeMap::new();
    let mut in_section = false;
    for line in log.lines() {
        if out.len() >= MAX_MEAS_RESULTS {
            break;
        }
        let trimmed = line.trim();
        if trimmed.starts_with("Measurements for ") {
            in_section = true;
            continue;
        }
        // `.meas tran name ... failed!`, after the error that says why.
        if let Some(rest) = trimmed.strip_suffix("failed!")
            && let Some(name) = failed_meas_name(rest)
        {
            out.insert(name, None);
            continue;
        }
        if !in_section {
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("Error") || trimmed.starts_with("Warning") {
            continue;
        }
        match parse_result_line(trimmed) {
            Some((name, value)) => {
                out.insert(name, value);
            }
            None => in_section = false,
        }
    }
    out
}

/// `name = 1.2e-03 at= ...` as `(name, Some(value))`, `name = failed` as `(name, None)`.
fn parse_result_line(line: &str) -> Option<(String, Option<f64>)> {
    let (name, rest) = line.split_once('=')?;
    let name = name.trim();
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '[' | ']'))
    {
        return None;
    }
    let first = rest.split_ascii_whitespace().next()?;
    let value = if first.eq_ignore_ascii_case("failed") {
        None
    } else {
        Some(first.parse::<f64>().ok().filter(|v| v.is_finite())?)
    };
    Some((name.to_ascii_lowercase(), value))
}

fn failed_meas_name(statement: &str) -> Option<String> {
    let mut words = statement.split_ascii_whitespace();
    let card = words.next()?.to_ascii_lowercase();
    if card != ".meas" && card != ".measure" {
        return None;
    }
    let _analysis = words.next()?;
    words.next().map(str::to_ascii_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Log text as ngspice 47 prints it for a transient run with one failed measurement.
    const TRAN_LOG: &str = "No. of Data Rows : 338
  Measurements for Transient Analysis

Error: measure  trise  trig(TARG) : out of interval
 .meas tran trise trig v(out) val=0.1 rise=1 targ v(out) val=0.9 rise=1 failed!
vmax                =  7.17666e-01 at=  3.00000e-06
twice               =   failed

Total analysis time (seconds) = 0.000904104
";

    #[test]
    fn results_and_failures_are_read_from_the_log() {
        let got = parse_meas_results(TRAN_LOG);
        assert_eq!(got.get("vmax"), Some(&Some(0.717_666)));
        assert_eq!(got.get("trise"), Some(&None));
        assert_eq!(got.get("twice"), Some(&None));
        // The line after the section is not a result.
        assert!(!got.contains_key("total analysis time (seconds)"));
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn names_outside_a_measurement_section_are_ignored() {
        let log =
            "gain = 5\n  Measurements for AC Analysis\n\nGDC = -1.71453e-08\nf3db = 1.58780e+05\n";
        let got = parse_meas_results(log);
        assert_eq!(got.get("gdc"), Some(&Some(-1.714_53e-8)));
        assert_eq!(got.get("f3db"), Some(&Some(158_780.0)));
        assert!(!got.contains_key("gain"));
    }

    #[test]
    fn a_retried_deck_drops_empty_vectors_before_each_write() {
        let deck = "* t\n.control\nrun\nwrite a.raw\n.endc\n.end\n";
        let got = without_empty_vectors(deck).unwrap_or_default();
        assert!(got.contains("run\nremzerovec\nwrite a.raw\n"), "{got}");
        assert!(without_empty_vectors("* t\n.tran 1n 1u\n.end\n").is_none());
    }

    #[test]
    fn a_deck_with_measures_and_one_analysis_writes_its_raw_file_itself() -> Result<(), SimError> {
        let deck = "* t\nR1 a 0 1k\n.tran 1n 1u\n.meas tran vmax MAX v(a)\n.end\n";
        let got = with_measure_capture(deck, "/run/out.raw")?
            .ok_or(SimError::UnsafeDeck("expected a control block".to_owned()))?;
        assert!(got.contains(".control\nrun\nwrite /run/out.raw\nquit\n.endc\n.end\n"));
        assert!(got.starts_with("* t\nR1 a 0 1k\n.tran 1n 1u\n"));
        Ok(())
    }

    #[test]
    fn other_decks_keep_running_with_the_raw_flag() -> Result<(), SimError> {
        let none = "* t\nR1 a 0 1k\n.tran 1n 1u\n.end\n";
        let two = "* t\n.tran 1n 1u\n.ac dec 10 1 1g\n.meas tran x MAX v(a)\n.end\n";
        let control = "* t\n.tran 1n 1u\n.meas tran x MAX v(a)\n.control\nrun\n.endc\n.end\n";
        for deck in [none, two, control] {
            assert_eq!(with_measure_capture(deck, "/run/out.raw")?, None, "{deck}");
        }
        assert!(
            with_measure_capture(
                "* t\n.tran 1n 1u\n.meas tran x MAX v(a)\n.end\n",
                "/run$dir/out.raw"
            )
            .is_err()
        );
        Ok(())
    }
}
