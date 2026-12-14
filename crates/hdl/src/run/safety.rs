// SPDX-License-Identifier: GPL-3.0-or-later
//! Refuse code that reaches outside the run unless the user trusts the project (decision 6).
//!
//! A testbench is a program. Most of it only moves bits, but a few constructs touch the
//! machine: Verilog's `$system` runs a shell command, a DPI import can bind any C function
//! (`system()` included), and VHDL's `foreign` attribute does the same through
//! `VHPIDIRECT`. File tasks can read or write anywhere they are pointed. The runner already
//! works in a fresh folder holding only project files; this check refuses the constructs
//! above, and file names that leave that folder (an absolute path, a `..`), before any
//! simulator is started. It is a scan of the source text, not a compiler, so it errs on the
//! side of refusing; marking the run as trusted skips it.

use crate::{HdlError, HdlLanguage};

/// Verilog system tasks whose first string argument is a file name.
const VERILOG_FILE_TASKS: &[&str] = &[
    "$fopen",
    "$readmemh",
    "$readmemb",
    "$writememh",
    "$writememb",
    "$dumpfile",
];

/// Refuse `text` (the file at project-relative `path`) when it runs commands or names files
/// outside the run folder. Files that are not Verilog or VHDL are not checked.
///
/// # Errors
/// [`HdlError::Invalid`] naming the file, line and construct.
pub fn check_untrusted_code(path: &str, text: &str) -> Result<(), HdlError> {
    match HdlLanguage::from_path(path) {
        Some(HdlLanguage::Vhdl) => check_vhdl(path, text),
        Some(_) => check_verilog(path, text),
        None => Ok(()),
    }
}

fn refuse(path: &str, line: u32, what: &str) -> HdlError {
    HdlError::Invalid(format!(
        "{path} line {line} {what}; FerroSchem runs this only when the run is marked as trusted"
    ))
}

/// A token of interest: a `$name` or a string literal, with its line.
enum Token<'a> {
    Task(&'a str),
    Str(&'a str),
    Semicolon,
    Word(&'a str),
}

/// Walk `text`, skipping comments, and hand each token of interest to `visit`.
fn scan<'a>(
    text: &'a str,
    vhdl: bool,
    visit: &mut dyn FnMut(Token<'a>, u32) -> Result<(), HdlError>,
) -> Result<(), HdlError> {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut line = 1u32;
    while let Some(&b) = bytes.get(i) {
        let next = bytes.get(i + 1).copied();
        match b {
            b'\n' => {
                line = line.saturating_add(1);
                i += 1;
            }
            b'/' if next == Some(b'/') && !vhdl => i = skip_to_eol(bytes, i),
            b'-' if next == Some(b'-') && vhdl => i = skip_to_eol(bytes, i),
            b'/' if next == Some(b'*') => {
                let end = find(bytes, i + 2, b"*/").map_or(bytes.len(), |e| e + 2);
                line = line.saturating_add(count_lines(bytes.get(i..end).unwrap_or_default()));
                i = end;
            }
            // A VHDL character literal such as '"' must not open a string.
            b'\'' if vhdl && bytes.get(i + 2) == Some(&b'\'') => i += 3,
            b'"' => {
                let start = i + 1;
                let mut j = start;
                loop {
                    match bytes.get(j) {
                        None | Some(b'\n') => break,
                        Some(b'\\') if !vhdl => j += 2,
                        Some(b'"') if vhdl && bytes.get(j + 1) == Some(&b'"') => j += 2,
                        Some(b'"') => break,
                        Some(_) => j += 1,
                    }
                }
                visit(
                    Token::Str(text.get(start..j.min(bytes.len())).unwrap_or_default()),
                    line,
                )?;
                i = j + 1;
            }
            b';' => {
                visit(Token::Semicolon, line)?;
                i += 1;
            }
            b'$' | b'_' | b'a'..=b'z' | b'A'..=b'Z' => {
                let end = bytes
                    .get(i + 1..)
                    .unwrap_or_default()
                    .iter()
                    .position(|c| !(c.is_ascii_alphanumeric() || *c == b'_' || *c == b'$'))
                    .map_or(bytes.len(), |p| i + 1 + p);
                let word = text.get(i..end).unwrap_or_default();
                visit(
                    if b == b'$' {
                        Token::Task(word)
                    } else {
                        Token::Word(word)
                    },
                    line,
                )?;
                i = end;
            }
            _ => i += 1,
        }
    }
    Ok(())
}

fn skip_to_eol(bytes: &[u8], from: usize) -> usize {
    bytes
        .get(from..)
        .unwrap_or_default()
        .iter()
        .position(|&c| c == b'\n')
        .map_or(bytes.len(), |p| from + p)
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    bytes
        .get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| from + p)
}

fn count_lines(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.iter().filter(|&&c| c == b'\n').count()).unwrap_or(u32::MAX)
}

/// A file name that leaves the run folder: absolute, from a home folder, or through `..`.
fn leaves_run_folder(name: &str) -> bool {
    let name = name.trim();
    let drive = name.as_bytes().get(1) == Some(&b':');
    name.starts_with(['/', '\\', '~'])
        || drive
        || name == ".."
        || name.starts_with("../")
        || name.starts_with("..\\")
        || name.contains("/../")
        || name.contains("\\..\\")
        || name.ends_with("/..")
}

fn check_verilog(path: &str, text: &str) -> Result<(), HdlError> {
    let mut file_task: Option<&str> = None;
    scan(text, false, &mut |token, line| {
        match token {
            Token::Task("$system") => {
                return Err(refuse(path, line, "calls $system, which runs a command"));
            }
            Token::Task(task) if VERILOG_FILE_TASKS.contains(&task) => file_task = Some(task),
            Token::Str(s) if s == "DPI-C" || s == "DPI" => {
                return Err(refuse(path, line, "imports C functions through DPI"));
            }
            Token::Str(s) => {
                if let Some(task) = file_task.take()
                    && leaves_run_folder(s)
                {
                    return Err(refuse(
                        path,
                        line,
                        &format!("gives {task} the file {s:?} outside the project"),
                    ));
                }
            }
            Token::Semicolon => file_task = None,
            Token::Task(_) | Token::Word(_) => {}
        }
        Ok(())
    })
}

fn check_vhdl(path: &str, text: &str) -> Result<(), HdlError> {
    let mut after_attribute = false;
    scan(text, true, &mut |token, line| {
        match token {
            Token::Word(w) => {
                if after_attribute && w.eq_ignore_ascii_case("foreign") {
                    return Err(refuse(
                        path,
                        line,
                        "declares a foreign subprogram, which can call any C function",
                    ));
                }
                after_attribute = w.eq_ignore_ascii_case("attribute");
            }
            Token::Str(s) => {
                if s.to_ascii_lowercase().contains("vhpidirect") {
                    return Err(refuse(path, line, "binds a C function through VHPIDIRECT"));
                }
                if leaves_run_folder(s) {
                    return Err(refuse(
                        path,
                        line,
                        &format!("names the file {s:?} outside the project"),
                    ));
                }
            }
            Token::Task(_) | Token::Semicolon => after_attribute = false,
        }
        Ok(())
    })
}
