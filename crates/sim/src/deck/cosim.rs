// SPDX-License-Identifier: GPL-3.0-or-later
//! Safety checks and the waveform request for decks with digital blocks.
//!
//! A `d_cosim` model loads a shared library into the simulator, which is the same power
//! as `codeload`. So a deck may only name libraries the host built for it in this run
//! (listed in [`crate::CosimRun::libraries`]). A placeholder the host never replaced
//! means a block was not built, and the run stops with that message.

use crate::SimError;
use crate::safety::output_file;

/// Prefix the netlister writes until the host swaps in the built library.
pub const COSIM_PLACEHOLDER: &str = "lunar-cosim:";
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

/// What follows each `key=` (case-insensitive) in a model line. ngspice takes the last of several.
fn after_key<'a>(line: &'a str, key: &str) -> Vec<&'a str> {
    let lower = line.to_ascii_lowercase();
    let mut out = Vec::new();
    for (start, _) in lower.match_indices(key) {
        let before = lower.get(..start).and_then(|s| s.chars().last());
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let after = line.get(start + key.len()..).unwrap_or_default();
        if let Some(value) = after.trim_start().strip_prefix('=') {
            out.push(value.trim_start());
        }
    }
    out
}

/// The value at the start of `text`, quoted or bare.
fn value_at(text: &str) -> &str {
    if let Some(quoted) = text.strip_prefix('"') {
        return quoted.split('"').next().unwrap_or("");
    }
    let end = text.find(|c: char| c.is_whitespace() || c == ')');
    text.get(..end.unwrap_or(text.len())).unwrap_or("")
}

/// The items of every `key=[...]` vector parameter, quotes removed; a bare `key=value` gives one
/// item.
fn list_items(line: &str, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    for text in after_key(line, key) {
        match text.strip_prefix('[') {
            Some(inner) => {
                // Every second part stands between quotes, and is one item with its spaces.
                for (at, part) in inner.split('"').enumerate() {
                    if at % 2 == 1 {
                        out.push(part.to_owned());
                        continue;
                    }
                    let (bare, end) = part
                        .split_once(']')
                        .map_or((part, false), |(b, _)| (b, true));
                    out.extend(bare.split_whitespace().map(str::to_owned));
                    if end {
                        break;
                    }
                }
            }
            None => out.push(value_at(text).to_owned()),
        }
    }
    out.retain(|item| !item.is_empty());
    out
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
        let libraries = after_key(trimmed, "simulation");
        if libraries.is_empty() {
            return Err(SimError::UnsafeDeck(format!(
                "digital block model at line {} names no library",
                idx + 1
            )));
        }
        for library in libraries.into_iter().map(value_at) {
            if let Some(module) = library.strip_prefix(COSIM_PLACEHOLDER) {
                return Err(SimError::UnsafeDeck(format!(
                    "digital block `{module}` was not built, so it cannot run"
                )));
            }
            if !allowed.iter().any(|a| a == library) {
                return Err(SimError::UnsafeDeck(format!(
                    "digital block library `{library}` at line {} was not built by LunarSchem \
                     for this run, so it is refused",
                    idx + 1
                )));
            }
        }
        for helper in list_items(trimmed, "lib_args") {
            if !allowed.iter().any(|a| a == &helper) {
                return Err(SimError::UnsafeDeck(format!(
                    "digital block helper `{helper}` at line {} was not built by LunarSchem \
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
    let (set_raw, raw) = output_file("lunarschem_raw", raw_path)?;
    let (set_vcd, vcd) = output_file("lunarschem_vcd", vcd_path)?;
    // The raw file is written here, not with `-r`, and `quit` ends the run: otherwise batch mode
    // runs the circuit a second time after the control block (always with `-r`, and for a deck
    // with `.meas`). A digital block cannot start twice, so the second run measures a dead one.
    let mut control = format!(".control\n{set_raw}{set_vcd}run\nwrite {raw}\n");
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
    control.push_str(&format!(" > {vcd}\nquit\n.endc\n"));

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
        let unbuilt = ".model m d_cosim simulation=\"lunar-cosim:counter\"\n";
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
        // ngspice takes the last value, and a name can end like a key.
        for hidden in [
            ".model m d_cosim simulation=\"/c/counter.so\" simulation=\"/evil.so\"\n",
            ".model my_lib_args d_cosim simulation=\"/c/counter.so\" lib_args=[\"/evil.vpi\"]\n",
        ] {
            assert!(validate_cosim_models(hidden, &allowed).is_err());
        }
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
        let spaces = with_digital_capture(deck, &nodes, "/A b/d.vcd", "/r/out.raw");
        let spaces = spaces.ok().flatten().unwrap_or_default();
        assert!(spaces.contains(
            "setcs lunarschem_vcd = \"/A b/d.vcd\"\nrun\nwrite /r/out.raw\neprvcd q_0 clk > $lunarschem_vcd\n"
        ));
        assert!(with_digital_capture(deck, &nodes, "/x", "/$r/out.raw").is_err());
    }
}
