// SPDX-License-Identifier: GPL-3.0-or-later
//! Every place a program reached through links sits, for finding the files installed with it.
//!
//! A tool's support files (ngspice's scripts and libraries, xschem's symbol library, a second
//! build of GHDL) live in folders beside the program: `bin/../share`, `bin/../lib`. When the
//! program found on `PATH` is a link, those folders can be beside the link or beside the real
//! file, and a setup may use both: a link in `~/.local/bin` whose `~/.local/lib` holds a rebuilt
//! library, pointing at an install whose own `share` folder holds the scripts. [`link_chain`]
//! lists every place to look, the link first, so each file is taken from the first place that has
//! it. It works the same on macOS, Linux and Windows.

use std::fs;
use std::path::{Path, PathBuf};

use crate::MAX_LINKS;

/// `path` as given, then each link its chain of links passes through, then the real file with
/// every link in its folders resolved; each place once, in that order.
///
/// Nothing here fails: a link that cannot be read ends the chain, and a path that cannot be
/// resolved is left out, so the list always starts with `path` itself. Windows paths come back
/// without the `\\?\` prefix that resolving adds, so they can be shown and handed to other
/// programs.
#[must_use]
pub fn link_chain(path: &Path) -> Vec<PathBuf> {
    let mut out = vec![path.to_path_buf()];
    let mut current = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        // Fails for anything that is not a link.
        let Ok(next) = fs::read_link(&current) else {
            break;
        };
        let next = without_verbatim_prefix(&next);
        current = match current.parent() {
            // `join` keeps an absolute `next` as it is.
            Some(parent) => parent.join(next),
            None => next,
        };
        push_new(&mut out, tidy(&current));
    }
    if let Ok(real) = fs::canonicalize(path) {
        push_new(&mut out, without_verbatim_prefix(&real));
    }
    out
}

/// `path` with its folder resolved, so `bin/../Cellar/x/bin/tool` reads as the folder it is.
/// The file itself is kept, even when it is a link.
fn tidy(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => fs::canonicalize(dir).map_or_else(
            |_| path.to_path_buf(),
            |d| without_verbatim_prefix(&d).join(name),
        ),
        _ => path.to_path_buf(),
    }
}

fn push_new(out: &mut Vec<PathBuf>, path: PathBuf) {
    if !out.contains(&path) {
        out.push(path);
    }
}

/// The real place of `path`, with every link resolved, as [`fs::canonicalize`] gives it but
/// without the `\\?\` prefix Windows adds: a `/` does not separate folders in such a path, and
/// many programs cannot read it. Use this instead of `canonicalize` everywhere.
///
/// # Errors
/// When `path` does not exist or cannot be read.
pub fn real_path(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    fs::canonicalize(path).map(|real| without_verbatim_prefix(&real))
}

/// `path` without the `\\?\` (or `\\?\UNC\`) prefix Windows adds when a path is resolved, which
/// many programs cannot read. Paths on other systems, and paths that need the prefix (no drive
/// letter or server after it), are returned unchanged.
#[must_use]
pub fn without_verbatim_prefix(path: &Path) -> PathBuf {
    if !cfg!(windows) {
        return path.to_path_buf();
    }
    path.to_str()
        .and_then(strip_verbatim)
        .map_or_else(|| path.to_path_buf(), PathBuf::from)
}

/// The plain form of a verbatim Windows path, or `None` when `text` is not one that has a plain
/// form.
fn strip_verbatim(text: &str) -> Option<String> {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return (!rest.is_empty()).then(|| format!(r"\\{rest}"));
    }
    let rest = text.strip_prefix(r"\\?\")?;
    let mut chars = rest.chars();
    let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    (drive && chars.next() == Some(':')).then(|| rest.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{real_path, strip_verbatim};

    #[test]
    fn verbatim_windows_paths_lose_only_their_prefix() {
        assert_eq!(
            strip_verbatim(r"\\?\C:\Spice64\bin\ngspice.exe").as_deref(),
            Some(r"C:\Spice64\bin\ngspice.exe")
        );
        assert_eq!(
            strip_verbatim(r"\\?\UNC\server\tools\ngspice.exe").as_deref(),
            Some(r"\\server\tools\ngspice.exe")
        );
        // A volume name has no plain form, and a plain path is not verbatim.
        assert_eq!(strip_verbatim(r"\\?\Volume{1234}\bin\ngspice.exe"), None);
        assert_eq!(strip_verbatim(r"C:\Spice64\bin\ngspice.exe"), None);
    }

    /// On Windows the resolved folder of a workspace came back in a form in which `/` does not
    /// separate folders, so its `ferroschem.toml` and libraries were not found.
    #[test]
    fn a_real_path_takes_a_slash() -> std::io::Result<()> {
        let real = real_path(env!("CARGO_MANIFEST_DIR"))?;
        assert!(std::path::Path::new(&format!("{}/src/lib.rs", real.display())).is_file());
        assert!(!real.to_string_lossy().starts_with(r"\\?\"));
        Ok(())
    }
}
