// SPDX-License-Identifier: GPL-3.0-or-later
//! Leaving the currents of single devices inside a layout out of a result file.
//!
//! With "Save device currents", ngspice writes some currents for each device. A layout has a device for
//! every finger of a transistor, so thousands of traces come that no part of a schematic stands for: 74 MB in
//! place of 0.1 MB for a small regulator. ngspice cannot be told to leave some out, so they are dropped
//! while the file is read.

use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

/// More variables than this are no result of ours.
const MAX_VARIABLES: usize = 1 << 20;
/// Longest line of a header.
const MAX_LINE: u64 = 64 * 1024;
/// Name of the instance that holds a cell's layout, as ngspice writes it in a path.
const INSTANCE: &str = ".xlayout.";

/// Whether `deck` takes a cell from its layout.
pub(super) fn has_layout(deck: &str) -> bool {
    deck.lines().any(|line| {
        let name = line.split_whitespace().next();
        name.is_some_and(|n| n.eq_ignore_ascii_case("Xlayout"))
    })
}

fn is_inner_current(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains('@') && name.contains(INSTANCE)
}

/// The binary result file at `path` without those currents, at most `max_bytes` long. `None` when it is not
/// one that this can read, so that it is taken as it is.
pub(super) fn read_without_inner_currents(path: &Path, max_bytes: usize) -> Option<Vec<u8>> {
    let mut input = BufReader::with_capacity(1 << 20, File::open(path).ok()?);
    let mut out = Vec::new();
    while !input.fill_buf().ok()?.is_empty() {
        copy_plot(&mut input, &mut out, max_bytes)?;
    }
    (!out.is_empty()).then_some(out)
}

fn copy_plot(input: &mut impl BufRead, out: &mut Vec<u8>, max_bytes: usize) -> Option<()> {
    let (mut variables, mut points, mut complex) = (0_usize, 0_usize, false);
    let mut before = Vec::new();
    loop {
        let line = read_line(input)?;
        let (key, value) = line.split_once(':').unwrap_or((&line, ""));
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "flags" => {
                let flags = value.to_ascii_lowercase();
                if flags.contains("unpadded") {
                    return None;
                }
                complex = flags.contains("complex");
            }
            "no. variables" => variables = value.parse().ok()?,
            "no. points" => points = value.parse().ok()?,
            "variables" => break,
            _ => {}
        }
        before.push(line);
    }
    if variables > MAX_VARIABLES {
        return None;
    }
    let mut kept = Vec::new();
    let mut keep = Vec::with_capacity(variables);
    for _ in 0..variables {
        let line = read_line(input)?;
        let mut fields = line.split_whitespace().skip(1);
        let (name, kind) = (fields.next()?, fields.next()?);
        let wanted = !is_inner_current(name);
        if wanted {
            kept.push(format!("\t{}\t{name}\t{kind}\n", kept.len()));
        }
        keep.push(wanted);
    }
    if !read_line(input)?.trim().eq_ignore_ascii_case("binary:") {
        return None;
    }
    for line in before {
        if line.to_ascii_lowercase().starts_with("no. variables:") {
            out.extend_from_slice(format!("No. Variables: {}\n", kept.len()).as_bytes());
        } else {
            out.extend_from_slice(line.as_bytes());
        }
    }
    out.extend_from_slice(b"Variables:\n");
    out.extend_from_slice(kept.concat().as_bytes());
    out.extend_from_slice(b"Binary:\n");
    let width = if complex { 16 } else { 8 };
    let mut row = vec![0; variables.checked_mul(width)?];
    for _ in 0..points {
        input.read_exact(&mut row).ok()?;
        for (value, wanted) in row.chunks_exact(width).zip(&keep) {
            if *wanted {
                out.extend_from_slice(value);
            }
        }
        if out.len() > max_bytes {
            return None;
        }
    }
    Some(())
}

/// The next line with its end. `None` at the end of the file, or when it is no text.
fn read_line(input: &mut impl BufRead) -> Option<String> {
    let mut line = String::new();
    let read = input.by_ref().take(MAX_LINE).read_line(&mut line).ok()?;
    (read > 0).then_some(line)
}

/// Whether a results file holds nothing but ngspice's table of constants, which it writes when no
/// analysis gave a result.
pub(super) fn only_constants(raw: &[u8]) -> bool {
    const NAME: &[u8] = b"Plotname:";
    let mut names = raw
        .windows(NAME.len())
        .enumerate()
        .filter(|(_, w)| *w == NAME)
        .map(|(at, _)| {
            let rest = raw.get(at + NAME.len()..).unwrap_or_default();
            let end = rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
            rest.get(..end).unwrap_or_default().trim_ascii()
        })
        .peekable();
    names.peek().is_some() && names.all(|name| name == b"constants")
}

#[cfg(test)]
mod tests {
    use super::only_constants;

    #[test]
    fn a_file_with_only_the_constants_has_no_results() {
        assert!(only_constants(
            b"Title: x\nPlotname: constants\nFlags: complex\n"
        ));
        let run = b"Plotname: constants\nPlotname: Transient Analysis\nFlags: real\n";
        assert!(!only_constants(run));
        assert!(!only_constants(b"Plotname: Operating Point\n"));
        assert!(!only_constants(b""));
    }
}
