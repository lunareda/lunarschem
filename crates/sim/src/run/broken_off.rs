// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether an analysis ended before its time.
//!
//! When an analysis fails halfway, such as a transient whose step gets too small, ngspice still
//! writes the points it has. The results load like those of a whole run, so the only sign is in
//! the log.

/// How ngspice begins the line that gives the reason.
const REASON: &str = "doanalyses:";

/// What ngspice says when a transient has no operating point to start from. It goes on without it.
const NO_START: &str = "Finding the operating point for transient simulation failed";

/// Why ngspice broke off an analysis, from its output `log`; `None` when each one ran to its end.
#[must_use]
pub fn broken_off(log: &str) -> Option<String> {
    let reason = log.lines().find_map(|line| {
        let line = line.trim();
        let head = line.get(..REASON.len())?;
        head.eq_ignore_ascii_case(REASON)
            .then(|| line[REASON.len()..].trim())
            .filter(|why| !why.is_empty() && !why.to_ascii_lowercase().contains("pause requested"))
    });
    let why = match reason {
        Some(why) => why.split_whitespace().collect::<Vec<_>>().join(" "),
        None if log.contains(NO_START) => "it found no operating point to start from".to_owned(),
        None if log
            .to_ascii_lowercase()
            .contains("run simulation(s) aborted") =>
        {
            "see its output".to_owned()
        }
        None => return None,
    };
    Some(format!(
        "ngspice broke off the simulation before its end, and the results stop there: {why}"
    ))
}

#[cfg(test)]
mod tests {
    use super::broken_off;

    #[test]
    fn a_step_that_gets_too_small_breaks_the_run_off() {
        let log = "Doing analysis at TEMP = 27.000000 and TNOM = 27.000000\n\
                   doAnalyses: TRAN:  Timestep too small; time = 2e-08, timestep = 7e-22: trouble with node \"x\"\n\
                   \nrun simulation(s) aborted\n";
        let why = broken_off(log).unwrap_or_default();
        assert!(why.contains("Timestep too small; time = 2e-08"), "{why}");
        assert!(why.contains("before its end"), "{why}");
        assert!(broken_off("run simulation(s) aborted").is_some());
        let log = "Error: Finding the operating point for transient simulation failed \n";
        assert!(broken_off(log).is_some_and(|why| why.contains("no operating point")));
    }

    #[test]
    fn a_whole_run_and_a_paused_one_are_not_broken_off() {
        assert_eq!(broken_off("No. of Data Rows : 58\n"), None);
        assert_eq!(broken_off("doAnalyses: pause requested\n"), None);
        assert_eq!(
            broken_off("Warning: singular matrix:  check node b\n"),
            None
        );
    }
}
