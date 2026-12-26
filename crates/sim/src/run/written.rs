// SPDX-License-Identifier: GPL-3.0-or-later
//! The files a control block writes in the run folder.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::SimError;

/// The names in `dir` before the run, to tell them from what the run writes.
pub(crate) fn names(dir: &Path) -> HashSet<OsString> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.file_name()))
        .collect()
}

/// The files that are new in `dir`, oldest first, without LunarSchem's own and ngspice's logs.
fn new_files(dir: &Path, before: &HashSet<OsString>) -> Vec<PathBuf> {
    let mut found: Vec<(SystemTime, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let e = e.ok()?;
            let name = e.file_name();
            let own = name.to_str().is_some_and(|n| {
                n.starts_with("preview.") || n.ends_with("check.log") || n == "bsim4.out"
            });
            let meta = e.metadata().ok()?;
            (meta.is_file() && !own && !before.contains(&name))
                .then(|| Some((meta.modified().ok()?, e.path())))?
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, path)| path).collect()
}

/// Every raw file the run wrote, one after another, as one raw file of several plots.
///
/// # Errors
/// [`SimError::LimitExceeded`] when they are larger than `max` together.
pub(crate) fn raw_results(
    dir: &Path,
    before: &HashSet<OsString>,
    max: usize,
) -> Result<Vec<u8>, SimError> {
    let mut all = Vec::new();
    for path in new_files(dir, before) {
        let Ok(mut file) = fs::File::open(&path) else {
            continue;
        };
        let mut head = [0; 6];
        if file.read_exact(&mut head).is_err() || &head != b"Title:" {
            continue;
        }
        let size = file.metadata().map_or(0, |m| m.len());
        if usize::try_from(size).map_or(true, |size| size.saturating_add(all.len()) > max) {
            return Err(SimError::LimitExceeded(
                "the result files are too large: save fewer signals, turn off Save device \
                 currents (`--no-currents`), or simulate a shorter time",
            ));
        }
        all.extend_from_slice(&head);
        file.read_to_end(&mut all)
            .map_err(|e| SimError::ExecutionFailed(format!("cannot read the results: {e}")))?;
    }
    Ok(all)
}

/// Copy the testbench's own output files to `folder`, where xschem would have left them.
pub(crate) fn keep(dir: &Path, before: &HashSet<OsString>, own: &str, folder: &Path) {
    let files: Vec<PathBuf> = new_files(dir, before)
        .into_iter()
        .filter(|p| p.file_name().is_some_and(|n| n != own))
        .collect();
    if files.is_empty() || fs::create_dir_all(folder).is_err() {
        return;
    }
    for path in files {
        if let Some(name) = path.file_name() {
            // A file that cannot be copied is not a reason to lose the results.
            let _ = fs::copy(&path, folder.join(name));
        }
    }
}
