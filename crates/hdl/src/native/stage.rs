// SPDX-License-Identifier: GPL-3.0-or-later
//! The run folder, the files copied into it, and the compile cache.
//!
//! Every lint or run gets a fresh folder under the system's temporary folder, removed when
//! the run ends. Project files are written at their project-relative paths, so `include`
//! lines and `$readmemh("data/rom.hex")` find the same files they would in the project, and
//! nothing else of the user's is in reach. Compiled designs are kept in a cache folder keyed
//! by a SHA-256 of the simulator, its version, the options and every staged file, so running
//! an unchanged testbench again skips the compile.

use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ferroschem_core::sha256_hex;

use super::process;
use crate::{DumpFormat, HdlError, HdlRequest};

static RUN_SEQ: AtomicU64 = AtomicU64::new(1);

/// A temporary run folder, removed on drop.
pub(crate) struct RunDir(PathBuf);

impl RunDir {
    pub(crate) fn create() -> Result<Self, HdlError> {
        let seq = RUN_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let dir = std::env::temp_dir().join(format!(
            "ferroschem-hdl-{}-{seq}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir)
            .map_err(|e| HdlError::Run(format!("cannot make a run folder: {e}")))?;
        Ok(Self(dir))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Write every file of `request` at its project-relative path.
    pub(crate) fn stage(&self, request: &HdlRequest) -> Result<(), HdlError> {
        for file in &request.files {
            self.write(&file.path, file.text.as_bytes())?;
        }
        Ok(())
    }

    /// Write `bytes` at `rel`, a path already checked by [`HdlRequest::validate`] or chosen
    /// by the runner.
    pub(crate) fn write(&self, rel: &str, bytes: &[u8]) -> Result<(), HdlError> {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| HdlError::Run(format!("cannot make a folder for {rel}: {e}")))?;
        }
        fs::write(&path, bytes).map_err(|e| HdlError::Run(format!("cannot write {rel}: {e}")))
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The folders a Verilog compile searches for `` `include `` files: the request's, then each
/// source's own folder, the way the project's folder layout would make them visible.
pub(crate) fn include_dirs(request: &HdlRequest) -> Vec<String> {
    let mut dirs: Vec<String> = Vec::new();
    let parents = request
        .sources
        .iter()
        .map(|s| s.rsplit_once('/').map_or(".", |(dir, _)| dir).to_owned());
    for dir in request.include_dirs.iter().cloned().chain(parents) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// The compile cache's folder: `FERROSCHEM_HDL_CACHE`, else the user's cache folder.
#[must_use]
pub fn default_cache_dir() -> PathBuf {
    let env = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = env("FERROSCHEM_HDL_CACHE") {
        return dir;
    }
    if let Some(dir) = env("XDG_CACHE_HOME") {
        return dir.join("ferroschem").join("hdl");
    }
    if cfg!(windows)
        && let Some(dir) = env("LOCALAPPDATA")
    {
        return dir.join("ferroschem").join("hdl");
    }
    if let Some(home) = env("HOME") {
        let base = if cfg!(target_os = "macos") {
            home.join("Library").join("Caches")
        } else {
            home.join(".cache")
        };
        return base.join("ferroschem").join("hdl");
    }
    std::env::temp_dir().join("ferroschem-hdl-cache")
}

/// The cache key for a compile: every part length-prefixed, then hashed, so no two lists of
/// parts give the same input.
pub(crate) fn cache_key(request: &HdlRequest, version: &str, extra: &[&str]) -> String {
    let mut input = Vec::new();
    let mut part = |bytes: &[u8]| {
        input.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        input.extend_from_slice(bytes);
    };
    part(request.simulator.id().as_bytes());
    part(version.as_bytes());
    for text in extra {
        part(text.as_bytes());
    }
    for file in &request.files {
        part(file.path.as_bytes());
        part(file.text.as_bytes());
    }
    sha256_hex(&input)
}

/// The cached file `name` for `key`, when there is one.
pub(crate) fn cache_get(cache: Option<&Path>, key: &str, name: &str) -> Option<PathBuf> {
    let path = cache?.join(key).join(name);
    path.is_file().then_some(path)
}

/// Keep `file` as `name` for `key`. A failure only means the next run compiles again.
pub(crate) fn cache_put(cache: Option<&Path>, key: &str, file: &Path, name: &str) {
    let Some(cache) = cache else { return };
    let dir = cache.join(key);
    let partial = dir.join(format!("{name}.partial-{}", std::process::id()));
    let done = fs::create_dir_all(&dir).is_ok()
        && fs::copy(file, &partial).is_ok()
        && fs::rename(&partial, dir.join(name)).is_ok();
    if !done {
        let _ = fs::remove_file(&partial);
    }
}

/// Copy the cached `from` into the run folder as `to`.
pub(crate) fn restore(from: &Path, run: &RunDir, to: &str) -> bool {
    fs::copy(from, run.path().join(to)).is_ok()
}

/// A waveform file read back: its name, its bytes and the format its content shows.
pub(crate) struct Dump {
    pub name: String,
    pub bytes: Vec<u8>,
    pub format: Option<DumpFormat>,
}

/// The waveform a run wrote: the runner's own file, else the newest `.vcd` or `.fst` the
/// testbench named itself. Its format comes from its content, not its name.
pub(crate) fn read_dump(run: &RunDir, expected: &str, cap: u64) -> Result<Option<Dump>, HdlError> {
    let own = run.path().join(expected);
    let path = if own.is_file() {
        own
    } else {
        match process::dump_files(run.path()).into_iter().next() {
            Some(path) => path,
            None => return Ok(None),
        }
    };
    let name = path
        .file_name()
        .map_or_else(|| expected.to_owned(), |n| n.to_string_lossy().into_owned());
    let file = File::open(&path).map_err(|e| HdlError::Run(format!("cannot open {name}: {e}")))?;
    let mut bytes = Vec::new();
    file.take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| HdlError::Run(format!("cannot read {name}: {e}")))?;
    if bytes.len() as u64 > cap {
        return Err(HdlError::TooLarge(format!(
            "the waveform {name} is larger than {} MB",
            cap / (1024 * 1024)
        )));
    }
    let format = DumpFormat::sniff(&bytes);
    Ok(Some(Dump {
        name,
        bytes,
        format,
    }))
}
