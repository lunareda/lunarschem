// SPDX-License-Identifier: GPL-3.0-or-later
//! Paths as Tcl writes them: with `/` on every system. On Windows a path can also start with a
//! drive, as in `C:/pdk`, whose colon does not separate two folders of a list.

/// Whether `path` starts at the root of the files, or of a drive.
pub(crate) fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || (cfg!(windows) && has_drive(path))
}

fn has_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

/// The folders of `XSCHEM_LIBRARY_PATH`, which `:` separates, and on Windows also `;`.
pub(crate) fn library_folders(list: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, c) in list.char_indices() {
        let folder = list.get(start..).unwrap_or_default().trim_start();
        let after_drive = cfg!(windows) && has_drive(folder) && {
            let first = list.len() - folder.len();
            at == first + 1
        };
        if (c == ':' && !after_drive) || (cfg!(windows) && c == ';') {
            out.push(list.get(start..at).unwrap_or_default());
            start = at + 1;
        }
    }
    out.push(list.get(start..).unwrap_or_default());
    out.retain(|folder| !folder.trim().is_empty());
    out
}

pub(crate) fn join_paths(parts: &[String]) -> String {
    let mut acc = String::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        if is_absolute(part) || acc.is_empty() {
            acc = part.clone();
        } else {
            if !acc.ends_with('/') {
                acc.push('/');
            }
            acc.push_str(part);
        }
    }
    acc
}

pub(crate) fn path_dirname(p: &str) -> String {
    let trimmed = p.trim_end_matches('/');
    match trimmed.rsplit_once('/') {
        Some(("", _)) => "/".to_owned(),
        Some((dir, _)) => dir.to_owned(),
        None => ".".to_owned(),
    }
}

pub(crate) fn normalize_path(p: &str, cwd: &str) -> String {
    let slashes = |path: &str| {
        if cfg!(windows) {
            path.replace('\\', "/")
        } else {
            path.to_owned()
        }
    };
    let (p, cwd) = (slashes(p), slashes(cwd));
    let abs = if is_absolute(&p) {
        p
    } else {
        join_paths(&[cwd, p])
    };
    let leading_slash = abs.starts_with('/');
    // `..` does not go above the drive.
    let root = usize::from(cfg!(windows) && has_drive(&abs));
    let mut stack: Vec<&str> = Vec::new();
    for seg in abs.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if stack.len() > root && stack.last() != Some(&"..") {
                    stack.pop();
                } else if !leading_slash && root == 0 {
                    stack.push("..");
                }
            }
            other => stack.push(other),
        }
    }
    if leading_slash {
        format!("/{}", stack.join("/"))
    } else if stack.is_empty() {
        ".".to_owned()
    } else {
        stack.join("/")
    }
}
