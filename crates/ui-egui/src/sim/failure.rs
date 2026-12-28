// SPDX-License-Identifier: GPL-3.0-or-later
//! The reason a simulation failed, picked out of the simulator's output.
//!
//! The simulator prints start-up noise (missing system files, banner lines,
//! compatibility notes) before the line that says what went wrong. The status
//! shows the reason; the whole output stays in Setup & Log.

/// Lines the simulator prints on every run, failed or not.
const NOISE: &[&str] = &[
    // Memory and timing probes of system files, such as /proc/meminfo.
    "/proc/",
    "compatibility mode",
    "******",
    "circuit:",
    "note:",
    "doing analysis",
    "using sparse",
    "total analysis time",
    "--- stdout",
    "--- stderr",
];

/// Words that mark a line as the reason.
const REASON: &[&str] = &[
    "error",
    "invalid",
    "fatal",
    "unknown",
    "not found",
    "cannot",
    "can't",
    "singular",
    "too small",
    "abort",
    "missing",
    "undefined",
    "no such",
];

/// Lines that only point at the reason or repeat that the run stopped. They
/// count as a reason only when nothing more telling was printed.
const POINTERS: &[&str] = &[
    "or its substitute",
    "simulation interrupted",
    "circuit not parsed",
    "no resource usage",
];

/// What the simulator prints for each compiled Verilog-A library it cannot load.
const OSDI_FAILURE: &str = "error opening osdi lib";

/// How the summary of such a failure begins, and how the one for a missing PDK does.
pub(crate) const NO_OSDI: &str =
    "The compiled Verilog-A models (.osdi) of this design's PDK could not be loaded";
pub(crate) const NO_PDK: &str = "this sheet needs a process design kit (PDK)";

/// What the system's loader says about a library built for another system or processor.
const FOREIGN_LIBRARY: &[&str] = &[
    "not valid mach-o",
    "not a mach-o",
    "incompatible architecture",
    "invalid elf header",
    "wrong elf class",
    "not a valid win32",
    "error 193",
];

/// Compiled Verilog-A models that did not load: everything after is a consequence, and the
/// loader's own lines name every path it tried.
fn osdi_failure(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    if !lower.contains(OSDI_FAILURE) {
        return None;
    }
    let why = if FOREIGN_LIBRARY.iter().any(|f| lower.contains(f)) {
        "they were built for another system"
    } else {
        "a file is missing or damaged"
    };
    Some(format!(
        "{NO_OSDI}: {why}.\n\
         Compile them on this computer with OpenVAF, as the PDK's own instructions show.\n\
         {FULL_LOG_HINT}"
    ))
}

/// The button that adds the part that loads a PDK's models.
pub(crate) const ADD_CORNER: &str = "Add Corner Part and Run";

/// How many reason lines the status shows.
const MAX_REASONS: usize = 2;

/// Where the full output is, for the end of the status text.
pub(crate) const FULL_LOG_HINT: &str = "The full simulator output is in Setup & Log.";

/// The reason lines first, then the exit line, then where the full output is.
pub(crate) fn failure_summary(raw: &str) -> String {
    if let Some(summary) = osdi_failure(raw) {
        return summary;
    }
    let lines: Vec<&str> = raw
        .trim_start()
        .trim_start_matches("simulation execution failed: ")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    // One line says how the simulator exited; a local bridge puts its own
    // words in front, and its file details in brackets after.
    let header_line = lines
        .iter()
        .copied()
        .find(|l| l.to_ascii_lowercase().contains("ngspice exited"));
    let header = header_line.map(|l| {
        let from = l.to_ascii_lowercase().find("ngspice exited").unwrap_or(0);
        let short = l.get(from..).unwrap_or(l);
        short.split(" (").next().unwrap_or(short).trim()
    });
    let body = || {
        lines
            .iter()
            .copied()
            .filter(move |l| Some(*l) != header_line)
            // The command that built a digital block: `-Wno-fatal` in it is no reason.
            .filter(|l| !l.starts_with("$ "))
            .filter(|l| {
                let lower = l.to_ascii_lowercase();
                !NOISE.iter().any(|n| lower.contains(n))
            })
    };
    let is_reason = |l: &&str| {
        let lower = l.to_ascii_lowercase();
        REASON.iter().any(|r| lower.contains(r))
    };
    let is_pointer = |l: &&str| {
        let lower = l.to_ascii_lowercase();
        POINTERS.iter().any(|p| lower.contains(p))
    };
    let mut reasons: Vec<&str> = Vec::new();
    let telling = body().filter(|l| !is_pointer(l)).filter(is_reason);
    for line in telling.chain(body().filter(is_pointer)) {
        if reasons.len() < MAX_REASONS && !reasons.contains(&line) {
            reasons.push(line);
        }
    }
    if reasons.is_empty() {
        let rest: Vec<&str> = body().collect();
        reasons = rest[rest.len().saturating_sub(MAX_REASONS)..].to_vec();
    }
    let mut out = reasons.join("\n");
    if let Some(header) = header {
        if out.is_empty() {
            out = header.to_owned();
        } else {
            out = format!("{out}\n({header})");
        }
    }
    if out.is_empty() {
        out = "The simulation failed without a message.".to_owned();
    }
    let lower_raw = raw.to_ascii_lowercase();
    if lower_raw.contains("unable to find definition of model")
        || lower_raw.contains("cannot find model")
        || lower_raw.contains("unknown model")
    {
        out = format!(
            "{out}\nHint: add a .model/.lib directive, pick a self-contained part from the starter library, or use Edit > Import Model File..."
        );
    }
    if lower_raw.contains("environmental variable pdk_root") {
        out = format!(
            "{out}\nHint: {NO_PDK}. Install the SkyWater 130A pack from the component picker, or set PDK_ROOT to the folder of your PDK."
        );
    }
    if out.lines().count() < lines.len() {
        out = format!("{out}\n{FULL_LOG_HINT}");
    }
    out
}

#[cfg(test)]
mod tests;
