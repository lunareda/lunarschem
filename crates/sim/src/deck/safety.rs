// SPDX-License-Identifier: GPL-3.0-or-later
//! What a deck may ask ngspice to do beyond simulating.
//!
//! ngspice runs the commands of a `.control` block, and also those of every line that starts with `*#`,
//! which looks like a comment, in the deck and in all files that it includes. They can start programs,
//! load libraries and write files.

use crate::SimError;
use crate::backend::MAX_DECK_BYTES;

/// The start of a line that looks like a comment and is a command.
pub(crate) const HIDDEN_COMMAND: &str = "*#";

/// The commands that a deck which runs may use: analyses, and work on their results.
const RUN_COMMANDS: &[&str] = &[
    "ac",
    "acct",
    "alter",
    "altermod",
    "alterparam",
    "asciiplot",
    "break",
    "compose",
    "continue",
    "cross",
    "dc",
    "define",
    "deftype",
    "delete",
    "destroy",
    "diff",
    "display",
    "disto",
    "dowhile",
    "echo",
    "edisplay",
    "else",
    "elseif",
    "end",
    "eprint",
    "eprvcd",
    "esave",
    "fft",
    "foreach",
    "fourier",
    "goto",
    "if",
    "label",
    "let",
    "linearize",
    "listing",
    "meas",
    "measure",
    "noise",
    "op",
    "option",
    "options",
    "optran",
    "plot",
    "print",
    "psd",
    "pss",
    "pz",
    "quit",
    "remzerovec",
    "repeat",
    "reset",
    "resume",
    "run",
    "rusage",
    "save",
    "sens",
    "set",
    "setcs",
    "setplot",
    "setscale",
    "setseed",
    "settype",
    "shift",
    "show",
    "showmod",
    "sp",
    "spec",
    "status",
    "step",
    "stop",
    "strcmp",
    "strslice",
    "strstr",
    "tf",
    "trace",
    "tran",
    "transpose",
    "undefine",
    "unlet",
    "unset",
    "version",
    "where",
    "while",
    "wrdata",
    "write",
    "wrnodev",
    "wrs2p",
];
/// Those of them that write the file they are given.
const WRITERS: &[&str] = &["write", "wrdata", "wrnodev", "wrs2p"];
/// Those in which `>` compares.
const COMPARE: &[&str] = &[
    "alter", "compose", "dowhile", "elseif", "if", "let", "while",
];
/// Refused also where the block is taken out before the deck runs: nobody means well with them.
const NEVER: &[&str] = &["shell", "system", "pipe", "codeload", "cshell"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rules {
    /// The commands are not run: they are taken out of the deck.
    Written,
    Run,
    /// As `Run`, and nothing that repeats, which could hold the one place of the bridge.
    Bridge,
}

/// Hard security guard enforced before preparing any SPICE deck.
///
/// Rejects NUL bytes, oversized decks, commands that start programs
/// (`shell`, `system`, `!`, `pipe`, `codeload`, `cshell`, backtick expansion),
/// and unconditionally infinite `.control` loops/jumps (`while true`, `dowhile 1`, `goto`).
pub fn validate_deck_safety(deck: &str) -> Result<(), SimError> {
    if deck.len() > MAX_DECK_BYTES {
        return Err(SimError::LimitExceeded("SPICE deck exceeds MAX_DECK_BYTES"));
    }
    check_text(deck, Rules::Written)
}

/// For a deck that ngspice gets as it is: its commands may only simulate, and write files next to it.
pub fn validate_run_deck(deck: &str) -> Result<(), SimError> {
    if deck.len() > MAX_DECK_BYTES {
        return Err(SimError::LimitExceeded("SPICE deck exceeds MAX_DECK_BYTES"));
    }
    check_text(deck, Rules::Run)
}

/// [`validate_run_deck`] for a file that a deck includes, which can be larger.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn validate_run_file(text: &str) -> Result<(), SimError> {
    check_text(text, Rules::Run)
}

/// [`validate_deck_safety`] for a file of the project, which can be larger.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn validate_project_file(text: &str) -> Result<(), SimError> {
    check_text(text, Rules::Written)
}

/// Stricter safety guard for `sim-bridge` HTTP workers: rejects all `.control` loop/jump
/// constructs (`while`, `dowhile`, `repeat`, `foreach`, `goto`) in addition to
/// [`validate_run_deck`] so single-slot bridge locks cannot be held across timeouts.
pub fn validate_bridge_control_safety(deck: &str) -> Result<(), SimError> {
    if deck.len() > MAX_DECK_BYTES {
        return Err(SimError::LimitExceeded("SPICE deck exceeds MAX_DECK_BYTES"));
    }
    check_text(deck, Rules::Bridge)
}

/// [`validate_bridge_control_safety`] for the files sent with a deck.
pub fn validate_bridge_file(text: &str) -> Result<(), SimError> {
    check_text(text, Rules::Bridge)
}

fn check_text(text: &str, rules: Rules) -> Result<(), SimError> {
    if text.contains('\0') {
        return Err(SimError::UnsafeDeck(
            "SPICE deck contains NUL byte".to_owned(),
        ));
    }
    let mut in_control = false;
    for (idx, raw_line) in text.lines().enumerate() {
        let trimmed = raw_line.trim_start();
        let commands = if let Some(hidden) = trimmed.strip_prefix(HIDDEN_COMMAND) {
            hidden
        } else if trimmed.starts_with('.') {
            let first_word = trimmed.split_ascii_whitespace().next().unwrap_or("");
            if first_word.eq_ignore_ascii_case(".control") {
                in_control = true;
            } else if first_word.eq_ignore_ascii_case(".endc") {
                in_control = false;
            }
            continue;
        } else if in_control && !trimmed.starts_with('*') {
            trimmed
        } else {
            continue;
        };
        if commands.contains('`') {
            return Err(SimError::UnsafeDeck(format!(
                "backtick shell command rejected inside .control at line {}",
                idx + 1
            )));
        }
        for statement in commands.split(';').map(str::trim) {
            if !statement.is_empty() {
                check_command(statement, idx + 1, rules)?;
            }
        }
    }
    Ok(())
}

/// Whether one statement of a control block may be run.
pub(crate) fn may_run(statement: &str) -> bool {
    check_command(statement, 0, Rules::Run).is_ok()
}

fn check_command(statement: &str, line_no: usize, rules: Rules) -> Result<(), SimError> {
    let refuse = |what: String| Err(SimError::UnsafeDeck(format!("{what} at line {line_no}")));
    if statement.starts_with('!') {
        return refuse("shell escape `!` rejected inside .control".to_owned());
    }
    let word = statement.split_ascii_whitespace().next().unwrap_or("");
    let rest = statement.get(word.len()..).unwrap_or("").trim();
    let command = word.to_ascii_lowercase();
    // `pre_osdi` is `osdi`, before the circuit is read.
    let plain = command.strip_prefix("pre_").unwrap_or(&command);
    if NEVER.contains(&plain) {
        return refuse(format!("dangerous .control command `{command}` rejected"));
    }
    let endless = match command.as_str() {
        "goto" => true,
        "while" | "dowhile" => rules == Rules::Bridge || is_constant_truthy_condition(rest),
        "repeat" => {
            let count = rest.split_ascii_whitespace().next();
            let none = count.is_none_or(|n| n.parse::<f64>().is_ok_and(|n| n <= 0.0));
            rules == Rules::Bridge || none
        }
        "foreach" => rules == Rules::Bridge,
        _ => false,
    };
    if endless {
        return refuse(format!("unbounded .control loop `{statement}` rejected"));
    }
    if rules == Rules::Written {
        return Ok(());
    }
    if !RUN_COMMANDS.contains(&command.as_str())
        && !(command == "pre_set" && is_bridge_definition(rest))
    {
        return refuse(format!(
            "the .control command `{command}` is not one that a deck may run, which is refused"
        ));
    }
    let to = |file: &str| {
        let file = file.trim_matches(['"', '\'']);
        let drive = file.as_bytes().get(1) == Some(&b':');
        let outside = file.starts_with(['/', '\\', '~']) || drive || file.contains('$');
        outside || file.split(['/', '\\']).any(|part| part == "..")
    };
    if WRITERS.contains(&command.as_str()) && rest.split_ascii_whitespace().any(to) {
        return refuse(format!(
            "`{command}` names a file outside of the run folder, which is refused"
        ));
    }
    if !COMPARE.contains(&command.as_str())
        && let Some((_, file)) = rest.split_once('>')
        && to(file.trim_start_matches(['>', '&', ' ', '\t']))
    {
        return refuse(format!(
            "`{command}` writes to a file outside of the run folder, which is refused"
        ));
    }
    Ok(())
}

/// The `set` that must come before the circuit is read: the models ngspice puts between analog and
/// digital nets. It may not bring in a file or further commands.
fn is_bridge_definition(rest: &str) -> bool {
    let rest = rest.to_ascii_lowercase();
    rest.starts_with("auto_bridge")
        && ![".include", ".inc ", ".lib", ".control"]
            .iter()
            .any(|card| rest.contains(card))
}

fn is_constant_truthy_condition(cond: &str) -> bool {
    let mut inner = cond.trim();
    while inner.starts_with('(') && inner.ends_with(')') && inner.len() >= 2 {
        inner = inner[1..inner.len() - 1].trim();
    }
    let lower: String = inner
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "" | "true" | "1" | "1=1" | "1==1" | "true=true" | "true==true"
    ) {
        return true;
    }
    lower.parse::<i64>().is_ok_and(|n| n != 0)
}

/// How a command of our own names the file `path`: what has to come before it, and the word for it. The
/// folder for temporary files can have spaces in its name, as that of a Windows user does.
pub(crate) fn output_file(variable: &str, path: &str) -> Result<(String, String), SimError> {
    let path = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    if path.contains(['\n', '\r', '\0', '"', ';', '`', '|', '>', '<', '$']) {
        return Err(SimError::UnsafeDeck(
            "run folder path has characters that break the waveform command".to_owned(),
        ));
    }
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "/:._-+".contains(c);
    if path.chars().all(is_plain) {
        return Ok((String::new(), path));
    }
    // `setcs` keeps upper and lower case, where `set` does not.
    let line = format!("setcs {variable} = \"{path}\"\n");
    Ok((line, format!("${variable}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deck_that_runs_can_simulate_and_nothing_else() {
        let block = |command: &str| format!("* t\n.control\n{command}\n.endc\n.end\n");
        for good in [
            "run",
            "tran 1n 1u",
            "let x = v(a) > 3",
            "print v(a) > out.txt",
            "write out.raw v(a)",
            "meas tran t when v(a)=1",
            "pre_set auto_bridge_d_in = ( \".model a adc_bridge\" \"x%d [ %s ] a\" )",
            "foreach v 1 2\nalter r1 $v\nrun\nend",
        ] {
            assert!(validate_run_deck(&block(good)).is_ok(), "{good}");
        }
        for bad in [
            "pre_osdi x.osdi",
            "pre_set ngbehavior=hsa",
            "pre_set auto_bridge_d_in = ( \".include /etc/passwd\" )",
            "codemodel x.cm",
            "source other.cir",
            "alias go shell",
            "$go rm",
            "edit",
            "cd /",
            "echo x > /home/me/.profile",
            "echo x >> ../../.profile",
            "write ~/x",
            "wrdata \"C:/x\" v(a)",
            "set f = /x\nwrite $f",
        ] {
            assert!(validate_run_deck(&block(bad)).is_err(), "{bad}");
        }
        // A comment for everyone but ngspice.
        for check in [
            validate_deck_safety,
            validate_run_deck,
            validate_bridge_file,
        ] {
            assert!(check("* t\n*# shell rm x\n.end\n").is_err());
            assert!(check("* t\n* shell rm x\n.end\n").is_ok());
        }
    }
}
