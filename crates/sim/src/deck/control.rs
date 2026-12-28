// SPDX-License-Identifier: GPL-3.0-or-later
//! Running a testbench's own `.control` block.
//!
//! ngspice writes no raw file for the analyses of a control block: the block's `write` commands
//! do. [`with_result_writes`] adds them to a block that has none, so that every analysis it runs,
//! each pass of a loop too, ends up in the results.

use super::cosim::insert_before_end;

/// The raw file the added `write` commands fill.
pub const RESULTS_FILE: &str = "lunarschem.raw";

/// The commands that leave a new plot to write.
const ANALYSES: &[&str] = &[
    "ac", "dc", "disto", "noise", "op", "pss", "pz", "run", "sens", "sp", "tf", "tran",
];

fn first_word(statement: &str) -> String {
    statement
        .split_ascii_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// The statements of the control blocks of `deck`.
fn control_statements(deck: &str) -> impl Iterator<Item = &str> {
    let mut control = false;
    deck.lines()
        .filter(move |line| {
            match first_word(line).as_str() {
                ".control" => control = true,
                ".endc" => control = false,
                _ => return control,
            }
            false
        })
        .flat_map(|line| line.split(';'))
}

/// The first analysis that a control block of `deck` runs, such as `ac dec 20 1 1G`.
#[must_use]
pub fn first_control_analysis(deck: &str) -> Option<&str> {
    control_statements(deck)
        .map(str::trim)
        .find(|s| ANALYSES.contains(&first_word(s).as_str()))
}

/// Whether a control block of `deck` runs an analysis, so the block is what has the results.
#[must_use]
pub fn control_runs_analyses(deck: &str) -> bool {
    first_control_analysis(deck).is_some()
}

/// Whether the control blocks change the circuit or repeat themselves, so that
/// [`analyses_as_cards`] would not simulate the same thing.
#[must_use]
pub fn control_changes_circuit(deck: &str) -> bool {
    let changing = [
        "alter",
        "altermod",
        "alterparam",
        "dowhile",
        "foreach",
        "if",
        "repeat",
        "reset",
        "while",
    ];
    control_statements(deck).any(|s| changing.contains(&first_word(s).as_str()))
}

/// `deck` with a `write` after each analysis of its control blocks, when the blocks write no
/// raw file of their own.
#[must_use]
pub fn with_result_writes(deck: &str) -> Option<String> {
    if control_statements(deck).any(|s| first_word(s) == "write") {
        return None;
    }
    let mut control = false;
    let mut out = String::with_capacity(deck.len());
    for line in deck.lines() {
        out.push_str(line);
        out.push('\n');
        match first_word(line).as_str() {
            ".control" => {
                control = true;
                out.push_str("set appendwrite\n");
            }
            ".endc" => control = false,
            _ if control
                && line
                    .split(';')
                    .any(|s| ANALYSES.contains(&first_word(s).as_str())) =>
            {
                // An empty vector, such as the current of a capacitor in an AC analysis, keeps
                // ngspice up to 42 from writing the others.
                out.push_str("remzerovec\nwrite ");
                out.push_str(RESULTS_FILE);
                out.push('\n');
            }
            _ => {}
        }
    }
    Some(out)
}

/// `deck` with a command that has ngspice write raw files in the binary form. Its start-up file may
/// ask for text, as the one of its Windows package does, and a live preview reads only binary. A
/// control block that sets the form itself still has the last word.
#[must_use]
pub fn with_binary_results(deck: &str) -> String {
    const SET: &str = "set filetype=binary\n";
    let mut asked = false;
    let mut out = String::with_capacity(deck.len() + SET.len() + 16);
    for line in deck.lines() {
        out.push_str(line);
        out.push('\n');
        if !asked && first_word(line) == ".control" {
            out.push_str(SET);
            asked = true;
        }
    }
    if asked {
        out
    } else {
        insert_before_end(deck, &format!(".control\n{SET}.endc\n"))
    }
}

/// The analyses of the control blocks as plain cards, without the blocks: what a live preview
/// can follow while the block itself writes only at the end of each analysis.
#[must_use]
pub fn analyses_as_cards(deck: &str) -> String {
    let mut control = false;
    let mut out = String::with_capacity(deck.len());
    for line in deck.lines() {
        match first_word(line).as_str() {
            ".control" => control = true,
            ".endc" => control = false,
            _ if control => {
                for statement in line.split(';').map(str::trim) {
                    let word = first_word(statement);
                    if word != "run" && ANALYSES.contains(&word.as_str()) || word == "save" {
                        out.push('.');
                        out.push_str(statement);
                        out.push('\n');
                    }
                }
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP: &str = "* t\n.control\nsave all\nwhile n < 3\n  alter r1 = 2k ; tran 1n 1u\nend\nop\n.endc\n.end\n";

    #[test]
    fn a_block_without_write_gets_one_after_each_analysis() {
        assert!(control_runs_analyses(LOOP) && control_changes_circuit(LOOP));
        let out = with_result_writes(LOOP).unwrap_or_default();
        assert!(out.contains(".control\nset appendwrite\n"), "{out}");
        assert!(
            out.contains("tran 1n 1u\nremzerovec\nwrite lunarschem.raw\nend\n"),
            "{out}"
        );
        assert!(
            out.contains("op\nremzerovec\nwrite lunarschem.raw\n.endc"),
            "{out}"
        );
        assert!(with_result_writes(&LOOP.replace("op\n", "write a.raw\n")).is_none());
        assert!(!control_runs_analyses("* t\n.control\nsave all\n.endc\n"));
        let cards = analyses_as_cards(LOOP);
        assert!(
            cards.contains(".save all\n.tran 1n 1u\n.op\n.end"),
            "{cards}"
        );
    }

    #[test]
    fn every_deck_asks_for_binary_results_once_and_a_block_can_still_ask_for_text() {
        assert_eq!(
            with_binary_results("* t\n.op\n.end\n"),
            "* t\n.op\n.control\nset filetype=binary\n.endc\n.end\n"
        );
        let own =
            "* t\n.CONTROL\nset filetype=ascii\nop\n.endc\n.control\ntran 1n 1u\n.endc\n.end\n";
        let expected = own.replacen(".CONTROL\n", ".CONTROL\nset filetype=binary\n", 1);
        assert_eq!(with_binary_results(own), expected);
    }
}
