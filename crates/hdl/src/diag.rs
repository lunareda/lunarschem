// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads the error and warning lines each simulator prints into one shape.
//!
//! Every simulator reports problems in its own words:
//!
//! ```text
//! counter.v:12: syntax error                         (Icarus Verilog)
//! %Warning-WIDTH: counter.v:12:9: Operator ASSIGN ... (Verilator)
//! counter.vhd:12:5:error: missing ";"                 (GHDL)
//! ```
//!
//! The UI wants one list it can show and jump from, so each line becomes a
//! [`Diagnostic`] with a file, line, column, severity and message. Lines that are not
//! diagnostics (progress, the source line a simulator echoes) are skipped.

use serde::{Deserialize, Serialize};

/// Most diagnostics kept from one log, so a flood of warnings stays bounded.
pub const MAX_DIAGNOSTICS: usize = 1000;
/// Longest message kept, in bytes.
const MAX_MESSAGE_BYTES: usize = 2000;

/// Which simulator printed the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Simulator {
    Icarus,
    Verilator,
    Ghdl,
}

impl Simulator {
    /// The name used in `ferroschem.toml` and in commands.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Icarus => "icarus",
            Self::Verilator => "verilator",
            Self::Ghdl => "ghdl",
        }
    }

    /// Parse a name from `ferroschem.toml` or a command.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id.to_ascii_lowercase().as_str() {
            "icarus" | "iverilog" => Some(Self::Icarus),
            "verilator" => Some(Self::Verilator),
            "ghdl" => Some(Self::Ghdl),
            _ => None,
        }
    }
}

/// How serious a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Note,
}

/// One problem a simulator reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub file: Option<String>,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub severity: Severity,
    pub message: String,
    /// The simulator's own code for the message, such as Verilator's `WIDTH`.
    pub code: Option<String>,
}

/// Read every diagnostic in `log`.
#[must_use]
pub fn parse_diagnostics(simulator: Simulator, log: &str) -> Vec<Diagnostic> {
    let parse: fn(&str) -> Option<Diagnostic> = match simulator {
        Simulator::Icarus => parse_icarus_line,
        Simulator::Verilator => parse_verilator_line,
        Simulator::Ghdl => parse_ghdl_line,
    };
    log.lines()
        .filter_map(parse)
        .take(MAX_DIAGNOSTICS)
        .collect()
}

/// The last line a failed tool wrote, as an error without a place. Lines starting with `$` are the
/// commands themselves.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn last_words(log: &str) -> Option<Diagnostic> {
    let line = log
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .filter(|l| !l.starts_with("$ "))?;
    Some(Diagnostic {
        file: None,
        line: None,
        column: None,
        severity: Severity::Error,
        message: cap(line),
        code: None,
    })
}

/// `file:line: error: message`, `file:line: warning: message`, `file:line: syntax error`, and
/// `error: message` with no place, as for a root module that is not found. A running testbench's
/// `$error` and its kin come as `ERROR: file:line: message`.
fn parse_icarus_line(line: &str) -> Option<Diagnostic> {
    const TASKS: [(&str, Severity); 4] = [
        ("FATAL: ", Severity::Error),
        ("ERROR: ", Severity::Error),
        ("WARNING: ", Severity::Warning),
        ("INFO: ", Severity::Note),
    ];
    let mut tasks = TASKS.iter();
    if let Some((rest, severity)) = tasks.find_map(|(p, s)| Some((line.strip_prefix(p)?, *s)))
        && let Some((file, rest)) = split_location(rest)
        && let Some((line_no, message)) = take_number(rest)
    {
        let message = message.trim_start_matches(':').trim();
        return Some(diagnostic(file, line_no, None, severity, message, None));
    }
    let Some((file, rest)) = split_location(line) else {
        let (severity, message) = if let Some(m) = line.strip_prefix("error:") {
            (Severity::Error, m)
        } else {
            (Severity::Warning, line.strip_prefix("warning:")?)
        };
        return Some(Diagnostic {
            file: None,
            line: None,
            column: None,
            severity,
            message: cap(message.trim()),
            code: None,
        });
    };
    let (line_no, rest) = take_number(rest)?;
    let rest = rest.strip_prefix(':')?.trim();
    let (severity, message) = if let Some(m) = strip_word(rest, "error") {
        (Severity::Error, m)
    } else if let Some(m) = strip_word(rest, "warning") {
        (Severity::Warning, m)
    } else if let Some(m) = strip_word(rest, "sorry") {
        (Severity::Error, m)
    } else if rest.starts_with(':') || rest.starts_with("...") {
        (Severity::Note, rest.trim_start_matches(':').trim())
    } else if rest.contains("error") {
        (Severity::Error, rest)
    } else {
        return None;
    };
    Some(diagnostic(file, line_no, None, severity, message, None))
}

/// `%Error: file:line:col: message` or `%Warning-CODE: file:line:col: message`. While it runs, the
/// time comes first: `[120] %Error: file:line: message`.
fn parse_verilator_line(line: &str) -> Option<Diagnostic> {
    let line = line.trim_start();
    let timed = line
        .strip_prefix('[')
        .and_then(|rest| rest.split_once("] "));
    let line = timed.map_or(line, |(_, rest)| rest);
    let rest = line.strip_prefix('%')?;
    let (head, rest) = rest.split_once(": ")?;
    let (kind, code) = match head.split_once('-') {
        Some((kind, code)) => (kind, Some(code.to_owned())),
        None => (head, None),
    };
    let severity = match kind {
        "Error" => Severity::Error,
        "Warning" => Severity::Warning,
        _ => return None,
    };
    // The summary line has no location.
    if rest.starts_with("Exiting due to") {
        return None;
    }
    if let Some((file, after)) = split_location(rest)
        && let Some((line_no, after)) = take_number(after)
    {
        let after = after.strip_prefix(':').unwrap_or(after);
        let (column, after) = match take_number(after) {
            Some((col, tail)) => (Some(col), tail.strip_prefix(':').unwrap_or(tail)),
            None => (None, after),
        };
        return Some(diagnostic(
            file,
            line_no,
            column,
            severity,
            after.trim(),
            code,
        ));
    }
    Some(Diagnostic {
        file: None,
        line: None,
        column: None,
        severity,
        message: cap(rest.trim()),
        code,
    })
}

/// `file:line:col:error: message`, `file:line:col:warning: message`, or a run-time report
/// such as `file:line:col:@112ns:(report note): done`.
fn parse_ghdl_line(line: &str) -> Option<Diagnostic> {
    let (file, rest) = split_location(line)?;
    let (line_no, rest) = take_number(rest)?;
    let rest = rest.strip_prefix(':')?;
    let (column, rest) = take_number(rest)?;
    let rest = rest.strip_prefix(':')?;
    let (severity, message) = if let Some(m) = strip_word(rest, "error") {
        (Severity::Error, m)
    } else if let Some(m) = strip_word(rest, "warning") {
        (Severity::Warning, m)
    } else if let Some(m) = strip_word(rest, "note") {
        (Severity::Note, m)
    } else if rest.starts_with('@') {
        let lower = rest.to_ascii_lowercase();
        let severity = if lower.contains("(assertion error)")
            || lower.contains("(assertion failure)")
            || lower.contains("(report error)")
            || lower.contains("(report failure)")
        {
            Severity::Error
        } else if lower.contains("warning)") {
            Severity::Warning
        } else {
            Severity::Note
        };
        (severity, rest)
    } else {
        return None;
    };
    Some(diagnostic(
        file,
        line_no,
        Some(column),
        severity,
        message,
        None,
    ))
}

/// Split `file:rest` where `file` ends in an HDL extension, so a Windows drive letter
/// (`C:\x\a.v:3: ...`) stays part of the file name.
fn split_location(line: &str) -> Option<(&str, &str)> {
    const EXTENSIONS: [&str; 8] = [
        ".v:", ".sv:", ".vh:", ".svh:", ".vhd:", ".vhdl:", ".vlog:", ".h:",
    ];
    let lower = line.to_ascii_lowercase();
    let end = EXTENSIONS
        .iter()
        .filter_map(|ext| lower.find(ext).map(|pos| pos + ext.len() - 1))
        .min()?;
    let file = line.get(..end)?.trim();
    let rest = line.get(end + 1..)?;
    (!file.is_empty()).then_some((file, rest))
}

fn take_number(text: &str) -> Option<(u32, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let number = text.get(..end)?.parse().ok()?;
    Some((number, text.get(end..)?))
}

fn strip_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let rest = text.trim_start().strip_prefix(word)?;
    let rest = rest.strip_prefix(':')?;
    Some(rest.trim())
}

fn cap(message: &str) -> String {
    if message.len() <= MAX_MESSAGE_BYTES {
        return message.to_owned();
    }
    let mut end = MAX_MESSAGE_BYTES;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    message.get(..end).unwrap_or_default().to_owned()
}

fn diagnostic(
    file: &str,
    line: u32,
    column: Option<u32>,
    severity: Severity,
    message: &str,
    code: Option<String>,
) -> Diagnostic {
    Diagnostic {
        file: Some(file.to_owned()),
        line: Some(line),
        column,
        severity,
        message: cap(message),
        code,
    }
}
