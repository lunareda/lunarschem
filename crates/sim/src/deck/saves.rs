// SPDX-License-Identifier: GPL-3.0-or-later
//! The `.save` file a testbench includes but nobody has written yet.
//!
//! Some PDK testbenches include `<name>.save`, which their launcher in the original editor
//! writes just before the run: one line per operating-point value of each transistor. Without
//! it ngspice stops at the include. [`supply_save_file`] writes the same lines from the circuit.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::deck::trim::{Statement, include_target, read_all};

const MOS: &[&str] = &[
    "ids", "gm", "gds", "vth", "vgs", "vdss", "vds", "cgg", "cgsol", "cgdol",
];
const BIPOLAR: &[&str] = &[
    "gm", "go", "gmu", "gpi", "gx", "vbe", "vbc", "ib", "ic", "cbe", "cbc", "cbep", "cbcp",
];
const MAX_DEPTH: usize = 16;

/// The folders a start-up file adds to `sourcepath`, with `$PDK_ROOT` and `$PDK` filled in.
#[must_use]
pub fn source_dirs(spiceinit: &str, var: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let root = var("PDK_ROOT").unwrap_or_default();
    let pdk = var("PDK").unwrap_or_default();
    spiceinit
        .lines()
        .filter(|line| {
            let mut words = line.split_whitespace();
            words.next() == Some("setcs") && words.next() == Some("sourcepath")
        })
        .flat_map(str::split_whitespace)
        .map(|word| {
            word.trim_matches(['(', ')', '"'])
                .replace("$PDK_ROOT", &root)
                .replace("$PDK", &pdk)
        })
        .filter(|word| Path::new(word).is_absolute())
        .map(PathBuf::from)
        .collect()
}

/// `deck` pointing at a `.save` file written into `run_dir`, when it includes one that is not
/// in `dir`. `None` when nothing is missing or the circuit cannot be read.
#[must_use]
pub fn supply_save_file(
    deck: &str,
    dir: &Path,
    run_dir: &Path,
    search: &[PathBuf],
) -> Option<String> {
    let missing: Vec<&str> = deck
        .lines()
        .filter(|line| {
            let first = line.split_whitespace().next().unwrap_or("");
            (first.eq_ignore_ascii_case(".include") || first.eq_ignore_ascii_case(".inc"))
                && include_target(line).is_some_and(|(path, _)| {
                    path.to_ascii_lowercase().ends_with(".save") && !dir.join(path).is_file()
                })
        })
        .collect();
    if missing.is_empty() {
        return None;
    }
    let rest: String = deck
        .lines()
        .filter(|line| !missing.contains(line))
        .flat_map(|line| [line, "\n"])
        .collect();
    let file = run_dir.join("devices.save");
    std::fs::write(&file, save_lines(&read_all(&rest, dir, search)?)).ok()?;
    let include = format!(".include \"{}\"", file.display());
    let mut first = true;
    let out: Vec<&str> = deck
        .lines()
        .filter_map(|line| {
            if !missing.contains(&line) {
                return Some(line);
            }
            std::mem::take(&mut first).then_some(include.as_str())
        })
        .collect();
    Some(out.join("\n") + "\n")
}

/// `.save all`, then each transistor's values, by its path through the subcircuits.
fn save_lines(all: &[Statement]) -> String {
    let mut subckts: HashMap<String, Vec<&Statement>> = HashMap::new();
    let mut top = Vec::new();
    let mut open: Vec<String> = Vec::new();
    let mut control = false;
    for statement in all {
        match statement.first.as_str() {
            ".subckt" => {
                let name = statement.text.split_whitespace().nth(1).unwrap_or("");
                open.push(name.to_ascii_lowercase());
            }
            ".ends" => {
                open.pop();
            }
            ".control" => control = true,
            ".endc" => control = false,
            _ => match open.last() {
                Some(name) => subckts.entry(name.clone()).or_default().push(statement),
                None if !control => top.push(statement),
                None => {}
            },
        }
    }
    let mut out = String::from(".save all\n");
    visit(&top, &subckts, "", 0, &mut out);
    out
}

fn visit(
    body: &[&Statement],
    subckts: &HashMap<String, Vec<&Statement>>,
    path: &str,
    depth: usize,
    out: &mut String,
) {
    for statement in body {
        let words: Vec<String> = statement
            .text
            .split_whitespace()
            .filter(|w| *w != "+")
            .map(str::to_ascii_lowercase)
            .collect();
        let Some(name) = words.first() else {
            continue;
        };
        if name.starts_with('x') && depth < MAX_DEPTH {
            let called = words
                .iter()
                .skip(1)
                .take_while(|w| !w.contains('=') && *w != "params:")
                .last();
            if let Some(inner) = called.and_then(|c| subckts.get(c)) {
                visit(inner, subckts, &format!("{path}{name}."), depth + 1, out);
            }
            continue;
        }
        // Resistors and varactors are Verilog-A `n` devices too; only the transistors are asked.
        let (letter, values) = match name.chars().next() {
            Some('n') if words.iter().any(|w| w.contains("mos") && w.contains("psp")) => ('n', MOS),
            Some('q') => ('q', BIPOLAR),
            _ => continue,
        };
        if path.is_empty() {
            continue;
        }
        for value in values {
            out.push_str(&format!(".save @{letter}.{path}{name}[{value}]\n"));
        }
    }
}
