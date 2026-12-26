// SPDX-License-Identifier: GPL-3.0-or-later
//! Give the in-browser ngspice only the device definitions the circuit uses, as a native run does.

use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

/// Where the worker mounts the model files (`mountModelFiles` in `sim/ngspice_worker.js`).
const WORK: &str = "/work";

/// `deck` with what it uses of `files` written into it, and the files that are still needed
/// beside it. Both stay as they are when the includes cannot all be read.
pub(super) fn only_used(
    deck: String,
    mut files: Vec<(String, String)>,
) -> (String, Vec<(String, String)>) {
    let mounted = mounted(&files);
    let trimmed = lunarschem_sim::trim::trim_deck_from(&deck, Path::new(WORK), &[], &|path| {
        let index = *mounted.get(&plain(path))?;
        files.get(index).map(|(_, text)| text.clone().into_bytes())
    });
    let Some(trimmed) = trimmed else {
        return (deck, files);
    };
    // Everything included is in the deck now. Only a file the deck still names goes with it.
    files.retain(|(name, _)| trimmed.contains(name.rsplit('/').next().unwrap_or(name)));
    (trimmed, files)
}

/// The paths the worker writes, each with the file it holds.
fn mounted(files: &[(String, String)]) -> HashMap<PathBuf, usize> {
    let work = Path::new(WORK);
    let mut paths = HashMap::new();
    let mut claimed = BTreeSet::new();
    for (index, (name, _)) in files.iter().enumerate() {
        // A later file with the same path is written over an earlier one.
        paths.insert(plain(&work.join(name)), index);
        if let Some((_, inside)) = name.split_once('/') {
            paths.insert(plain(&work.join(inside)), index);
        }
        let base = name.rsplit('/').next().unwrap_or(name);
        if claimed.insert(base) {
            paths.insert(plain(&work.join(base)), index);
        }
    }
    paths
}

/// `path` without `.` and `..`.
fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}
