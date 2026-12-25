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

use std::collections::BTreeMap;

use crate::{HdlError, HdlFile, HdlLanguage, is_python};

/// Verilog system tasks whose first string argument is a file name.
const VERILOG_FILE_TASKS: &[&str] = &[
    "$fopen",
    "$readmemh",
    "$readmemb",
    "$writememh",
    "$writememb",
    "$dumpfile",
    "$sdf_annotate",
];

/// Refuse a run whose files or macros reach outside of it. A file name that is not written where it is used
/// can come from any text of any file, so then none of them may name one outside.
///
/// # Errors
/// [`HdlError::Invalid`] naming the file, line and construct.
pub(super) fn check_untrusted_run(
    files: &[HdlFile],
    defines: &BTreeMap<String, String>,
) -> Result<(), HdlError> {
    let mut verilog = Vec::new();
    for file in files {
        match HdlLanguage::from_path(&file.path) {
            Some(HdlLanguage::Vhdl) => check_vhdl(&file.path, &file.text)?,
            _ if is_python(&file.path) => {}
            // Verilog can include a file whatever its name is.
            _ => verilog.push(file),
        }
    }
    let mut computed = false;
    for file in &verilog {
        computed |= check_verilog(&file.path, &file.text, false)?;
    }
    if computed {
        // Not the data: what is in it is numbers for the simulator.
        let is_code = |file: &&&HdlFile| {
            let ending = file.path.rsplit_once('.').map(|(_, ending)| ending);
            let headers = ["vh", "svh", "inc", "vinc", "h"];
            HdlLanguage::from_path(&file.path).is_some()
                || ending.is_some_and(|e| headers.iter().any(|h| h.eq_ignore_ascii_case(e)))
        };
        for file in verilog.iter().filter(is_code) {
            check_verilog(&file.path, &file.text, true)?;
        }
    }
    for (name, value) in defines {
        check_verilog(&format!("the macro {name}"), value, computed)?;
    }
    Ok(())
}

/// Refuse `text` (the file at project-relative `path`) when it runs commands or names files
/// outside the run folder. Files that are not Verilog or VHDL are not checked.
///
/// # Errors
/// [`HdlError::Invalid`] naming the file, line and construct.
pub fn check_untrusted_code(path: &str, text: &str) -> Result<(), HdlError> {
    match HdlLanguage::from_path(path) {
        Some(HdlLanguage::Vhdl) => check_vhdl(path, text),
        Some(_) => {
            let computed = check_verilog(path, text, false)?;
            check_verilog(path, text, computed).map(|_| ())
        }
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
    /// A Verilog `` `name ``.
    Directive(&'a str),
    /// The two backticks that join words in a macro.
    Join,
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
            b'`' if !vhdl && next == Some(b'`') => {
                visit(Token::Join, line)?;
                i += 2;
            }
            b'$' | b'_' | b'`' | b'a'..=b'z' | b'A'..=b'Z' => {
                let end = bytes
                    .get(i + 1..)
                    .unwrap_or_default()
                    .iter()
                    .position(|c| !(c.is_ascii_alphanumeric() || *c == b'_' || *c == b'$'))
                    .map_or(bytes.len(), |p| i + 1 + p);
                let word = text.get(i..end).unwrap_or_default();
                visit(
                    match b {
                        b'$' => Token::Task(word),
                        b'`' => Token::Directive(word.strip_prefix('`').unwrap_or(word)),
                        _ => Token::Word(word),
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
    name.starts_with(['/', '\\', '~']) || drive || goes_up(name)
}

fn goes_up(name: &str) -> bool {
    name.split(['/', '\\']).any(|part| part == "..")
}

/// The same for a text that may be no file name: `"A: %d"` and `"/////"` are none.
fn could_leave_run_folder(text: &str) -> bool {
    let text = text.trim();
    let drive = matches!(text.as_bytes(), [d, b':', b'/' | b'\\', ..] if d.is_ascii_alphabetic());
    let names = text.contains(|c: char| c.is_alphanumeric() || c == '.');
    ((text.starts_with(['/', '\\', '~']) && names) || drive || goes_up(text))
        && !text.starts_with("\\n")
        && !text.starts_with("\\t")
}

/// Whether Verilator puts the text given to `task` into the C++ program that it builds.
fn is_inline_cpp(task: &str) -> bool {
    let known = [
        "$cpure",
        "$cbool",
        "$cint",
        "$clonglong",
        "$cquad",
        "$cwide",
    ];
    let digits = task.strip_prefix("$c");
    digits.is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit())) || known.contains(&task)
}

/// Check one file. True when it gives a file task a name that is not written there. With `all_texts`, no
/// text at all may name a file outside.
fn check_verilog(path: &str, text: &str, all_texts: bool) -> Result<bool, HdlError> {
    let mut computed = false;
    let mut task: Option<&str> = None;
    let mut expects_file = false;
    scan(text, false, &mut |token, line| {
        let first = std::mem::take(&mut expects_file);
        match token {
            Token::Join if task.is_some() => {
                return Err(refuse(
                    path,
                    line,
                    "joins the name of a system task from parts",
                ));
            }
            Token::Task("$system") => {
                return Err(refuse(path, line, "calls $system, which runs a command"));
            }
            Token::Task(name) if is_inline_cpp(name) => {
                return Err(refuse(
                    path,
                    line,
                    "has C++ code in it, which can do anything",
                ));
            }
            Token::Directive(name) if name.starts_with("systemc_") => {
                return Err(refuse(
                    path,
                    line,
                    "has C++ code in it, which can do anything",
                ));
            }
            Token::Str(s) if s == "DPI-C" || s == "DPI" => {
                return Err(refuse(path, line, "imports C functions through DPI"));
            }
            Token::Str(s) => {
                let named = task.filter(|_| first);
                if named.is_some_and(|_| leaves_run_folder(s)) {
                    return Err(refuse(
                        path,
                        line,
                        &format!(
                            "gives {} the file {s:?} outside the project",
                            named.unwrap_or_default()
                        ),
                    ));
                }
                if all_texts && could_leave_run_folder(s) {
                    return Err(refuse(
                        path,
                        line,
                        &format!("has {s:?}, which a file task of this design could open"),
                    ));
                }
            }
            _ if first && task == Some("`include") => {
                return Err(refuse(
                    path,
                    line,
                    "includes a file whose name is not written there",
                ));
            }
            Token::Semicolon => {}
            _ => computed |= first,
        }
        task = match token {
            Token::Task(name) => {
                expects_file = VERILOG_FILE_TASKS.contains(&name);
                Some(name)
            }
            Token::Directive("include") => {
                expects_file = true;
                Some("`include")
            }
            _ => None,
        };
        Ok(())
    })?;
    Ok(computed)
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
            Token::Task(_) | Token::Directive(_) | Token::Join | Token::Semicolon => {
                after_attribute = false;
            }
        }
        Ok(())
    })
}
