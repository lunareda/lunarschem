// SPDX-License-Identifier: GPL-3.0-or-later
//! Gather a run's files from a project folder: the sources the `[digital] sources` patterns
//! name, the headers in the include folders and next to the sources, and the data files a
//! testbench reads. Every file must stay inside the project once links are followed.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{
    HdlError, HdlFile, HdlLanguage, MAX_RUN_BYTES, MAX_RUN_FILES, MAX_SOURCE_BYTES,
    check_relative_path, glob_match, is_python,
};

/// Most folder entries looked at while gathering files.
pub const MAX_WALK_ENTRIES: usize = 50_000;
/// Deepest folder looked into, counted from the project folder.
const MAX_DEPTH: usize = 16;
/// Header extensions copied from include folders and source folders.
const HEADER_EXTS: &[&str] = &["vh", "svh", "inc", "vinc", "v", "sv"];

/// What [`collect_project_files`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectFiles {
    /// Every file to stage, each once.
    pub files: Vec<HdlFile>,
    /// The sources, in pattern order and then by path.
    pub sources: Vec<String>,
}

/// Gather the files under `root` that `source_patterns` and `data_patterns` match, plus the
/// headers in `include_dirs` and in the sources' own folders. Hidden folders and `target`
/// are skipped.
///
/// # Errors
/// A path outside the project, a file that is not UTF-8 text, or a cap reached.
pub fn collect_project_files(
    root: &Path,
    source_patterns: &[String],
    include_dirs: &[String],
    data_patterns: &[String],
) -> Result<ProjectFiles, HdlError> {
    let root = lunarschem_files::real_path(root)
        .map_err(|e| HdlError::Invalid(format!("project folder {}: {e}", root.display())))?;
    let all = walk(&root)?;
    let mut found = ProjectFiles::default();
    let mut total = 0usize;

    for pattern in source_patterns {
        let mut matched: Vec<&String> = all
            .iter()
            .filter(|p| glob_match(pattern, p))
            .filter(|p| HdlLanguage::from_path(p).is_some() || is_python(p))
            .collect();
        matched.sort();
        for path in matched {
            // A Python test goes with the sources, and is not compiled.
            if is_python(path) {
                add(&root, path, &mut found.files, &mut total)?;
            } else if !found.sources.contains(path) {
                found.sources.push(path.clone());
                add(&root, path, &mut found.files, &mut total)?;
            }
        }
    }

    let mut header_dirs: Vec<String> = include_dirs.to_vec();
    for source in &found.sources {
        let dir = source.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
        if !header_dirs.contains(&dir) {
            header_dirs.push(dir);
        }
    }
    for dir in &header_dirs {
        if !dir.is_empty() {
            check_relative_path(dir)?;
        }
        for path in all.iter().filter(|p| is_header_in(p, dir)) {
            add(&root, path, &mut found.files, &mut total)?;
        }
    }
    for pattern in data_patterns {
        for path in all.iter().filter(|p| glob_match(pattern, p)) {
            add(&root, path, &mut found.files, &mut total)?;
        }
    }
    Ok(found)
}

fn is_header_in(path: &str, dir: &str) -> bool {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    parent == dir
        && name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| HEADER_EXTS.iter().any(|h| h.eq_ignore_ascii_case(ext)))
}

/// Read `rel` once into `files`, keeping to the caps and the project.
fn add(
    root: &Path,
    rel: &str,
    files: &mut Vec<HdlFile>,
    total: &mut usize,
) -> Result<(), HdlError> {
    if files.iter().any(|f| f.path == rel) {
        return Ok(());
    }
    check_relative_path(rel)?;
    if files.len() >= MAX_RUN_FILES {
        return Err(HdlError::TooLarge(format!(
            "more than {MAX_RUN_FILES} files to stage"
        )));
    }
    let real = lunarschem_files::real_path(root.join(rel))
        .map_err(|e| HdlError::Invalid(format!("{rel}: {e}")))?;
    if !real.starts_with(root) {
        return Err(HdlError::Invalid(format!(
            "{rel} leads outside the project folder"
        )));
    }
    let size = fs::metadata(&real).map(|m| m.len()).unwrap_or(u64::MAX);
    if size > MAX_SOURCE_BYTES as u64 {
        return Err(HdlError::TooLarge(format!(
            "{rel} is larger than {MAX_SOURCE_BYTES} bytes"
        )));
    }
    let bytes = fs::read(&real).map_err(|e| HdlError::Invalid(format!("{rel}: {e}")))?;
    *total = total.saturating_add(bytes.len());
    if *total > MAX_RUN_BYTES {
        return Err(HdlError::TooLarge(format!(
            "more than {MAX_RUN_BYTES} bytes to stage"
        )));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| HdlError::Invalid(format!("{rel} is not UTF-8 text")))?;
    files.push(HdlFile {
        path: rel.to_owned(),
        text,
    });
    Ok(())
}

/// Every file under `root` as a project-relative path with `/` separators, breadth first.
fn walk(root: &Path) -> Result<Vec<String>, HdlError> {
    let mut out = Vec::new();
    let mut queue: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 0)];
    let mut seen = 0usize;
    while let Some((dir, rel, depth)) = queue.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_WALK_ENTRIES {
                return Err(HdlError::TooLarge(format!(
                    "the project folder has more than {MAX_WALK_ENTRIES} entries"
                )));
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "target" {
                continue;
            }
            let child = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if depth < MAX_DEPTH {
                    queue.push((entry.path(), child, depth + 1));
                }
            } else {
                out.push(child);
            }
        }
    }
    out.sort();
    Ok(out)
}
