// SPDX-License-Identifier: GPL-3.0-or-later
//! Unix tests for `write_file`: failed saves, permissions, links and folders
//! that cannot take a temporary file.
#![cfg(unix)]

use std::env;
use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use lunarschem_files::write_file;

/// A new folder under the system temporary directory, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> io::Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = env::temp_dir().join(format!("lunarschem_atomic_{name}_{nanos}"));
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Names of everything in the folder, sorted.
    fn entries(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.0)? {
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        names.sort();
        Ok(names)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Give the owner write permission back so that the folder can be removed.
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn failed_save_keeps_old_content_and_leaves_no_temporary_file() -> io::Result<()> {
    let scratch = Scratch::new("failed")?;
    let file = scratch.path("design.lsch");
    fs::write(&file, b"old")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444))?;
    if OpenOptions::new().write(true).open(&file).is_ok() {
        // Running as root: read-only files are writable, so there is no failure to test.
        return Ok(());
    }

    let err = write_file(&file, b"new").err();

    assert_eq!(err.map(|e| e.kind()), Some(io::ErrorKind::PermissionDenied));
    assert_eq!(fs::read(&file)?, b"old");
    assert_eq!(scratch.entries()?, vec!["design.lsch"]);
    Ok(())
}

#[test]
fn save_over_existing_file_keeps_permissions_and_leaves_no_temporary_file() -> io::Result<()> {
    let scratch = Scratch::new("replace")?;
    let file = scratch.path("design.lsch");
    fs::write(&file, b"old")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640))?;

    write_file(&file, b"new")?;

    assert_eq!(fs::read(&file)?, b"new");
    assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o640);
    assert_eq!(scratch.entries()?, vec!["design.lsch"]);
    Ok(())
}

#[test]
fn symbolic_link_stays_a_link_and_its_target_gets_the_content() -> io::Result<()> {
    let scratch = Scratch::new("link")?;
    let target = scratch.path("real.lsch");
    let link = scratch.path("link.lsch");
    fs::write(&target, b"old")?;
    symlink("real.lsch", &link)?;

    write_file(&link, b"new")?;

    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_eq!(fs::read(&target)?, b"new");
    assert_eq!(scratch.entries()?, vec!["link.lsch", "real.lsch"]);
    Ok(())
}

#[test]
fn save_works_in_a_folder_without_write_permission() -> io::Result<()> {
    let scratch = Scratch::new("locked")?;
    let file = scratch.path("design.lsch");
    fs::write(&file, b"old")?;
    fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o555))?;
    let probe = scratch.path("probe");
    if OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok()
    {
        // Running as root: the folder is writable, so there is no fallback to test.
        let _ = fs::remove_file(&probe);
        return Ok(());
    }

    write_file(&file, b"new")?;

    assert_eq!(fs::read(&file)?, b"new");
    assert_eq!(scratch.entries()?, vec!["design.lsch"]);
    Ok(())
}
