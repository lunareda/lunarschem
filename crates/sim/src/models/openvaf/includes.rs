// SPDX-License-Identifier: GPL-3.0-or-later
//! The files a Verilog-A source on disk pulls in with `` `include ``.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::SimError;
use crate::veriloga::MAX_VERILOGA_BYTES;

/// Most files one model may include, directly or through another.
const MAX_INCLUDES: usize = 256;

/// The folders to search and the text of every included file found in them.
#[derive(Debug, Default)]
pub(super) struct Includes {
    pub dirs: Vec<PathBuf>,
    /// Goes into the cache key: the model is compiled again when an included file changes.
    pub text: String,
}

/// Find what `source`, the file at `path`, includes. A name that is not beside the files is left
/// to the compiler, which has the standard ones (`constants.vams`) built in.
///
/// # Errors
/// When a file is outside `allowed`, or the files are too many or too large.
pub(super) fn find(
    path: &Path,
    source: &str,
    allowed: Option<&[PathBuf]>,
) -> Result<Includes, SimError> {
    let mut found = Includes::default();
    let root = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    found.dirs.push(root.clone());
    let mut seen = BTreeSet::from([path.to_path_buf()]);
    let mut waiting = vec![(root.clone(), source.to_owned())];
    while let Some((dir, text)) = waiting.pop() {
        for name in names(&text) {
            let Some(file) = [&dir, &root]
                .iter()
                .find_map(|d| lunarschem_files::real_path(d.join(name)).ok())
                .filter(|f| f.is_file())
            else {
                continue;
            };
            if !seen.insert(file.clone()) {
                continue;
            }
            if allowed.is_some_and(|dirs| {
                !dirs
                    .iter()
                    .filter_map(|d| lunarschem_files::real_path(d).ok())
                    .any(|d| file.starts_with(d))
            }) {
                return Err(SimError::UnsafeDeck(format!(
                    "Verilog-A source includes `{}`, which is outside allowed_source_dirs",
                    file.display()
                )));
            }
            if seen.len() > MAX_INCLUDES {
                return Err(SimError::LimitExceeded("too many included Verilog-A files"));
            }
            let size = fs::metadata(&file).map_or(0, |m| m.len());
            let left = MAX_VERILOGA_BYTES.saturating_sub(found.text.len());
            if usize::try_from(size).map_or(true, |s| s > left) {
                return Err(SimError::LimitExceeded(
                    "included Verilog-A files exceed MAX_VERILOGA_BYTES",
                ));
            }
            let text = fs::read(&file)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .map_err(|e| {
                    SimError::InvalidConfig(format!("failed to read `{}`: {e}", file.display()))
                })?;
            found.text.push_str(&format!("\n// {name}\n{text}"));
            let own = file.parent().unwrap_or(&root).to_path_buf();
            if !found.dirs.contains(&own) {
                found.dirs.push(own.clone());
            }
            waiting.push((own, text));
        }
    }
    Ok(found)
}

/// The names in the `` `include "name" `` lines of `text`.
fn names(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter_map(|line| {
        let rest = line.trim_start().strip_prefix("`include")?.trim_start();
        let name = rest.strip_prefix('"')?.split('"').next()?;
        (!name.is_empty()).then_some(name)
    })
}
