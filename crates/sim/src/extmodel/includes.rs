// SPDX-License-Identifier: GPL-3.0-or-later
//! Following `.include` and `.lib` lines.
//!
//! A model file often pulls in a second file: `.include TL07x_common.lib` or
//! `.lib models.lib typical`. [`inline_includes`] replaces each such line with
//! the text of the file it names, so an imported model carries everything it
//! needs and its netlist still works on its own and in the web app. Finding the
//! file is the caller's job (a [`IncludeResolver`]): the engine looks in the
//! model's folder or zip, then in the project, and reads any other path only
//! after the user has allowed it.
//!
//! Every included file goes through the same safety scan as the model itself,
//! one file at a time so a refusal names the file and its own line. Depth, file
//! count and total size are capped, and a file that includes itself is caught.
//!
//! [`includes_outside_folder`] is the check for decks the user wrote: their own
//! includes are followed wherever they point (as ngspice does), but one outside
//! the project folder does not travel when the project is shared or opened in
//! the web app, so the app warns about it.

use serde::Serialize;

use super::lines::{split_logical, words};
use super::pdk_mix::flatten_lib_section;
use super::safety::scan_safety;
use super::{MAX_MODEL_FILE_BYTES, Severity};

/// One `.include` / `.lib <file>` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeRef {
    /// 1-based line number.
    pub line: usize,
    /// The path as written, without quotes.
    pub path: String,
    /// The section of a `.lib <file> <section>` line.
    pub section: Option<String>,
}

/// What a resolver found for one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// The file's text. `key` is unique per real file (to catch loops), `shown`
    /// is how the user should see it, and `dir` is where its own includes are
    /// looked up.
    File {
        key: String,
        shown: String,
        dir: String,
        text: String,
    },
    /// The file exists outside the allowed folders; reading it needs the user's
    /// okay. `real_path` is the path after links are followed.
    NeedsApproval {
        real_path: String,
    },
    Missing,
    Refused(String),
}

/// Finds the file an include names, relative to `dir` (the including file's folder).
pub trait IncludeResolver {
    fn resolve(&mut self, dir: &str, path: &str) -> Found;
}

/// How an include ended up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IncludeState {
    Included,
    NeedsApproval,
    Missing,
    Refused,
}

/// One include line and what became of it, for the user and the import record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IncludeStatus {
    /// Line in the file that holds the include (the top file or an included one).
    pub line: usize,
    /// The file that holds the include line.
    pub in_file: String,
    pub path: String,
    pub state: IncludeState,
    /// Where the text came from (`Included`) or the real path (`NeedsApproval`).
    pub found_at: Option<String>,
    pub message: Option<String>,
}

/// Caps on what [`inline_includes`] reads.
#[derive(Debug, Clone, Copy)]
pub struct IncludeLimits {
    pub max_depth: usize,
    pub max_files: usize,
    pub max_total_bytes: usize,
}

impl Default for IncludeLimits {
    fn default() -> Self {
        Self {
            max_depth: 4,
            max_files: 32,
            max_total_bytes: MAX_MODEL_FILE_BYTES,
        }
    }
}

/// The `.include`, `.inc` and `.lib <file>` lines of `text`. A one-word `.lib
/// name` opens a section of the same file and is not an include.
#[must_use]
pub fn include_refs(text: &str) -> Vec<IncludeRef> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let ws = words(raw.trim());
        let Some(card) = ws.first().map(|w| w.to_ascii_lowercase()) else {
            continue;
        };
        if !matches!(card.as_str(), ".include" | ".inc" | ".lib") {
            continue;
        }
        let Some(path) = ws.get(1).map(|p| p.trim_matches(['"', '\'']).to_owned()) else {
            continue;
        };
        if card == ".lib" && ws.len() == 2 && !path.contains(['/', '\\', '.']) {
            continue;
        }
        let section = (card == ".lib").then(|| ws.get(2).cloned()).flatten();
        out.push(IncludeRef {
            line: i + 1,
            path,
            section,
        });
    }
    out
}

/// Paths a model's include may never name, whoever allows it: addresses,
/// variables and home-folder shorthand.
fn refused_path(path: &str) -> Option<&'static str> {
    if path.to_ascii_lowercase().contains("://") {
        Some("is a web address; download the file and add it instead")
    } else if path.contains(['$', '%', '`']) || path.starts_with('~') {
        Some("depends on a variable of this computer, which a model file may not use")
    } else {
        None
    }
}

/// Replace every include line of `text` that the resolver can find with the
/// file's text (one `.lib` section where one is named). Lines it cannot find
/// stay as they are and are reported, so the caller can ask for the file.
pub fn inline_includes(
    text: &str,
    shown: &str,
    dir: &str,
    resolver: &mut dyn IncludeResolver,
    limits: IncludeLimits,
) -> (String, Vec<IncludeStatus>) {
    let mut ctx = Ctx {
        resolver,
        limits,
        files: 0,
        bytes: text.len(),
        stack: Vec::new(),
        report: Vec::new(),
    };
    let out = ctx.inline(text, shown, dir, 0);
    (out, ctx.report)
}

struct Ctx<'r> {
    resolver: &'r mut dyn IncludeResolver,
    limits: IncludeLimits,
    files: usize,
    bytes: usize,
    stack: Vec<String>,
    report: Vec<IncludeStatus>,
}

/// The last line of a file can be without its end, and what is written next is no part of it.
pub fn end_line(text: &mut String) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
}

impl Ctx<'_> {
    fn inline(&mut self, text: &str, shown: &str, dir: &str, depth: usize) -> String {
        let refs = include_refs(text);
        if refs.is_empty() {
            return text.to_owned();
        }
        let mut out = String::with_capacity(text.len());
        for (i, raw) in text.lines().enumerate() {
            match refs.iter().find(|r| r.line == i + 1) {
                Some(r) => match self.follow(r, shown, dir, depth) {
                    Some(body) => out.push_str(&body),
                    None => out.push_str(raw),
                },
                None => out.push_str(raw),
            }
            out.push('\n');
        }
        out
    }

    fn status(&mut self, r: &IncludeRef, in_file: &str, state: IncludeState) -> &mut IncludeStatus {
        self.report.push(IncludeStatus {
            line: r.line,
            in_file: in_file.to_owned(),
            path: r.path.clone(),
            state,
            found_at: None,
            message: None,
        });
        let last = self.report.len() - 1;
        &mut self.report[last]
    }

    fn refuse(&mut self, r: &IncludeRef, in_file: &str, why: String) {
        self.status(r, in_file, IncludeState::Refused).message = Some(why);
    }

    /// The text that replaces one include line, or `None` to keep the line.
    fn follow(&mut self, r: &IncludeRef, in_file: &str, dir: &str, depth: usize) -> Option<String> {
        if let Some(why) = refused_path(&r.path) {
            self.refuse(r, in_file, format!("`{}` {why}", r.path));
            return None;
        }
        if depth >= self.limits.max_depth {
            self.refuse(r, in_file, "includes are nested too deeply".to_owned());
            return None;
        }
        let (key, shown, sub_dir, body) = match self.resolver.resolve(dir, &r.path) {
            Found::File {
                key,
                shown,
                dir,
                text,
            } => (key, shown, dir, text),
            Found::NeedsApproval { real_path } => {
                self.status(r, in_file, IncludeState::NeedsApproval)
                    .found_at = Some(real_path);
                return None;
            }
            Found::Missing => {
                self.status(r, in_file, IncludeState::Missing);
                return None;
            }
            Found::Refused(why) => {
                self.refuse(r, in_file, why);
                return None;
            }
        };
        if self.stack.contains(&key) {
            self.refuse(r, in_file, format!("`{shown}` includes itself"));
            return None;
        }
        self.files += 1;
        self.bytes = self.bytes.saturating_add(body.len());
        if self.files > self.limits.max_files || self.bytes > self.limits.max_total_bytes {
            self.refuse(
                r,
                in_file,
                "too many or too large included files".to_owned(),
            );
            return None;
        }
        if let Some(why) = included_file_problem(&body, &shown) {
            self.refuse(r, in_file, why);
            return None;
        }
        let body = match &r.section {
            Some(section) => match flatten_lib_section(&body, section) {
                Ok(b) => b,
                Err(e) => {
                    self.refuse(r, in_file, format!("`{shown}`: {e}"));
                    return None;
                }
            },
            None => body,
        };
        self.status(r, in_file, IncludeState::Included).found_at = Some(shown.clone());
        self.stack.push(key);
        let mut inner = self.inline(&body, &shown, &sub_dir, depth + 1);
        self.stack.pop();
        end_line(&mut inner);
        Some(format!(
            "* begin included file {shown}\n{}* end included file {shown}",
            inner
        ))
    }
}

/// Why an included file may not be copied in (a refused line, or encryption),
/// or `None` when it passes the same safety check as the model itself.
#[must_use]
pub fn included_file_problem(text: &str, shown: &str) -> Option<String> {
    let safety = scan_safety(text, &split_logical(text));
    if let Some(bad) = safety
        .issues
        .iter()
        .find(|i| i.severity == Severity::Refused && i.code != "include_outside_folder")
    {
        return Some(format!("`{shown}` line {}: {}", bad.line, bad.message));
    }
    safety.encrypted.then(|| format!("`{shown}` is encrypted"))
}

/// The models and subcircuits a file defines, in lower case.
#[must_use]
pub fn defined_names(text: &str) -> std::collections::BTreeSet<String> {
    split_logical(text)
        .lines
        .iter()
        .filter_map(|line| {
            let ws = words(&line.text);
            let first = ws.first()?;
            (first.eq_ignore_ascii_case(".model") || first.eq_ignore_ascii_case(".subckt"))
                .then(|| ws.get(1).map(|n| n.to_ascii_lowercase()))
                .flatten()
        })
        .collect()
}

/// Lexically clean a `/`-separated path: drop `.`, fold `..` (keeping a leading
/// `..` that goes above the start).
#[must_use]
pub fn clean_path(path: &str) -> String {
    let unified = path.replace('\\', "/");
    let absolute = unified.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in unified.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            p => parts.push(p),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

fn is_absolute(path: &str) -> bool {
    path.starts_with(['/', '\\']) || path.get(1..2) == Some(":")
}

/// Include lines of a deck the user wrote whose file lies outside `folder`, as
/// `(line, path)`. Pure path arithmetic (nothing is read). Paths built from a
/// variable, such as a PDK's model folder, are left out: they are set per
/// computer on purpose.
#[must_use]
pub fn includes_outside_folder(deck: &str, folder: &str) -> Vec<(usize, String)> {
    let windows = folder.get(1..2) == Some(":") || folder.contains('\\');
    let fold = |s: String| if windows { s.to_ascii_lowercase() } else { s };
    let root = fold(clean_path(folder));
    include_refs(deck)
        .into_iter()
        .filter(|r| !r.path.contains(['$', '%', '`']))
        .filter(|r| {
            // A home-folder path is never part of the project.
            if r.path.starts_with('~') {
                return true;
            }
            let full = if is_absolute(&r.path) {
                clean_path(&r.path)
            } else {
                clean_path(&format!("{folder}/{}", r.path))
            };
            let full = fold(full);
            !(full.starts_with(&format!("{root}/")) || full == root)
        })
        .map(|r| (r.line, r.path))
        .collect()
}

#[cfg(test)]
#[path = "includes_tests.rs"]
mod tests;
