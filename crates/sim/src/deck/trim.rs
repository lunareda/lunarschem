// SPDX-License-Identifier: GPL-3.0-or-later
//! Load only the device definitions a circuit uses.
//!
//! A PDK library section defines every device of the process, and ngspice reads and builds all of
//! them before it simulates. [`trim_deck`] writes the included files into one deck and leaves out
//! the `.subckt` blocks and `.model` cards that nothing in the circuit names, directly or through
//! another definition. Every other line stays, so a definition that was wrongly left out makes
//! ngspice stop with an error; it cannot change a result.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 16;
const MAX_BYTES: usize = 512 * 1024 * 1024;

/// One statement: its line and the lines that continue it.
pub(crate) struct Statement {
    pub(crate) text: String,
    /// The first word, lower case.
    pub(crate) first: String,
}

/// `deck` with its includes written in and unused definitions left out, or `None` when the deck
/// includes nothing or something in it cannot be read the way ngspice would read it.
///
/// `dir` is where relative paths of the deck itself start from, and a bare file name not found
/// there is looked for in `search`, as ngspice's `sourcepath` does.
#[must_use]
pub fn trim_deck(deck: &str, dir: &Path, search: &[PathBuf]) -> Option<String> {
    trim_deck_from(deck, dir, search, &from_disk)
}

/// [`trim_deck`] with the included files read by `read`, which answers `None` for a path that
/// holds no file: the browser keeps its libraries in memory.
#[must_use]
pub fn trim_deck_from(
    deck: &str,
    dir: &Path,
    search: &[PathBuf],
    read: &dyn Fn(&Path) -> Option<Vec<u8>>,
) -> Option<String> {
    let (title, body) = deck.split_once('\n')?;
    let mut all = Vec::new();
    let mut reader = Reader {
        bytes: 0,
        included: 0,
        search: search.to_vec(),
        read_file: read,
    };
    reader.read(body, dir, None, 0, &mut all)?;
    if reader.included == 0 {
        return None;
    }
    let kept = used(&all)?;
    let mut out = String::with_capacity(deck.len());
    out.push_str(title);
    out.push('\n');
    let fragile = without_multiplier(&all);
    for (statement, keep) in all.iter().zip(kept) {
        if keep {
            push_statement(&mut out, statement, &fragile);
        }
    }
    out.push_str(".end\n");
    Some(out)
}

/// The statements of `deck` with its includes written in.
/// A bare file name not found from `dir` is looked for in `search`, as ngspice's `sourcepath` does.
pub(crate) fn read_all(deck: &str, dir: &Path, search: &[PathBuf]) -> Option<Vec<Statement>> {
    let mut all = Vec::new();
    let mut reader = Reader {
        bytes: 0,
        included: 0,
        search: search.to_vec(),
        read_file: &from_disk,
    };
    reader.read(deck, dir, None, 0, &mut all)?;
    Some(all)
}

struct Reader<'a> {
    read_file: &'a dyn Fn(&Path) -> Option<Vec<u8>>,
    bytes: usize,
    included: usize,
    search: Vec<PathBuf>,
}

impl Reader<'_> {
    /// Add the statements of `text`, or of its library section `section`, to `out`.
    fn read(
        &mut self,
        text: &str,
        dir: &Path,
        section: Option<&str>,
        depth: usize,
        out: &mut Vec<Statement>,
    ) -> Option<()> {
        let mut current: Option<String> = None;
        let mut found = section.is_none();
        let mut control = false;
        for statement in statements(text) {
            let words: Vec<&str> = statement.text.split_whitespace().take(3).collect();
            let first = statement.first.as_str();
            if first == ".lib" && is_marker(&statement.text) {
                current = words.get(1).map(|w| unquote(w).to_ascii_lowercase());
                found |= current.as_deref() == section;
                continue;
            }
            if first == ".endl" {
                current = None;
                continue;
            }
            // A section is wanted alone; a file read whole has no sections to choose from.
            if section.is_some() && current.is_some() && current.as_deref() != section {
                continue;
            }
            match first {
                ".control" => control = true,
                ".endc" => control = false,
                ".end" => continue,
                ".include" | ".inc" | ".lib" if !control => {
                    let (path, wanted) = include_target(&statement.text)?;
                    let (path, bytes) = self
                        .resolve(&path, dir)
                        .or_else(|| self.search.iter().find_map(|d| self.resolve(&path, d)))?;
                    self.bytes += bytes.len();
                    self.included += 1;
                    if depth >= MAX_DEPTH || self.bytes > MAX_BYTES {
                        return None;
                    }
                    let inner = String::from_utf8_lossy(&bytes);
                    let inner_dir = path.parent()?.to_path_buf();
                    self.read(&inner, &inner_dir, wanted.as_deref(), depth + 1, out)?;
                    continue;
                }
                _ => {}
            }
            out.push(statement);
        }
        found.then_some(())
    }

    /// The file `path` names from `dir`, and what it holds.
    fn resolve(&self, path: &str, dir: &Path) -> Option<(PathBuf, Vec<u8>)> {
        // A variable or `~` means a search only ngspice knows.
        if path.contains(['$', '~']) {
            return None;
        }
        let path = dir.join(path);
        let bytes = (self.read_file)(&path)?;
        Some((path, bytes))
    }
}

fn from_disk(path: &Path) -> Option<Vec<u8>> {
    path.is_file().then(|| std::fs::read(path).ok()).flatten()
}

/// `.lib <section>`, which opens a section, rather than `.lib <file> <section>`, which reads one.
fn is_marker(text: &str) -> bool {
    include_words(text).len() == 2
}

/// The words of a statement up to its comment, a quoted word kept whole.
fn include_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut rest = text.lines().next().unwrap_or("").trim();
    while !rest.is_empty() && !rest.starts_with(['$', ';']) && !rest.starts_with("//") {
        let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'');
        let (word, after) = match quote {
            Some(q) => rest[1..].split_once(q).unwrap_or((&rest[1..], "")),
            None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
        };
        words.push(word.to_owned());
        rest = after.trim_start();
    }
    words
}

/// The file, and the section of a `.lib`, that an include statement names.
pub(crate) fn include_target(text: &str) -> Option<(String, Option<String>)> {
    let words = include_words(text);
    match words.as_slice() {
        [keyword, path] if !keyword.eq_ignore_ascii_case(".lib") => Some((path.clone(), None)),
        [keyword, path, section] if keyword.eq_ignore_ascii_case(".lib") => {
            Some((path.clone(), Some(section.to_ascii_lowercase())))
        }
        _ => None,
    }
}

fn unquote(word: &str) -> &str {
    word.trim_matches(['"', '\''])
}

/// Split into statements; comment lines are dropped.
fn statements(text: &str) -> Vec<Statement> {
    let mut out: Vec<Statement> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        if trimmed.starts_with('+')
            && let Some(last) = out.last_mut()
        {
            last.text.push_str(line);
            last.text.push('\n');
            continue;
        }
        let first = trimmed
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        out.push(Statement {
            text: format!("{line}\n"),
            first,
        });
    }
    out
}

/// The subcircuits ngspice 47 mistakes a multiplier for, even `m=1`, which every PDK symbol
/// writes: those with a capacitor whose value depends on voltage, which it garbles, and those
/// with a `.param` of their own, where it counts `m` as one parameter too many. Only those that
/// never read `m` are listed.
fn without_multiplier(all: &[Statement]) -> HashSet<String> {
    let mut found = HashSet::new();
    let mut open: Option<(String, bool, bool)> = None;
    for statement in all {
        match statement.first.as_str() {
            ".subckt" => {
                let name = statement.text.split_whitespace().nth(1).unwrap_or("");
                open = Some((name.to_ascii_lowercase(), false, false));
            }
            ".ends" => {
                if let Some((name, true, false)) = open.take() {
                    found.insert(name);
                }
            }
            first => {
                if let Some((_, fragile, reads_m)) = open.as_mut() {
                    let text = statement.text.to_ascii_lowercase();
                    *fragile |= first == ".param" || first.starts_with('c') && text.contains("v(");
                    *reads_m |= names(&text).any(|n| n == "m");
                }
            }
        }
    }
    found
}

/// The statement, without `m=1` on an instance of one of `fragile`; `m=1` changes nothing.
fn push_statement(out: &mut String, statement: &Statement, fragile: &HashSet<String>) {
    if statement.first.starts_with('x') && names(&statement.text).any(|n| fragile.contains(&n)) {
        for line in statement.text.lines() {
            let words: Vec<&str> = line
                .split_whitespace()
                .filter(|w| !w.eq_ignore_ascii_case("m=1"))
                .collect();
            out.push_str(&words.join(" "));
            out.push('\n');
        }
    } else {
        out.push_str(&statement.text);
    }
}

/// Every name a statement could be referring to.
fn names(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| c.is_whitespace() || "+(),={}'\":*/".contains(c))
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
}

/// The name a definition answers to: `nfet.3`, one size range of `nfet`, answers to `nfet`.
fn base_name(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    match name.rsplit_once('.') {
        Some((base, bin)) if !bin.is_empty() && bin.bytes().all(|b| b.is_ascii_digit()) => {
            base.to_owned()
        }
        _ => name,
    }
}

/// Which statements to keep. `None` when a `.subckt` is left open.
fn used(all: &[Statement]) -> Option<Vec<bool>> {
    // The definitions, as ranges of statements, by name; the rest is the circuit itself.
    let mut units: HashMap<String, Vec<std::ops::Range<usize>>> = HashMap::new();
    let mut keep = vec![false; all.len()];
    let mut roots = Vec::new();
    let mut depth = 0usize;
    let mut open = (0, String::new());
    for (at, statement) in all.iter().enumerate() {
        let second = || statement.text.split_whitespace().nth(1).unwrap_or("");
        match statement.first.as_str() {
            ".subckt" => {
                if depth == 0 {
                    open = (at, second().to_ascii_lowercase());
                }
                depth += 1;
            }
            ".ends" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    units
                        .entry(open.1.clone())
                        .or_default()
                        .push(open.0..at + 1);
                }
            }
            ".model" if depth == 0 => {
                let name = second().split('(').next().unwrap_or("");
                units.entry(base_name(name)).or_default().push(at..at + 1);
            }
            _ if depth == 0 => {
                keep[at] = true;
                roots.push(at);
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let mut seen = HashSet::new();
    while let Some(at) = roots.pop() {
        for name in names(&all[at].text) {
            if !seen.insert(name.clone()) {
                continue;
            }
            let base = base_name(&name);
            for range in units
                .get(&name)
                .or_else(|| units.get(&base))
                .into_iter()
                .flatten()
            {
                for i in range.clone() {
                    keep[i] = true;
                    roots.push(i);
                }
            }
        }
    }
    Some(keep)
}
