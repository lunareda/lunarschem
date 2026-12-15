// SPDX-License-Identifier: GPL-3.0-or-later
//! Using board-level models in the same simulation as PDK devices.
//!
//! Three things can go wrong when a vendor model meets a PDK:
//!
//! - **Name clashes.** A vendor `.model nmos` or `.subckt opamp` would silently
//!   replace (or be replaced by) a PDK card of the same name.
//!   [`rename_models`] gives the imported names a short library prefix, rewriting
//!   every use inside the file.
//! - **Corners.** Switching the PDK corner rewrites `.lib <file> <section>` lines.
//!   A board model must not take part, so [`flatten_lib_section`] keeps one
//!   section of a sectioned vendor file and drops the `.lib`/`.endl` markers.
//!   The netlister wraps board models in [`BOARD_MODEL_BEGIN`]/[`BOARD_MODEL_END`]
//!   comments, which corner switching leaves alone.
//! - **Size scaling.** A PDK's `.option scale=...` multiplies every MOSFET's W
//!   and L, board MOSFETs included. [`scaling_warning`] says so.

use std::collections::BTreeSet;

use super::ModelError;
use super::inspect::ModelEntry;
use super::lines::{LineEdit, rewrite_logical, split_logical, words};

/// Comment line written before a board model in a netlist.
pub const BOARD_MODEL_BEGIN: &str = "* ferroschem board model begin";
/// Comment line written after a board model in a netlist.
pub const BOARD_MODEL_END: &str = "* ferroschem board model end";

/// Names of `entries` that already exist in `existing` (compared without case).
#[must_use]
pub fn clashing_names(entries: &[ModelEntry], existing: &BTreeSet<String>) -> Vec<String> {
    entries
        .iter()
        .filter(|e| existing.contains(&e.name.to_ascii_lowercase()))
        .map(|e| e.name.clone())
        .collect()
}

/// A short prefix built from a library name: letters and digits only, lower-case,
/// at most 12 characters, ending in `_`.
#[must_use]
pub fn library_prefix(library: &str) -> String {
    let mut p: String = library
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(12)
        .collect::<String>()
        .to_ascii_lowercase();
    if p.is_empty() || p.starts_with(|c: char| c.is_ascii_digit()) {
        p.insert_str(0, "lib");
    }
    p.push('_');
    p
}

/// Rename models and subcircuits in `text`: their definitions, `.ends` lines, `AKO`
/// references, subcircuit calls and device model references. `renames` holds
/// `(old, new)` pairs; names compare without case.
#[must_use]
pub fn rename_models(text: &str, renames: &[(String, String)]) -> String {
    let find = |w: &str| {
        renames
            .iter()
            .find(|(old, _)| old.eq_ignore_ascii_case(w))
            .map(|(_, new)| new.clone())
    };
    rewrite_logical(text, |line| {
        let mut ws = words(&line.text);
        let Some(first) = ws.first().map(|w| w.to_ascii_lowercase()) else {
            return LineEdit::Keep;
        };
        let mut changed = false;
        let mut swap = |idx: usize, ws: &mut Vec<String>| {
            if let Some(new) = ws.get(idx).and_then(|w| find(w)) {
                if let Some(slot) = ws.get_mut(idx) {
                    *slot = new;
                    changed = true;
                }
            }
        };
        match first.as_str() {
            ".model" => {
                swap(1, &mut ws);
                // `.model NEW AKO:BASE ...`
                if let Some(w) = ws.get(2).cloned() {
                    if let Some((head, base)) = w.split_once(':') {
                        if head.eq_ignore_ascii_case("ako") {
                            if let Some(new) = find(base.split('(').next().unwrap_or(base)) {
                                let tail = base.find('(').and_then(|i| base.get(i..)).unwrap_or("");
                                if let Some(slot) = ws.get_mut(2) {
                                    *slot = format!("{head}:{new}{tail}");
                                    changed = true;
                                }
                            }
                        }
                    }
                }
            }
            ".subckt" | ".ends" => swap(1, &mut ws),
            f if f.starts_with('x') => {
                let last = ws
                    .iter()
                    .enumerate()
                    .skip(1)
                    .take_while(|(_, w)| !w.contains('=') && !w.eq_ignore_ascii_case("params:"))
                    .last()
                    .map(|(i, _)| i);
                if let Some(i) = last {
                    swap(i, &mut ws);
                }
            }
            f if f.starts_with(['d', 'q', 'm', 'j', 's', 'w']) => {
                let nodes = match f.chars().next() {
                    Some('d') => 2,
                    Some('q' | 'j') => 3,
                    Some('m' | 's') => 4,
                    Some('w') => 3,
                    _ => 0,
                };
                for i in (1 + nodes)..ws.len().min(2 + nodes + 1) {
                    swap(i, &mut ws);
                }
            }
            _ => {}
        }
        if changed {
            LineEdit::Replace(ws.join(" "))
        } else {
            LineEdit::Keep
        }
    })
}

/// Library section names (`.lib NAME` ... `.endl`) defined in `text`.
#[must_use]
pub fn lib_sections(text: &str) -> Vec<String> {
    split_logical(text)
        .lines
        .iter()
        .filter_map(|l| {
            let ws = words(&l.text);
            (ws.len() == 2 && ws.first().is_some_and(|w| w.eq_ignore_ascii_case(".lib")))
                .then(|| ws.get(1).cloned())
                .flatten()
                .filter(|n| !n.contains(['/', '\\', '.']))
        })
        .collect()
}

/// Keep only library section `section` of a sectioned file (plus anything outside
/// all sections) and drop the section markers, so a PDK corner switch never
/// touches the board model. A file without sections comes back unchanged.
///
/// # Errors
/// [`ModelError::Refused`] when the file has sections but not `section`.
pub fn flatten_lib_section(text: &str, section: &str) -> Result<String, ModelError> {
    let sections = lib_sections(text);
    if sections.is_empty() {
        return Ok(text.to_owned());
    }
    if !sections.iter().any(|s| s.eq_ignore_ascii_case(section)) {
        return Err(ModelError::Refused(format!(
            "the file has no section `{section}`; it has {}",
            sections.join(", ")
        )));
    }
    let mut current: Option<String> = None;
    Ok(rewrite_logical(text, |line| {
        let ws = words(&line.text);
        let first = ws
            .first()
            .map(|w| w.to_ascii_lowercase())
            .unwrap_or_default();
        if first == ".lib" && ws.len() == 2 {
            current = ws.get(1).cloned();
            return LineEdit::Remove;
        }
        if first == ".endl" {
            current = None;
            return LineEdit::Remove;
        }
        match &current {
            Some(c) if !c.eq_ignore_ascii_case(section) => LineEdit::Remove,
            _ => LineEdit::Keep,
        }
    }))
}

/// A warning when `pdk_text` scales MOSFET sizes and `model_text` has MOSFETs.
#[must_use]
pub fn scaling_warning(pdk_text: &str, model_text: &str) -> Option<String> {
    let scale = split_logical(pdk_text).lines.iter().find_map(|l| {
        let lower = l.text.to_ascii_lowercase();
        if !(lower.starts_with(".option") || lower.starts_with(".opt")) {
            return None;
        }
        words(&lower)
            .iter()
            .find_map(|w| w.strip_prefix("scale=").map(str::to_owned))
    })?;
    let split = split_logical(model_text);
    let has_mos = split.lines.iter().any(|l| {
        let lower = l.text.to_ascii_lowercase();
        let first = lower.split_whitespace().next().unwrap_or("");
        (first.starts_with('m') && !first.starts_with("."))
            || ((lower.starts_with(".model"))
                && (lower.contains(" nmos") || lower.contains(" pmos")))
    });
    has_mos.then(|| {
        format!(
            "the PDK sets `.option scale={scale}`, which also scales the W and L of this model's MOSFETs; give their sizes in the PDK's units or check the results"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_every_use_of_a_clashing_name() {
        let text = ".model nmos NMOS(level=1)\n.model n2 AKO:nmos NMOS(vto=1)\n.subckt amp in out\nM1 out in 0 0 nmos W=1u\nX2 in out buf\n.ends amp\n.subckt buf a b\nR1 a b 1k\n.ends\n";
        let renames = vec![
            ("nmos".to_owned(), "vend_nmos".to_owned()),
            ("buf".to_owned(), "vend_buf".to_owned()),
        ];
        let out = rename_models(text, &renames);
        assert!(out.contains(".model vend_nmos NMOS(level=1)"));
        assert!(out.contains("AKO:vend_nmos"));
        assert!(out.contains("M1 out in 0 0 vend_nmos W=1u"));
        assert!(out.contains("X2 in out vend_buf"));
        assert!(out.contains(".subckt vend_buf a b"));
        assert_eq!(library_prefix("My Parts-2"), "myparts2_");
    }

    #[test]
    fn keeps_one_section_and_warns_about_scaling() {
        let text =
            ".lib typ\n.model d1 D(Is=1e-14)\n.endl\n.lib worst\n.model d1 D(Is=1e-13)\n.endl\n";
        let flat = flatten_lib_section(text, "typ").unwrap_or_default();
        assert!(flat.contains("Is=1e-14") && !flat.contains("\n.model d1 D(Is=1e-13)"));
        assert!(flatten_lib_section(text, "tt").is_err());
        assert!(
            scaling_warning(
                ".option scale=1.0u\n",
                ".subckt sw d g s\nM1 d g s s nch\n.ends\n"
            )
            .is_some()
        );
        assert!(scaling_warning(".option scale=1.0u\n", ".model d1 D(Is=1e-14)\n").is_none());
    }
}
