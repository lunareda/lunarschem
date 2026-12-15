// SPDX-License-Identifier: GPL-3.0-or-later
//! What a model file may never do.
//!
//! A model file is someone else's text that ends up inside the user's simulation,
//! so it is held to a stricter rule than a deck the user wrote: no `.control`
//! blocks, no shell commands, no loading of compiled code, and no includes of web
//! addresses or variables. An include outside the model's own folder is followed
//! only after the user allows it (see `includes.rs`). Encrypted bodies are reported plainly as
//! unusable in ngspice. Each refusal names its line.

use super::lines::{SplitFile, words};
use super::{Issue, Severity};

/// What [`scan_safety`] found.
#[derive(Debug, Clone, Default)]
pub struct SafetyReport {
    pub issues: Vec<Issue>,
    pub encrypted: bool,
}

/// Extensions of compiled code that a model must never load.
const CODE_EXTENSIONS: &[&str] = &[
    ".so", ".dll", ".dylib", ".cm", ".osdi", ".exe", ".bat", ".sh", ".py",
];

/// Cards that start running or loading something.
const RUN_CARDS: &[&str] = &[
    ".control",
    ".endc",
    ".exec",
    ".shell",
    ".system",
    ".hdl",
    ".osdi",
    ".load",
    ".codemodel",
    ".python",
    ".tcl",
    ".lua",
    ".spiceinit",
    "pre_osdi",
    "pre_codemodel",
    "codemodel",
    "osdi",
];

/// Markers that start an encrypted or protected block.
const ENCRYPTION_MARKERS: &[&str] = &[
    "$encrypt",
    "begin_protected",
    "pragma protect",
    ".encrypt",
    "#encrypted",
    "encrypted_data",
];

/// Scan the raw text and its logical lines for refused constructs.
#[must_use]
pub fn scan_safety(text: &str, split: &SplitFile) -> SafetyReport {
    let mut report = SafetyReport::default();
    scan_encryption(text, split, &mut report);
    for line in &split.lines {
        let lower = line.text.to_ascii_lowercase();
        let ws = words(&lower);
        let Some(first) = ws.first().map(String::as_str) else {
            continue;
        };
        if RUN_CARDS.contains(&first) {
            report.issues.push(Issue::new(
                line.line,
                Severity::Refused,
                "runs_commands",
                format!("`{first}` runs or loads commands, which a model file may not do"),
            ));
            continue;
        }
        if first.starts_with('!') || lower.contains('`') {
            report.issues.push(Issue::new(
                line.line,
                Severity::Refused,
                "shell_command",
                "shell command in a model file",
            ));
            continue;
        }
        if matches!(first, ".include" | ".inc" | ".lib") && ws.len() >= 2 {
            check_include(line.line, first, &line.text, &mut report);
        }
        if CODE_EXTENSIONS.iter().any(|ext| {
            ws.iter()
                .any(|w| w.trim_matches(['"', '\'']).ends_with(ext))
        }) && first.starts_with('.')
        {
            report.issues.push(Issue::new(
                line.line,
                Severity::Refused,
                "loads_code",
                "names a compiled code library, which a model file may not load",
            ));
        }
    }
    report
}

fn check_include(line: usize, card: &str, original: &str, report: &mut SafetyReport) {
    let ws = words(original);
    let Some(target) = ws.get(1) else { return };
    let path = target.trim_matches(['"', '\'']);
    // `.lib name` with one word and no path separator or dot opens a library
    // section in this same file, which is fine.
    if card == ".lib" && ws.len() == 2 && !path.contains(['/', '\\', '.']) {
        return;
    }
    let lower = path.to_ascii_lowercase();
    if lower.contains("://") || path.contains(['$', '%']) || path.starts_with('~') {
        report.issues.push(Issue::new(
            line,
            Severity::Refused,
            "include_refused",
            format!("`{card} {path}` names a web address or a variable of this computer"),
        ));
        return;
    }
    let outside =
        path.starts_with(['/', '\\']) || path.contains("..") || path.get(1..2) == Some(":");
    if outside {
        report.issues.push(Issue::new(
            line,
            Severity::Warning,
            "include_outside_folder",
            format!(
                "`{card} {path}` points outside the model's own folder; it is read only after you allow it"
            ),
        ));
    } else {
        report.issues.push(Issue::new(
            line,
            Severity::Info,
            "needs_companion_file",
            format!("needs the file `{path}` from the same folder"),
        ));
    }
}

fn scan_encryption(text: &str, split: &SplitFile, report: &mut SafetyReport) {
    let lower = text.to_ascii_lowercase();
    let marker_line = ENCRYPTION_MARKERS
        .iter()
        .find_map(|m| lower.lines().position(|l| l.contains(m)).map(|i| i + 1));
    // Bytes that are neither printable ASCII nor whitespace: a plain model has
    // almost none, an encrypted one is mostly such bytes or long base64 runs.
    let odd = text
        .chars()
        .filter(|c| !c.is_ascii() || (c.is_ascii_control() && !c.is_ascii_whitespace()))
        .count();
    let mostly_odd = !text.is_empty() && odd * 20 > text.chars().count();
    let protected_gibberish = protected_block_is_gibberish(split, text);
    if marker_line.is_some() || mostly_odd || protected_gibberish {
        report.encrypted = true;
        report.issues.push(Issue::new(
            marker_line.unwrap_or(0),
            Severity::Refused,
            "encrypted",
            "the model body is encrypted, which ngspice cannot read; ask the maker for an unencrypted model",
        ));
    }
}

/// `.prot`/`.protect` blocks are sometimes plain text (then only the markers are
/// dropped) and sometimes encrypted. Treat a block as encrypted when most of its
/// lines do not look like SPICE cards.
fn protected_block_is_gibberish(split: &SplitFile, text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if !lower.contains(".prot") {
        return false;
    }
    let mut inside = false;
    let (mut total, mut odd) = (0usize, 0usize);
    for line in &split.lines {
        let l = line.text.to_ascii_lowercase();
        if l.starts_with(".prot") {
            inside = true;
            continue;
        }
        if l.starts_with(".unprot") {
            inside = false;
            continue;
        }
        if inside {
            total += 1;
            let first = l.split_whitespace().next().unwrap_or("");
            let card_like = first.starts_with('.')
                || (first.len() <= 24
                    && first
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic())
                    && l.split_whitespace().count() >= 2);
            if !card_like {
                odd += 1;
            }
        }
    }
    total > 0 && odd * 2 > total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extmodel::lines::split_logical;

    fn codes(text: &str) -> (Vec<String>, bool) {
        let r = scan_safety(text, &split_logical(text));
        (
            r.issues
                .into_iter()
                .filter(|i| i.severity == Severity::Refused)
                .map(|i| i.code)
                .collect(),
            r.encrypted,
        )
    }

    #[test]
    fn refuses_control_shell_code_loading_and_escaping_includes() {
        let text = ".subckt a 1 2\n.control\nshell rm -rf x\n.endc\n.include ../../etc/passwd\n.lib /abs/models.lib tt\n.include sub/ok.lib\n.lib section1\n.include ~/x.lib\n.osdi evil.osdi\nR1 1 2 `whoami`\n.ends\n";
        let (refused, encrypted) = codes(text);
        assert_eq!(
            refused,
            vec![
                "runs_commands",
                "runs_commands",
                "include_refused",
                "runs_commands",
                "shell_command"
            ]
        );
        assert!(!encrypted);
    }

    #[test]
    fn plain_protect_block_is_fine_and_gibberish_is_encrypted() {
        let plain = ".subckt a 1 2\n.prot\nR1 1 2 1k\nC1 1 2 1p\n.unprot\n.ends\n";
        assert_eq!(codes(plain), (vec![], false));
        let enc =
            ".subckt a 1 2\n.prot\nQx9#@!lkjh2398asdf==\nZZ0912kjhasd8&^%asd\n.unprot\n.ends\n";
        assert_eq!(codes(enc), (vec!["encrypted".to_owned()], true));
    }
}
