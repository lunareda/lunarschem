// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading a module with Yosys, as its operations, registers and the modules in it.

use std::fmt::Write as _;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use lunarschem_toolpaths::Tool;

use super::process::{Limits, run_step};
use super::program;
use super::stage::{RunDir, include_dirs};
use crate::diag::last_words;
use crate::{HdlError, HdlLanguage, HdlRequest, RtlModule, read_rtl};

const TIMEOUT_MS: u64 = 60_000;
/// Largest netlist read.
const MAX_NETLIST: u64 = 256 * 1024 * 1024;
const NETLIST: &str = "lunarschem_rtl.json";
const SCRIPT: &str = "lunarschem_rtl.ys";
/// Processes become registers and choices, and what does nothing is left out. The modules stay apart.
const READ: &str = "proc\npmuxtree\nmemory -nomap\nopt_expr\nopt_dff\nwreduce\nopt_clean\n";

fn is_word(text: &str) -> bool {
    let splits = |c: char| c.is_whitespace() || c.is_control() || "\"\\;#".contains(c);
    !text.contains(splits)
}

/// The module that `design` names as its top, with its parts.
///
/// # Errors
/// Yosys is not installed or cannot read the sources, and a module that is too large to draw.
pub fn read_design(design: &HdlRequest) -> Result<RtlModule, HdlError> {
    design.validate()?;
    let top = design.top.as_deref();
    let top = top.ok_or_else(|| HdlError::Invalid("no module is named".to_owned()))?;
    let mut script = String::new();
    let folders = include_dirs(design);
    for source in &design.sources {
        if !HdlLanguage::from_path(source).is_some_and(HdlLanguage::is_verilog) {
            return Err(HdlError::NotSupported(format!(
                "a schematic from VHDL ({source})"
            )));
        }
        // Yosys takes the words of a line apart at spaces and tabs, and has no way to keep one together
        // but for the name of the file.
        if source.contains(['"', '\\', '\n', '\r']) || !folders.iter().all(|dir| is_word(dir)) {
            return Err(HdlError::Invalid(format!(
                "Yosys cannot read {source}: its name or that of an include folder has quotes or spaces in it"
            )));
        }
        script.push_str("read_verilog -sv");
        for dir in &folders {
            let _ = write!(script, " -I{dir}");
        }
        for (name, value) in &design.defines {
            if !is_word(value) {
                return Err(HdlError::Invalid(format!(
                    "the value of {name} has spaces, quotes or `;` in it"
                )));
            }
            let _ = write!(script, " -D{name}={value}");
        }
        let _ = writeln!(script, " \"{source}\"");
    }
    let _ = write!(script, "hierarchy -top {top}\n{READ}write_json {NETLIST}\n");
    if lunarschem_toolpaths::resolve(Tool::Yosys).is_none() {
        return Err(HdlError::Run(
            "Drawing a schematic needs Yosys, which was not found. Get it from github.com/YosysHQ/oss-cad-suite-build/releases or a package manager, or set its path in Preferences"
                .to_owned(),
        ));
    }
    let run = RunDir::create()?;
    run.stage(design)?;
    run.write(SCRIPT, script.as_bytes())?;
    let cancel = AtomicBool::new(false);
    let limits = Limits {
        deadline: Instant::now() + Duration::from_millis(TIMEOUT_MS),
        timeout_ms: TIMEOUT_MS,
        cancel: &cancel,
        dump_cap: None,
        env: Vec::new(),
    };
    let mut log = String::new();
    let args = ["-q", "-s", SCRIPT].map(Into::into);
    let result = run_step(
        "Yosys",
        &program(Tool::Yosys),
        &args,
        run.path(),
        &limits,
        &mut log,
        64 * 1024,
    )?;
    if let Some(stop) = result.stop {
        return Err(HdlError::Run(format!("Yosys: {stop}")));
    }
    if result.code != Some(0) {
        let error = log.lines().find(|line| line.contains("ERROR:"));
        let words = error.map(str::to_owned);
        let words = words.or_else(|| last_words(&log).map(|last| last.message));
        return Err(HdlError::Run(
            words.unwrap_or_else(|| "Yosys failed without a word".to_owned()),
        ));
    }
    let path = run.path().join(NETLIST);
    let size = std::fs::metadata(&path).map_or(0, |file| file.len());
    if size > MAX_NETLIST {
        return Err(HdlError::TooLarge(format!("the netlist of {top}")));
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| HdlError::Run(format!("cannot read what Yosys wrote: {e}")))?;
    read_rtl(&text, top)
}
