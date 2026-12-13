// SPDX-License-Identifier: GPL-3.0-or-later
//! The reason a simulation failed, picked out of the simulator's output.
//!
//! The simulator prints start-up noise (missing system files, banner lines,
//! compatibility notes) before the line that says what went wrong. The status
//! shows the reason; the whole output stays in Setup & Log.

/// Lines the simulator prints on every run, failed or not.
const NOISE: &[&str] = &[
    "/proc/meminfo",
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
    let header = lines
        .first()
        .copied()
        .filter(|l| l.to_ascii_lowercase().starts_with("ngspice exited"));
    let body = || {
        lines
            .iter()
            .copied()
            .filter(move |l| Some(*l) != header)
            .filter(|l| {
                let lower = l.to_ascii_lowercase();
                !NOISE.iter().any(|n| lower.contains(n))
            })
    };
    let mut reasons: Vec<&str> = Vec::new();
    for line in body().filter(|l| {
        let lower = l.to_ascii_lowercase();
        REASON.iter().any(|r| lower.contains(r))
    }) {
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
    }
}
