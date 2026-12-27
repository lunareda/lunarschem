// SPDX-License-Identifier: GPL-3.0-or-later
//! Python tests, run with cocotb. cocotb's own runner builds the design and starts the simulator;
//! a short script starts that runner and hands back what each test came to.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use lunarschem_toolpaths::Tool;
use serde_json::json;

use super::{Job, program, stage};
use crate::missing;
use crate::{
    DUMP_STEM, Diagnostic, HdlError, HdlOutput, HdlRequest, HdlSyntax, Severity, Simulator,
    TestCase, outline,
};

const SCRIPT: &str = include_str!("cocotb/run.py");
const SCRIPT_FILE: &str = "lunarschem_cocotb.py";
const JOB_FILE: &str = "lunarschem_cocotb.json";
const RESULTS_FILE: &str = "lunarschem_results.json";
/// The script's exit code when Python has no cocotb.
const NO_COCOTB: i32 = 3;
const MAX_RESULTS_BYTES: u64 = 4 * 1024 * 1024;

/// Run the Python test that `request` names against its top module.
pub(crate) fn run(request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
    let (Some(test), Some(top)) = (&request.python_test, &request.top) else {
        return Err(HdlError::Invalid(
            "a Python test needs the module it tests as the top".into(),
        ));
    };
    let mut job = Job::start(request, cancel, true)?;
    let dump = format!("{DUMP_STEM}.{}", request.dump.id());
    let settings = json!({
        "simulator": request.simulator.id(),
        "sources": request.sources,
        "include_dirs": stage::include_dirs(request),
        "defines": request.defines,
        "top": top,
        "test": test,
        "dump": dump,
        "build_args": build_args(request),
    });
    job.run.write(SCRIPT_FILE, SCRIPT.as_bytes())?;
    job.run.write(JOB_FILE, settings.to_string().as_bytes())?;
    job.set_env(environment(request.simulator)?);
    let args: Vec<OsString> = vec![SCRIPT_FILE.into()];
    let ran = job.step("cocotb", &program(Tool::Python), args)?;
    if job.exit_code() == Some(NO_COCOTB) {
        return Err(HdlError::NotSupported(format!(
            "{} for {}. Install it in a virtual environment of Python, and name that environment's `python` in Preferences > Tools or under [tools]",
            missing::COCOTB,
            program(Tool::Python).display()
        )));
    }
    let results = job.path().join(RESULTS_FILE);
    let small = std::fs::metadata(&results).is_ok_and(|m| m.len() <= MAX_RESULTS_BYTES);
    let text = small.then(|| std::fs::read(&results).ok()).flatten();
    let mut cases: Vec<TestCase> = text
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let source = request.file(test).map_or("", |file| file.text.as_str());
    let declared = outline(HdlSyntax::Python, source).symbols;
    for case in &mut cases {
        let named = declared.iter().find(|symbol| symbol.name == case.name);
        case.line = named.map_or(0, |symbol| symbol.line);
    }
    let mut output = job.finish(None, Some(&dump))?;
    if ran && cases.is_empty() {
        output.diagnostics.push(failure(
            test,
            0,
            "no test ran: a test is an async function under @cocotb.test()".to_owned(),
        ));
    }
    for case in cases.iter().filter(|case| !case.ok) {
        let message = format!("{}: {}", case.name, first_line(&case.message));
        output.diagnostics.push(failure(test, case.line, message));
    }
    output.ok &= !output
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error);
    output.tests = cases;
    Ok(output)
}

fn first_line(message: &str) -> &str {
    let line = message.lines().find(|line| !line.trim().is_empty());
    line.unwrap_or("failed")
}

fn failure(test: &str, line: u32, message: String) -> Diagnostic {
    Diagnostic {
        file: Some(test.to_owned()),
        line: (line > 0).then_some(line),
        column: None,
        severity: Severity::Error,
        code: None,
        message,
    }
}

fn build_args(request: &HdlRequest) -> Vec<String> {
    match (request.simulator, request.dump) {
        (Simulator::Icarus, _) => vec!["-g2012".to_owned()],
        (Simulator::Verilator, crate::DumpFormat::Fst) => vec!["--trace-fst".to_owned()],
        (Simulator::Verilator, crate::DumpFormat::Vcd) => Vec::new(),
        (Simulator::Ghdl, _) => {
            let standard = request.vhdl_standard.as_deref().unwrap_or("08");
            vec![format!("--std={standard}")]
        }
    }
}

/// cocotb looks its simulator up on `PATH`, so the ones that LunarSchem found go first there, after
/// the Python that runs cocotb.
fn environment(simulator: Simulator) -> Result<Vec<(OsString, OsString)>, HdlError> {
    let tools: &[Tool] = match simulator {
        Simulator::Icarus => &[Tool::Iverilog, Tool::Vvp],
        Simulator::Verilator => &[Tool::Verilator],
        Simulator::Ghdl => &[Tool::Ghdl],
    };
    // Verilator's build starts `python3` with the settings of cocotb's Python, which another version
    // refuses. A virtual environment has that name beside the program; Windows has no `python3`.
    let python = (!cfg!(windows)).then_some(Tool::Python);
    let mut dirs: Vec<PathBuf> = Vec::new();
    for tool in python.iter().chain(tools) {
        let found = program(*tool);
        let dir = found.parent().filter(|dir| !dir.as_os_str().is_empty());
        dirs.extend(dir.map(PathBuf::from));
    }
    let have = std::env::var_os("PATH").unwrap_or_default();
    dirs.extend(std::env::split_paths(&have));
    let path = std::env::join_paths(dirs)
        .map_err(|e| HdlError::Run(format!("cannot name the simulator's folder: {e}")))?;
    Ok(vec![
        ("PATH".into(), path),
        ("PYTHONDONTWRITEBYTECODE".into(), "1".into()),
        ("PYTHONUNBUFFERED".into(), "1".into()),
        ("COCOTB_ANSI_OUTPUT".into(), "0".into()),
    ])
}
