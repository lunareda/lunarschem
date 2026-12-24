// SPDX-License-Identifier: GPL-3.0-or-later
//! Laying out Verilog and SystemVerilog text with Verible's formatter.

use std::ffi::OsString;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use ferroschem_toolpaths::Tool;

use super::process::{Limits, run_step};
use super::program;
use super::stage::RunDir;
use crate::diag::last_words;
use crate::{HdlError, HdlSyntax, MAX_SOURCE_BYTES};

const SOURCE: &str = "source.sv";
const TIMEOUT_MS: u64 = 20_000;

/// `text`, the source at `path`, laid out in Verible's style.
///
/// # Errors
/// Verible is not installed or cannot read the text, and a language it does not know.
pub fn format_source(path: &str, text: &str) -> Result<String, HdlError> {
    if HdlSyntax::for_path(path) != HdlSyntax::Verilog {
        return Err(HdlError::NotSupported(
            "formatting other files than Verilog and SystemVerilog".to_owned(),
        ));
    }
    if text.len() > MAX_SOURCE_BYTES {
        return Err(HdlError::TooLarge(format!("{path} is too large to format")));
    }
    if ferroschem_toolpaths::resolve(Tool::Verible).is_none() {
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
    let code = |text: &str| -> String { text.split_whitespace().collect() };
    if code(&new) != code(text) {
        return Err(HdlError::Run(
            "not formatted: Verible changed more than spaces and lines".to_owned(),
        ));
    }
    Ok(new)
}
