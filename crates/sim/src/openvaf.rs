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

use crate::backend::MAX_TIMEOUT_MS;
use crate::osdi_fsym::veriloga_cache_key;
use crate::veriloga::{
    MAX_VERILOGA_BYTES, VerilogAModule, is_safe_va_ident, parse_veriloga_module,
};
use crate::{MAX_LOG_BYTES, SimError};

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
        let binary = env::var_os("OPENVAF_BIN")
            .filter(|s| !s.is_empty())
            .map_or_else(|| PathBuf::from("openvaf"), PathBuf::from);
        let cache_dir = env::var_os("FERROSCHEM_OSDI_CACHE")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| env::temp_dir().join("ferroschem-osdi-cache"));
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
        let out = Command::new(&self.config.binary)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| {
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
        let module = parse_veriloga_module(source)?;
        let openvaf_version = self.probe_version()?;
        let target = format!("{}-{}", env::consts::OS, env::consts::ARCH);
        let cache_key = veriloga_cache_key(source, &openvaf_version, &target);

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
        cmd.arg(&va_path)
            .arg("-o")
            .arg(&tmp_osdi_path)
            .current_dir(build_dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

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
        let canonical = fs::canonicalize(va_path).map_err(|e| {
            SimError::InvalidConfig(format!(
                "failed to resolve Verilog-A file `{}`: {e}",
                va_path.display()
            ))
        })?;

        if let Some(allowed_dirs) = &self.config.allowed_source_dirs {
            let mut permitted = false;
            for dir in allowed_dirs {
                if let Ok(canon_dir) = fs::canonicalize(dir)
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
        self.compile_source(&source, hint)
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

pub(crate) fn install_cached_binary(src: &Path, dst: &Path) -> Result<(), SimError> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(src, dst).map_err(|e| {
                SimError::ExecutionFailed(format!(
                    "failed to copy compiled output to cache `{}`: {e}",
                    dst.display()
                ))
            })?;
            Ok(())
        }
    }
}

pub(crate) fn run_child_bounded(
    mut cmd: Command,
    timeout_ms: u64,
    tool_label: &str,
) -> Result<(ExitStatus, String), SimError> {
    let mut child = cmd
        .spawn()
        .map_err(|e| SimError::BackendUnavailable(format!("failed to spawn {tool_label}: {e}")))?;

    let stdout_thread = child
        .stdout
        .take()
        .map(|pipe| thread::spawn(move || read_bounded_pipe(pipe, MAX_LOG_BYTES)));
    let stderr_thread = child
        .stderr
        .take()
        .map(|pipe| thread::spawn(move || read_bounded_pipe(pipe, MAX_LOG_BYTES)));

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let status = wait_for_exit(&mut child, deadline, timeout_ms)?;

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

    Ok((status, log))
}

fn wait_for_exit(
    child: &mut Child,
    deadline: Instant,
    timeout_ms: u64,
) -> Result<ExitStatus, SimError> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(SimError::Timeout { timeout_ms });
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn write_mock_script(dir: &Path, name: &str, body: &str) -> Result<PathBuf, std::io::Error> {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        fs::write(&path, body)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        Ok(path)
    }

    #[cfg(unix)]
    #[test]
    fn compiles_veriloga_with_cache_hit_and_rejects_traversal()
    -> Result<(), Box<dyn std::error::Error>> {
        let work = TempBuildDir::create("opv-test")?;
        let count_file = work.path().join("count.txt");
        let mock_bin = write_mock_script(
            work.path(),
            "mock_openvaf.sh",
            &format!(
                r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "OpenVAF 23.5.0"
  exit 0
fi
echo "1" >> "{}"
out=""
while [ $# -gt 0 ]; do
  if [ "$1" = "-o" ]; then
    shift
    out="$1"
  fi
  shift
done
printf "OSDI_ELF_MOCK" > "$out"
echo "compiled cleanly"
"#,
                count_file.display()
            ),
        )?;

        let allowed_dir = work.path().join("va_allowed");
        let outside_dir = work.path().join("va_outside");
        let cache_dir = work.path().join("cache");
        fs::create_dir_all(&allowed_dir)?;
        fs::create_dir_all(&outside_dir)?;

        let va_src = "module my_res(p, m); inout p, m; parameter real r = 500; analog I(p, m) <+ V(p, m) / r; endmodule\n";
        let allowed_file = allowed_dir.join("my_res.va");
        let outside_file = outside_dir.join("outside.va");
        fs::write(&allowed_file, va_src)?;
        fs::write(&outside_file, va_src)?;

        let compiler = OpenVafCompiler::with_config(OpenVafConfig {
            binary: mock_bin,
            cache_dir,
            timeout_ms: 5_000,
            allowed_source_dirs: Some(vec![allowed_dir]),
        });

        let first = compiler.compile_file(&allowed_file)?;
        assert!(!first.cache_hit);
        assert!(first.osdi_path.is_file());
        assert_eq!(first.module.name, "my_res");

        let second = compiler.compile_file(&allowed_file)?;
        assert!(second.cache_hit);
        assert_eq!(second.osdi_path, first.osdi_path);
        assert_eq!(fs::read_to_string(&count_file)?.lines().count(), 1);

        assert!(matches!(
            compiler.compile_file(&outside_file),
            Err(SimError::UnsafeDeck(_))
        ));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn surfaces_compiler_failure_and_timeout() -> Result<(), Box<dyn std::error::Error>> {
        let work = TempBuildDir::create("opv-err-test")?;
        let fail_bin = write_mock_script(
            work.path(),
            "fail_openvaf.sh",
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"OpenVAF 23.5\"; exit 0; fi\necho \"syntax error at line 3\" >&2\nexit 1\n",
        )?;
        let slow_bin = write_mock_script(
            work.path(),
            "slow_openvaf.sh",
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"OpenVAF 23.5\"; exit 0; fi\nsleep 2\n",
        )?;

        let va = "module m(p, m); inout p, m; analog I(p, m) <+ 0; endmodule\n";
        let failing = OpenVafCompiler::with_config(OpenVafConfig {
            binary: fail_bin,
            cache_dir: work.path().join("c1"),
            timeout_ms: 2_000,
            allowed_source_dirs: None,
        });
        assert!(matches!(
            failing.compile_source(va, "m"),
            Err(SimError::ExecutionFailed(msg)) if msg.contains("syntax error")
        ));

        let slow = OpenVafCompiler::with_config(OpenVafConfig {
            binary: slow_bin,
            cache_dir: work.path().join("c2"),
            timeout_ms: 150,
            allowed_source_dirs: None,
        });
        assert!(matches!(
            slow.compile_source(va, "m"),
            Err(SimError::Timeout { .. })
        ));
        Ok(())
    }
}
