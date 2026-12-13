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

/// How many reason lines the status shows.
const MAX_REASONS: usize = 2;

/// Where the full output is, for the end of the status text.
pub(crate) const FULL_LOG_HINT: &str = "The full simulator output is in Setup & Log.";

/// The reason lines first, then the exit line, then where the full output is.
pub(crate) fn failure_summary(raw: &str) -> String {
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    // The first line says how the simulator exited; a local bridge puts its own
    // words in front, and its file details in brackets after.
    let header_line = lines
        .first()
        .copied()
        .filter(|l| l.to_ascii_lowercase().contains("ngspice exited"));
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
    if out.lines().count() < lines.len() {
        out = format!("{out}\n{FULL_LOG_HINT}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_comes_before_the_start_up_noise() {
        let raw = "ngspice exited with code 1 without readable .raw (missing file)\n\
                   Error: /proc/meminfo: No such file or directory\n\
                   Note: No compatibility mode selected!\n\
                   Circuit: rc lowpass\n\
                   Error: TSTEP is invalid\n\
                   ngspice stopped";
        let summary = failure_summary(raw);
        let mut lines = summary.lines();
        assert_eq!(lines.next(), Some("Error: TSTEP is invalid"));
        assert!(summary.contains("exited with code 1"));
        assert!(!summary.contains("meminfo"));

        // A local bridge words the first line its own way, and the simulator
        // points at the line before it gives the reason.
        let raw = "simulation execution failed: ngspice exited with code 1 without readable .raw \
                   (cannot open /tmp/run/out.raw: No such file or directory)\n\
                   Note: No compatibility mode selected!\n\
                   Error: fopen('/proc/%d/statm') failed\n\
                   Error on line 7 or its substitute:\n\
                   .tran 0 40u\n\
                   TSTEP is invalid, must be greater than zero.\n\
                   Simulation interrupted due to error!\n\
                   Error: circuit not parsed.";
        let summary = failure_summary(raw);
        let mut lines = summary.lines();
        assert_eq!(
            lines.next(),
            Some("TSTEP is invalid, must be greater than zero.")
        );
        assert!(summary.contains("(ngspice exited with code 1 without readable .raw)"));
        assert!(!summary.contains("/tmp/run"));
        assert!(!summary.contains("statm"));
    }
}
