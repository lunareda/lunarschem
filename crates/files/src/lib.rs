// SPDX-License-Identifier: GPL-3.0-or-later
//! Replacing a file so that a crash or a full disk leaves either the old
//! content or the new one, finding the files a design names ([`search`]), and
//! finding the files installed with a program reached through links
//! ([`links`]), and giving files names a circuit line can hold ([`plain_names`]). Used by the native hosts (desktop and CLI) for every design
//! file they read or write, and by the native tool runners; the web build has
//! no file system.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub mod links;
pub mod plain_names;
pub mod search;
pub use links::{link_chain, real_path, without_verbatim_prefix};
pub use search::AssetSearch;

/// Links followed before a path is taken to be a loop.
const MAX_LINKS: usize = 40;
/// Temporary names tried before giving up.
const MAX_TEMPORARY_NAMES: u32 = 100;

/// Write `bytes` to `path` through a temporary file that is renamed over it.
///
/// # Errors
/// The error of the write, or of the rename that puts the file in place.
///
/// An existing file keeps its permissions and a symbolic link stays a link.
/// Where no temporary file can be made beside the target, the file is written
/// directly.
pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let Some(target) = follow_links(path) else {
        return fs::write(path, bytes);
    };
    let permissions = match fs::metadata(&target) {
        Ok(meta) if meta.is_file() => {
            // A rename would replace a write-protected file; refuse as a write does.
            OpenOptions::new().write(true).open(&target)?;
            Some(meta.permissions())
        }
        // A device or a pipe is written to, never replaced.
        Ok(_) => return fs::write(path, bytes),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    let (temporary, mut file) = match create_temporary(&target, permissions.is_some()) {
        Ok(created) => created,
        // Only where writing in place cannot lose what a full disk would.
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
            ) =>
        {
            return fs::write(path, bytes);
        }
        Err(err) => return Err(err),
    };
    if let Some(permissions) = permissions
        && file.set_permissions(permissions).is_err()
    {
        // Some file systems refuse this; writing in place keeps them.
        drop(file);
        let _ = fs::remove_file(&temporary);
        return fs::write(path, bytes);
    }
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let written = written.and_then(|()| fs::rename(&temporary, &target));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// The file a write to `path` would reach, which need not exist yet.
/// `None` for a chain of links too long to follow.
fn follow_links(path: &Path) -> Option<PathBuf> {
    let mut target = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        // Fails for anything that is not a link.
        let Ok(next) = fs::read_link(&target) else {
            return Some(target);
        };
        target = match target.parent() {
            // `join` keeps an absolute `next` as it is.
            Some(parent) => parent.join(next),
            None => next,
        };
    }
    None
}

/// A new, empty file beside `target`. An existing file is never opened.
fn create_temporary(target: &Path, private: bool) -> io::Result<(PathBuf, File)> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // Not readable by others before it has the old file's permissions.
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut attempt = 0;
    loop {
        // Short, so that a long file name cannot make it too long.
        let name = format!(".lunarschem-{}-{attempt}.tmp", std::process::id());
        let temporary = target.with_file_name(name);
        match options.open(&temporary) {
            Ok(file) => return Ok((temporary, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                attempt += 1;
                if attempt >= MAX_TEMPORARY_NAMES {
                    return Err(err);
                }
            }
            Err(err) => return Err(err),
        }
    }
}
