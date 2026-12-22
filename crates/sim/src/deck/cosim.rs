// SPDX-License-Identifier: GPL-3.0-or-later
//! Safety checks and the waveform request for decks with digital blocks.
//!
//! A `d_cosim` model loads a shared library into the simulator, which is the same power
//! as `codeload`. So a deck may only name libraries the host built for it in this run
//! (listed in [`crate::CosimRun::libraries`]). A placeholder the host never replaced
//! means a block was not built, and the run stops with that message.

use crate::SimError;

/// Prefix the netlister writes until the host swaps in the built library.
pub const COSIM_PLACEHOLDER: &str = "ferro-cosim:";
/// Most digital nodes recorded in one run.
pub const MAX_DIGITAL_NODES: usize = 4096;
/// Largest digital waveform read back after a run (64 MiB).
pub const MAX_DIGITAL_VCD_BYTES: usize = 64 * 1024 * 1024;
/// File name the digital waveform is written to inside the run folder.
pub const DIGITAL_VCD_FILE: &str = "digital.vcd";

/// Joins SPICE continuation lines (`+ ...`) onto the line before them.
fn logical_lines(deck: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in deck.lines() {
        let trimmed = raw.trim_start();
        if let Some(rest) = trimmed.strip_prefix('+')
            && let Some(last) = out.last_mut()
        {
            last.push(' ');
            last.push_str(rest);
            continue;
        }
        out.push(raw.to_owned());
    }
    out
}

/// Reads the value after `key=` (case-insensitive), quoted or bare, from a model line.
fn param_value(line: &str, key: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let mut search = 0;
    while let Some(found) = lower.get(search..).and_then(|s| s.find(key)) {
        let start = search + found;
        search = start + key.len();
        let before_ok = start == 0
            || lower
                .get(..start)
                .and_then(|s| s.chars().last())
                .is_some_and(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        if !before_ok {
            continue;
        }
        let after = line.get(start + key.len()..)?.trim_start();
        let Some(after) = after.strip_prefix('=') else {
            continue;
        };
        let after = after.trim_start();
        if let Some(quoted) = after.strip_prefix('"') {
            return Some(quoted.split('"').next().unwrap_or("").to_owned());
        }
        let end = after
            .find(|c: char| c.is_whitespace() || c == ')')
            .unwrap_or(after.len());
        return Some(after.get(..end).unwrap_or("").to_owned());
    }
    None
}

/// The items of a `key=[...]` vector parameter, quotes removed; a bare `key=value` gives one
/// item.
fn list_param(line: &str, key: &str) -> Option<Vec<String>> {
    let lower = line.to_ascii_lowercase();
    let start = lower.find(key)?;
    let after = line.get(start + key.len()..)?.trim_start();
    let after = after.strip_prefix('=')?.trim_start();
    let Some(inner) = after.strip_prefix('[') else {
        return param_value(line, key).map(|v| vec![v]);
    };
    let body = inner.split(']').next().unwrap_or("");
    Some(
        body.split_whitespace()
            .map(|w| w.trim_matches('"').to_owned())
            .filter(|w| !w.is_empty())
            .collect(),
    )
}

/// Refuses any `d_cosim` model whose library the host did not build for this run, and any
/// helper library it would load (`lib_args`) that the host did not build either.
///
/// # Errors
/// [`SimError::UnsafeDeck`] for an unknown library, a model with no `simulation`
/// value, or a block the host never built.
pub fn validate_cosim_models(deck: &str, allowed: &[String]) -> Result<(), SimError> {
    for (idx, line) in logical_lines(deck).iter().enumerate() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if !lower.starts_with(".model") || !lower.contains("d_cosim") {
            continue;
        }
        let words: Vec<&str> = lower
            .split(|c: char| c.is_whitespace() || c == '(')
            .filter(|w| !w.is_empty())
            .collect();
        if words.get(2).copied() != Some("d_cosim") {
            continue;
        }
        let Some(library) = param_value(trimmed, "simulation") else {
            return Err(SimError::UnsafeDeck(format!(
                "digital block model at line {} names no library",
                idx + 1
            )));
        };
        if let Some(module) = library.strip_prefix(COSIM_PLACEHOLDER) {
            return Err(SimError::UnsafeDeck(format!(
                "digital block `{module}` was not built, so it cannot run"
            )));
        }
        if !allowed.iter().any(|a| a == &library) {
            return Err(SimError::UnsafeDeck(format!(
                "digital block library `{library}` at line {} was not built by FerroSchem \
                 for this run, so it is refused",
                idx + 1
            )));
        }
        for helper in list_param(trimmed, "lib_args").unwrap_or_default() {
            if !allowed.iter().any(|a| a == &helper) {
                return Err(SimError::UnsafeDeck(format!(
                    "digital block helper `{helper}` at line {} was not built by FerroSchem \
                     for this run, so it is refused",
                    idx + 1
                )));
            }
        }
    }
    Ok(())
}

/// True when the deck already has its own `.control` block.
#[must_use]
pub fn deck_has_control(deck: &str) -> bool {
    deck.lines().any(|l| {
        l.trim()
            .split_ascii_whitespace()
            .next()
            .is_some_and(|w| w.eq_ignore_ascii_case(".control"))
    })
}

fn safe_node(node: &str) -> bool {
    !node.is_empty()
        && node.len() <= 256
        && node
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.'))
}

/// Adds a `.control` block that runs the deck and writes the digital nodes to
/// `vcd_path`. Returns `None` when there is nothing to record or the deck already
/// steers itself with its own `.control` block.
///
/// # Errors
/// [`SimError::UnsafeDeck`] for a node name that is not a plain identifier or a path
/// that would break the line, and [`SimError::LimitExceeded`] for too many nodes.
pub fn with_digital_capture(
    deck: &str,
    nodes: &[String],
    vcd_path: &str,
    raw_path: &str,
) -> Result<Option<String>, SimError> {
    if nodes.is_empty() || deck_has_control(deck) {
        return Ok(None);
    }
    if nodes.len() > MAX_DIGITAL_NODES {
        return Err(SimError::LimitExceeded("too many digital nodes to record"));
    }
    if let Some(bad) = nodes.iter().find(|n| !safe_node(n)) {
        return Err(SimError::UnsafeDeck(format!(
            "digital node `{bad}` is not a plain name"
        )));
    }
    let unsafe_path =
        |p: &str| p.contains(['\n', '\r', '\0', '"', ';', '`', '|', '>', '<', '$', ' ']);
    if unsafe_path(vcd_path) || unsafe_path(raw_path) {
        return Err(SimError::UnsafeDeck(
            "run folder path has characters that break the waveform command".to_owned(),
        ));
    }
    // The raw file is written here, not with `-r`, and `quit` ends the run: otherwise batch mode
    // runs the circuit a second time after the control block (always with `-r`, and for a deck
    // with `.meas`). A digital block cannot start twice, so the second run measures a dead one.
    let mut control = format!(".control\nrun\nwrite {raw_path}\n");
    let mut line = String::from("eprvcd");
    for node in nodes {
        if line.len() + node.len() > 200 {
            control.push_str(&line);
            control.push('\n');
            line = String::from("+");
        }
        line.push(' ');
        line.push_str(node);
    }
    control.push_str(&line);
    control.push_str(&format!(" > {vcd_path}\nquit\n.endc\n"));

    Ok(Some(insert_before_end(deck, &control)))
}

/// `deck` with `block` put just before its last `.end`, or with `block` and an `.end`
/// added when it has none.
pub(crate) fn insert_before_end(deck: &str, block: &str) -> String {
    let lines: Vec<&str> = deck.lines().collect();
    let end_at = lines.iter().rposition(|l| {
        l.trim()
            .split_ascii_whitespace()
            .next()
            .is_some_and(|w| w.eq_ignore_ascii_case(".end"))
    });
    let mut out = String::with_capacity(deck.len() + block.len() + 8);
    match end_at {
        Some(at) => {
            for l in lines.get(..at).unwrap_or(&[]) {
                out.push_str(l);
                out.push('\n');
            }
            out.push_str(block);
            for l in lines.get(at..).unwrap_or(&[]) {
                out.push_str(l);
                out.push('\n');
            }
        }
        None => {
            out.push_str(deck);
            if !deck.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(block);
            out.push_str(".end\n");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_libraries_built_for_this_run_are_allowed() {
        let deck =
            "* t\nAcnt [clk] [q] null m\n.model m d_cosim\n+ simulation=\"/c/counter.so\"\n.end\n";
        assert!(validate_cosim_models(deck, &["/c/counter.so".to_owned()]).is_ok());
        let err = validate_cosim_models(deck, &[])
            .err()
            .map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("refused")));
        let unbuilt = ".model m d_cosim simulation=\"ferro-cosim:counter\"\n";
        let err = validate_cosim_models(unbuilt, &[])
            .err()
            .map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("`counter` was not built")));
        let helper = ".model m d_cosim simulation=\"/c/counter.so\" lib_args=[\"/evil.vpi\"]\n";
        let allowed = vec!["/c/counter.so".to_owned()];
        let err = validate_cosim_models(helper, &allowed)
            .err()
            .map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("/evil.vpi")));
        let kept = ".model m d_cosim simulation=\"/c/counter.so\" lib_args=[\"/c/ghdlng.vpi\"]\n";
        let with_helper = vec!["/c/counter.so".to_owned(), "/c/ghdlng.vpi".to_owned()];
        assert!(validate_cosim_models(kept, &with_helper).is_ok());
        let bare = ".MODEL m D_COSIM(simulation=/evil.so)\n";
        assert!(validate_cosim_models(bare, &["/c/counter.so".to_owned()]).is_err());
        let none = ".model m d_cosim delay=1n\n";
        assert!(validate_cosim_models(none, &[]).is_err());
        assert!(validate_cosim_models(".model n nmos level=1\n", &[]).is_ok());
    }

    #[test]
    fn digital_capture_goes_before_end_and_checks_names() {
        let deck = "* t\nV1 a 0 1\n.tran 1n 10n\n.end\n";
        let nodes = vec!["q_0".to_owned(), "clk".to_owned()];
        let out = with_digital_capture(deck, &nodes, "/tmp/r/digital.vcd", "/tmp/r/out.raw")
            .ok()
            .flatten()
            .unwrap_or_default();
        assert!(out.contains(
            ".control\nrun\nwrite /tmp/r/out.raw\neprvcd q_0 clk > /tmp/r/digital.vcd\nquit\n.endc\n.end"
        ));
        let own = "* t\n.control\nrun\n.endc\n.end\n";
        assert!(matches!(
            with_digital_capture(own, &nodes, "/x", "/r"),
            Ok(None)
        ));
        let bad = vec!["q[0]".to_owned()];
        assert!(with_digital_capture(deck, &bad, "/x", "/r").is_err());
        assert!(with_digital_capture(deck, &nodes, "/x y/d.vcd", "/r").is_err());
        assert!(with_digital_capture(deck, &nodes, "/x", "/r s/out.raw").is_err());
    }
}
