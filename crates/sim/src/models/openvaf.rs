// SPDX-License-Identifier: GPL-3.0-or-later
//! Native Verilog-A (`.va`) → OpenVAF → OSDI (`.osdi`) compiler wrapper and
//! deterministic content-addressed build cache (`#[cfg(not(target_arch = "wasm32"))]`).

use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use ferroschem_toolpaths::group::Group;

use crate::backend::MAX_TIMEOUT_MS;
use crate::osdi_fsym::veriloga_cache_key;
use crate::run::launch::retry_busy;
use crate::veriloga::{
    MAX_VERILOGA_BYTES, VerilogAModule, is_safe_va_ident, parse_veriloga_module,
};
use crate::{MAX_LOG_BYTES, SimError};

mod includes;
use includes::Includes;

static OPV_SEQ: AtomicU64 = AtomicU64::new(1);

/// Configuration for the native OpenVAF → OSDI compiler wrapper.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenVafConfig {
    pub binary: PathBuf,
    pub cache_dir: PathBuf,
    pub timeout_ms: u64,
    pub allowed_source_dirs: Option<Vec<PathBuf>>,
}

impl Default for OpenVafConfig {
    fn default() -> Self {
        let binary = ferroschem_toolpaths::program(ferroschem_toolpaths::Tool::Openvaf);
        let cache_dir = ferroschem_toolpaths::folders::cache_dir("FERROSCHEM_OSDI_CACHE", "osdi");
        Self {
            binary,
            cache_dir,
            timeout_ms: 60_000,
            allowed_source_dirs: None,
        }
    }
}

/// Output produced by [`OpenVafCompiler`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledOsdi {
    pub module: VerilogAModule,
    pub osdi_path: PathBuf,
    pub cache_key: String,
    pub cache_hit: bool,
    pub openvaf_version: String,
    pub compiler_log: String,
}

/// Native OpenVAF CLI wrapper with bounded compilation, pipe draining, and OSDI caching.
#[derive(Debug, Clone, Default)]
pub struct OpenVafCompiler {
    pub config: OpenVafConfig,
}

impl OpenVafCompiler {
    /// Construct a compiler wrapper with explicit configuration.
    #[must_use]
    pub fn with_config(config: OpenVafConfig) -> Self {
        Self { config }
    }

    /// Query `<openvaf> --version` to confirm availability and include compiler version in cache keys.
    pub fn probe_version(&self) -> Result<String, SimError> {
        let mut cmd = Command::new(&self.config.binary);
        cmd.arg("--version").stdin(Stdio::null());
        ferroschem_toolpaths::launch::prepare(&mut cmd);
        let out = retry_busy(|| cmd.output()).map_err(|e| {
            SimError::BackendUnavailable(format!(
                "failed to launch OpenVAF `{}`: {e}",
                self.config.binary.display()
            ))
        })?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(SimError::BackendUnavailable(format!(
                "OpenVAF `{}` --version failed ({}): {}",
                self.config.binary.display(),
                out.status,
                stderr.trim()
            )));
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let first = stdout
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("openvaf")
            .trim()
            .to_owned();
        Ok(first)
    }

    /// Compile in-memory Verilog-A source into a cached `.osdi` shared library.
    pub fn compile_source(
        &self,
        source: &str,
        filename_hint: &str,
    ) -> Result<CompiledOsdi, SimError> {
        self.compile_with_includes(source, filename_hint, &Includes::default())
    }

    fn compile_with_includes(
        &self,
        source: &str,
        filename_hint: &str,
        includes: &Includes,
    ) -> Result<CompiledOsdi, SimError> {
        let module = parse_veriloga_module(source)?;
        let openvaf_version = self.probe_version()?;
        let target = format!("{}-{}", env::consts::OS, env::consts::ARCH);
        let cache_key = veriloga_cache_key(
            &format!("{source}{}", includes.text),
            &openvaf_version,
            &target,
        );

        fs::create_dir_all(&self.config.cache_dir).map_err(|e| {
            SimError::InvalidConfig(format!(
                "failed to create OSDI cache directory `{}`: {e}",
                self.config.cache_dir.display()
            ))
        })?;

        let short_hash = cache_key.get(..16).unwrap_or(&cache_key);
        let osdi_filename = format!("{}_{}.osdi", module.name, short_hash);
        let cached_path = self.config.cache_dir.join(&osdi_filename);
        if cached_path.is_file() && fs::metadata(&cached_path).is_ok_and(|m| m.len() > 0) {
            return Ok(CompiledOsdi {
                module,
                osdi_path: cached_path,
                cache_key,
                cache_hit: true,
                openvaf_version,
                compiler_log: String::new(),
            });
        }

        let build_dir = TempBuildDir::create("ferroschem-opv")?;
        let stem = sanitize_filename_stem(filename_hint, &module.name);
        let va_path = build_dir.path().join(format!("{stem}.va"));
        let tmp_osdi_path = build_dir.path().join(&osdi_filename);

        fs::write(&va_path, source.as_bytes()).map_err(|e| {
            SimError::ExecutionFailed(format!("failed to write staged Verilog-A file: {e}"))
        })?;

        let timeout_ms = self.config.timeout_ms.clamp(100, MAX_TIMEOUT_MS);
        let mut cmd = Command::new(&self.config.binary);
        for dir in &includes.dirs {
            cmd.arg("-I").arg(dir);
        }
        // Sources written for several simulators ask which one the model is for.
        cmd.arg("-D__NGSPICE__")
            .arg(&va_path)
            .arg("-o")
            .arg(&tmp_osdi_path)
            .current_dir(build_dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        ferroschem_toolpaths::launch::prepare(&mut cmd);
        let (status, compiler_log) = run_child_bounded(cmd, timeout_ms, "OpenVAF")?;
        if !status.success() {
            return Err(SimError::ExecutionFailed(format!(
                "OpenVAF compilation failed ({status}):\n{compiler_log}"
            )));
        }

        if !tmp_osdi_path.is_file() || fs::metadata(&tmp_osdi_path).is_ok_and(|m| m.len() == 0) {
            return Err(SimError::ExecutionFailed(format!(
                "OpenVAF succeeded but did not produce `{}`",
                tmp_osdi_path.display()
            )));
        }

        install_cached_binary(&tmp_osdi_path, &cached_path)?;

        Ok(CompiledOsdi {
            module,
            osdi_path: cached_path,
            cache_key,
            cache_hit: false,
            openvaf_version,
            compiler_log,
        })
    }

    /// Read and compile an on-disk `.va` file, enforcing optional `allowed_source_dirs` containment.
    pub fn compile_file(&self, va_path: &Path) -> Result<CompiledOsdi, SimError> {
        let canonical = ferroschem_files::real_path(va_path).map_err(|e| {
            SimError::InvalidConfig(format!(
                "failed to resolve Verilog-A file `{}`: {e}",
                va_path.display()
            ))
        })?;

        if let Some(allowed_dirs) = &self.config.allowed_source_dirs {
            let mut permitted = false;
            for dir in allowed_dirs {
                if let Ok(canon_dir) = ferroschem_files::real_path(dir)
                    && canonical.starts_with(&canon_dir)
                {
                    permitted = true;
                    break;
                }
            }
            if !permitted {
                return Err(SimError::UnsafeDeck(format!(
                    "Verilog-A source `{}` is outside allowed_source_dirs",
                    va_path.display()
                )));
            }
        }

        let file = File::open(&canonical).map_err(|e| {
            SimError::InvalidConfig(format!(
                "failed to open Verilog-A file `{}`: {e}",
                canonical.display()
            ))
        })?;
        let mut buf = Vec::new();
        file.take(MAX_VERILOGA_BYTES.saturating_add(1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| SimError::InvalidConfig(format!("failed to read Verilog-A file: {e}")))?;
        if buf.len() > MAX_VERILOGA_BYTES {
            return Err(SimError::LimitExceeded(
                "Verilog-A file exceeds MAX_VERILOGA_BYTES",
            ));
        }
        let source = String::from_utf8(buf).map_err(|_| {
            SimError::InvalidConfig("Verilog-A file must be valid UTF-8".to_owned())
        })?;
        let hint = canonical
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("model");
        let includes = includes::find(
            &canonical,
            &source,
            self.config.allowed_source_dirs.as_deref(),
        )?;
        self.compile_with_includes(&source, hint, &includes)
    }
}

pub(crate) fn sanitize_filename_stem(hint: &str, fallback: &str) -> String {
    let base = Path::new(hint)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(fallback);
    if is_safe_va_ident(base) {
        base.to_owned()
    } else if is_safe_va_ident(fallback) {
        fallback.to_owned()
    } else {
        "model".to_owned()
    }
}

static COPY_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) fn install_cached_binary(src: &Path, dst: &Path) -> Result<(), SimError> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        // The cache is on another disk. Another run can look there at any time, so the file gets its
        // name when it is whole.
        Err(_) => {
            let count = COPY_SEQ.fetch_add(1, Ordering::Relaxed);
            let mut partial = dst.as_os_str().to_owned();
            partial.push(format!(".partial-{}-{count}", std::process::id()));
            let partial = PathBuf::from(partial);
            let copied = fs::copy(src, &partial).and_then(|_| fs::rename(&partial, dst));
            copied.map_err(|e| {
                let _ = fs::remove_file(&partial);
                SimError::ExecutionFailed(format!(
                    "failed to copy compiled output to cache `{}`: {e}",
                    dst.display()
                ))
            })
        }
    }
}

pub(crate) fn run_child_bounded(
    mut cmd: Command,
    timeout_ms: u64,
    tool_label: &str,
) -> Result<(ExitStatus, String), SimError> {
    // A compiler starts others, which must end with it.
    Group::prepare(&mut cmd);
    let mut child = retry_busy(|| cmd.spawn())
        .map_err(|e| SimError::BackendUnavailable(format!("failed to spawn {tool_label}: {e}")))?;
    let group = Group::of(&child);

    let stdout_thread = child
        .stdout
        .take()
        .map(|pipe| thread::spawn(move || read_bounded_pipe(pipe, MAX_LOG_BYTES)));
    let stderr_thread = child
        .stderr
        .take()
        .map(|pipe| thread::spawn(move || read_bounded_pipe(pipe, MAX_LOG_BYTES)));

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let status = wait_for_exit(&mut child, group, deadline, timeout_ms)?;

    let stdout_bytes = stdout_thread
        .and_then(|h| h.join().ok())
        .transpose()
        .map_err(|e| SimError::ExecutionFailed(format!("failed reading {tool_label} stdout: {e}")))?
        .unwrap_or_default();
    let stderr_bytes = stderr_thread
        .and_then(|h| h.join().ok())
        .transpose()
        .map_err(|e| SimError::ExecutionFailed(format!("failed reading {tool_label} stderr: {e}")))?
        .unwrap_or_default();

    let mut log = String::new();
    let out_str = String::from_utf8_lossy(&stdout_bytes);
    let err_str = String::from_utf8_lossy(&stderr_bytes);
    if !out_str.trim().is_empty() {
        log.push_str(out_str.trim());
    }
    if !err_str.trim().is_empty() {
        if !log.is_empty() {
            log.push('\n');
        }
        log.push_str(err_str.trim());
    }

    Ok((status, without_colours(&log)))
}

/// `log` without the colour codes some compilers print even when nobody asked for them.
fn without_colours(log: &str) -> String {
    let mut parts = log.split("\u{1b}[");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part.find(|c: char| c.is_ascii_alphabetic());
        out.push_str(end.and_then(|i| part.get(i + 1..)).unwrap_or_default());
    }
    out
}

fn wait_for_exit(
    child: &mut Child,
    group: Group,
    deadline: Instant,
    timeout_ms: u64,
) -> Result<ExitStatus, SimError> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    group.stop(child);
                    return Err(SimError::Timeout { timeout_ms });
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(e) => {
                group.stop(child);
                return Err(SimError::ExecutionFailed(format!(
                    "failed polling compiler subprocess: {e}"
                )));
            }
        }
    }
}

fn read_bounded_pipe<R: Read>(mut reader: R, max_bytes: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = reader.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        if out.len() < max_bytes {
            let take = n.min(max_bytes - out.len());
            out.extend_from_slice(chunk.get(..take).unwrap_or(&[]));
        }
    }
    Ok(out)
}

pub(crate) struct TempBuildDir {
    path: PathBuf,
}

impl TempBuildDir {
    pub(crate) fn create(prefix: &str) -> Result<Self, SimError> {
        let seq = OPV_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("{prefix}-{}-{seq}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| {
            SimError::ExecutionFailed(format!("failed to create temp build directory: {e}"))
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        }
        Ok(Self { path: dir })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempBuildDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

// The tests stand in for the compiler with a shell script.
#[cfg(all(test, unix))]
mod tests;
