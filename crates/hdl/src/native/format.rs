// SPDX-License-Identifier: GPL-3.0-or-later
//! Laying out Verilog and SystemVerilog text with Verible's formatter.

use std::ffi::OsString;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use lunarschem_toolpaths::Tool;

use super::process::{Limits, run_step};
use super::program;
use super::stage::RunDir;
use crate::diag::last_words;
use crate::{HdlError, HdlLanguage, MAX_SOURCE_BYTES};

const SOURCE: &str = "source.sv";
const TIMEOUT_MS: u64 = 20_000;

/// `text`, the source at `path`, laid out in Verible's style.
///
/// # Errors
/// Verible is not installed or cannot read the text, and a language it does not know.
pub fn format_source(path: &str, text: &str) -> Result<String, HdlError> {
    // Data files are read by the same rules, and hold no code.
    if !HdlLanguage::from_path(path).is_some_and(HdlLanguage::is_verilog) {
        return Err(HdlError::NotSupported(
            "formatting other files than Verilog and SystemVerilog".to_owned(),
        ));
    }
    if text.len() > MAX_SOURCE_BYTES {
        return Err(HdlError::TooLarge(format!("{path} is too large to format")));
    }
    if lunarschem_toolpaths::resolve(Tool::Verible).is_none() {
        return Err(HdlError::Run(
            "Formatting needs Verible, which was not found. Get it from github.com/chipsalliance/verible/releases, or set its path in Preferences"
                .to_owned(),
        ));
    }
    let run = RunDir::create()?;
    run.write(SOURCE, text.as_bytes())?;
    let cancel = AtomicBool::new(false);
    let limits = Limits {
        deadline: Instant::now() + Duration::from_millis(TIMEOUT_MS),
        timeout_ms: TIMEOUT_MS,
        cancel: &cancel,
        dump_cap: None,
        env: Vec::new(),
    };
    let args: Vec<OsString> = ["--inplace", "--failsafe_success=false", SOURCE]
        .map(OsString::from)
        .into();
    let mut log = String::new();
    let result = run_step(
        "Verible",
        &program(Tool::Verible),
        &args,
        run.path(),
        &limits,
        &mut log,
        64 * 1024,
    )?;
    if let Some(stop) = result.stop {
        return Err(HdlError::Run(format!("Verible: {stop}")));
    }
    if result.code != Some(0) {
        let words = log.lines().find(|line| line.starts_with(SOURCE));
        let words = words.map(|line| line.replace(SOURCE, path));
        let words = words.or_else(|| last_words(&log).map(|last| last.message));
        return Err(HdlError::Run(format!(
            "not formatted: {}",
            words.unwrap_or_else(|| "Verible failed".to_owned())
        )));
    }
    let new = std::fs::read_to_string(run.path().join(SOURCE))
        .map_err(|e| HdlError::Run(format!("cannot read what Verible wrote: {e}")))?;
    if parts(&new) != parts(text) {
        return Err(HdlError::Run(
            "not formatted: Verible changed more than spaces and lines".to_owned(),
        ));
    }
    Ok(new)
}

/// The words, signs, texts and comments of Verilog source, without the space between them. A word or a
/// comment that grew together with what followed it is another one.
fn parts(text: &str) -> Vec<String> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while let Some(first) = rest.chars().next() {
        let size = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else if first == '"' {
            let mut escaped = false;
            let end = rest.char_indices().skip(1).find(|(_, c)| {
                let ends = *c == '"' && !escaped;
                escaped = *c == '\\' && !escaped;
                ends
            });
            end.map_or(rest.len(), |(at, _)| at + 1)
        } else if first == '\\' {
            rest.find(char::is_whitespace).unwrap_or(rest.len())
        } else if is_word(first) {
            rest.find(|c| !is_word(c)).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let (part, after) = rest.split_at(size);
        // The lines of a comment can be moved.
        out.push(if first == '/' {
            part.split_whitespace().collect::<Vec<_>>().join(" ")
        } else {
            part.to_owned()
        });
        rest = after.trim_start();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_space_between_words_can_change() {
        let text = "assign a=b+c; // sum\nwire \\d+ ; initial $display(\"a  b\");";
        let laid = "assign a = b + c;  // sum\n  wire \\d+ ;\n  initial $display(\"a  b\");\n";
        assert_eq!(parts(text), parts(laid));
        for other in [
            laid.replace("wire \\d", "wire\\d")
                .replace("assign a", "assigna"),
            laid.replace("sum\n", "sum "),
            laid.replace("a  b", "a b"),
        ] {
            assert_ne!(parts(text), parts(&other), "{other}");
        }
    }
}
