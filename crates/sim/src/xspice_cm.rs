// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional Desktop/CLI XSPICE code-model (`.cm`) C/mod compiler wrapper
//! (`#[cfg(not(target_arch = "wasm32"))]`), strictly scoped to allowed directories.

use std::env;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::SimError;
use crate::backend::MAX_TIMEOUT_MS;
use crate::openvaf::{TempBuildDir, install_cached_binary, run_child_bounded};
use crate::osdi_fsym::sha256_hex;
use crate::veriloga::is_safe_va_ident;

/// Maximum XSPICE source file size accepted for compilation (1 MiB).
pub const MAX_XSPICE_SOURCE_BYTES: usize = 1024 * 1024;
/// Default timeout for XSPICE `.cm` shared-library compilation.
pub const DEFAULT_XSPICE_TIMEOUT_MS: u64 = 60_000;

/// Configuration for [`XspiceCmCompiler`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XspiceCmConfig {
    pub compiler: PathBuf,
    pub extra_flags: Vec<String>,
    pub cache_dir: PathBuf,
    pub timeout_ms: u64,
    /// Mandatory allowlist of canonical source root directories; empty always rejects compilation.
    pub allowed_source_dirs: Vec<PathBuf>,
}

impl Default for XspiceCmConfig {
    fn default() -> Self {
        let compiler = env::var_os("CC")
            .filter(|s| !s.is_empty())
            .map_or_else(|| PathBuf::from("cc"), PathBuf::from);
        let cache_dir = env::var_os("FERROSCHEM_XSPICE_CACHE")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| env::temp_dir().join("ferroschem-xspice-cache"));
        Self {
            compiler,
            extra_flags: Vec::new(),
            cache_dir,
            timeout_ms: DEFAULT_XSPICE_TIMEOUT_MS,
            allowed_source_dirs: Vec::new(),
        }
    }
}

/// Output returned by [`XspiceCmCompiler::compile_source_file`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledCodeModel {
    pub name: String,
    pub cm_path: PathBuf,
    pub cache_key: String,
    pub cache_hit: bool,
    pub compiler_log: String,
}

/// Native compiler wrapper producing cached XSPICE `.cm` shared libraries.
#[derive(Debug, Clone, Default)]
pub struct XspiceCmCompiler {
    pub config: XspiceCmConfig,
}

impl XspiceCmCompiler {
    /// Construct an XSPICE compiler wrapper with explicit configuration.
    #[must_use]
    pub fn with_config(config: XspiceCmConfig) -> Self {
        Self { config }
    }

    /// Compile an allowlisted `.c` / `.mod` XSPICE code-model source into a cached `.cm` library.
    pub fn compile_source_file(
        &self,
        source_path: &Path,
        model_name: &str,
    ) -> Result<CompiledCodeModel, SimError> {
        if !is_safe_va_ident(model_name) {
            return Err(SimError::InvalidConfig(format!(
                "invalid XSPICE code-model identifier `{model_name}`"
            )));
        }
        if self.config.allowed_source_dirs.is_empty() {
            return Err(SimError::UnsafeDeck(
                "XSPICE compilation requires at least one allowed source directory".to_owned(),
            ));
        }

        let canonical_src = fs::canonicalize(source_path).map_err(|e| {
            SimError::InvalidConfig(format!(
                "failed to resolve XSPICE source `{}`: {e}",
                source_path.display()
            ))
        })?;
        let mut permitted = false;
        for dir in &self.config.allowed_source_dirs {
            if let Ok(canon_dir) = fs::canonicalize(dir)
                && canonical_src.starts_with(&canon_dir)
            {
                permitted = true;
                break;
            }
        }
        if !permitted {
            return Err(SimError::UnsafeDeck(format!(
                "XSPICE source `{}` is outside allowed_source_dirs",
                source_path.display()
            )));
        }

        let ext = canonical_src
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if !matches!(ext.as_str(), "c" | "mod") {
            return Err(SimError::InvalidConfig(format!(
                "XSPICE source `{}` must have a `.c` or `.mod` extension",
                canonical_src.display()
            )));
        }

        let file = File::open(&canonical_src).map_err(|e| {
            SimError::InvalidConfig(format!(
                "failed to open XSPICE source `{}`: {e}",
                canonical_src.display()
            ))
        })?;
        let mut buf = Vec::new();
        file.take(MAX_XSPICE_SOURCE_BYTES.saturating_add(1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| SimError::InvalidConfig(format!("failed to read XSPICE source: {e}")))?;
        if buf.len() > MAX_XSPICE_SOURCE_BYTES {
            return Err(SimError::LimitExceeded(
                "XSPICE source exceeds MAX_XSPICE_SOURCE_BYTES",
            ));
        }

        let mut key_payload = String::new();
        let _ = writeln!(
            key_payload,
            "{}-{}:{}:{}",
            env::consts::OS,
            env::consts::ARCH,
            model_name,
            self.config.extra_flags.join(" ")
        );
        let mut raw_key_bytes = key_payload.into_bytes();
        raw_key_bytes.extend_from_slice(&buf);
        let cache_key = sha256_hex(&raw_key_bytes);

        fs::create_dir_all(&self.config.cache_dir).map_err(|e| {
            SimError::InvalidConfig(format!(
                "failed to create XSPICE cache directory `{}`: {e}",
                self.config.cache_dir.display()
            ))
        })?;

        let short_hash = cache_key.get(..16).unwrap_or(&cache_key);
        let cm_filename = format!("{model_name}_{short_hash}.cm");
        let cached_path = self.config.cache_dir.join(&cm_filename);
        if cached_path.is_file() && fs::metadata(&cached_path).is_ok_and(|m| m.len() > 0) {
            return Ok(CompiledCodeModel {
                name: model_name.to_owned(),
                cm_path: cached_path,
                cache_key,
                cache_hit: true,
                compiler_log: String::new(),
            });
        }

        let build_dir = TempBuildDir::create("ferroschem-xspice")?;
        let tmp_cm_path = build_dir.path().join(&cm_filename);
        let timeout_ms = self.config.timeout_ms.clamp(100, MAX_TIMEOUT_MS);

        let mut cmd = Command::new(&self.config.compiler);
        cmd.arg("-shared");
        #[cfg(unix)]
        cmd.arg("-fPIC");
        for flag in &self.config.extra_flags {
            if flag.trim().is_empty()
                || flag.contains(['\0', '\n', '\r', ';', '`', '|', '&', '>', '<'])
            {
                return Err(SimError::UnsafeDeck(format!(
                    "unsafe XSPICE compiler flag `{flag}`"
                )));
            }
            cmd.arg(flag);
        }
        cmd.arg(&canonical_src)
            .arg("-o")
            .arg(&tmp_cm_path)
            .current_dir(build_dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let (status, compiler_log) = run_child_bounded(cmd, timeout_ms, "XSPICE compiler")?;
        if !status.success() {
            return Err(SimError::ExecutionFailed(format!(
                "XSPICE compilation failed ({status}):\n{compiler_log}"
            )));
        }
        if !tmp_cm_path.is_file() || fs::metadata(&tmp_cm_path).is_ok_and(|m| m.len() == 0) {
            return Err(SimError::ExecutionFailed(format!(
                "XSPICE compiler succeeded but did not produce `{}`",
                tmp_cm_path.display()
            )));
        }

        install_cached_binary(&tmp_cm_path, &cached_path)?;

        Ok(CompiledCodeModel {
            name: model_name.to_owned(),
            cm_path: cached_path,
            cache_key,
            cache_hit: false,
            compiler_log,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn write_mock_cc(dir: &Path, count_file: &Path) -> Result<PathBuf, std::io::Error> {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("mock_cc.sh");
        let script = format!(
            r#"#!/bin/sh
echo "1" >> "{}"
out=""
while [ $# -gt 0 ]; do
  if [ "$1" = "-o" ]; then
    shift
    out="$1"
  fi
  shift
done
printf "CM_BINARY" > "$out"
echo "built cm"
"#,
            count_file.display()
        );
        fs::write(&path, script)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        Ok(path)
    }

    #[cfg(unix)]
    #[test]
    fn compiles_xspice_cm_with_cache_and_enforces_allowed_dirs()
    -> Result<(), Box<dyn std::error::Error>> {
        let work = TempBuildDir::create("xspice-test")?;
        let count_file = work.path().join("cc_count.txt");
        let mock_cc = write_mock_cc(work.path(), &count_file)?;
        let allowed_dir = work.path().join("models");
        let outside_dir = work.path().join("other");
        let cache_dir = work.path().join("cm_cache");
        fs::create_dir_all(&allowed_dir)?;
        fs::create_dir_all(&outside_dir)?;

        let src_ok = allowed_dir.join("gain.c");
        let src_bad = outside_dir.join("gain.c");
        fs::write(&src_ok, "void gain_fn(void) {}\n")?;
        fs::write(&src_bad, "void gain_fn(void) {}\n")?;

        let no_dirs = XspiceCmCompiler::with_config(XspiceCmConfig {
            compiler: mock_cc.clone(),
            extra_flags: Vec::new(),
            cache_dir: cache_dir.clone(),
            timeout_ms: 5_000,
            allowed_source_dirs: Vec::new(),
        });
        assert!(matches!(
            no_dirs.compile_source_file(&src_ok, "my_gain"),
            Err(SimError::UnsafeDeck(_))
        ));

        let compiler = XspiceCmCompiler::with_config(XspiceCmConfig {
            compiler: mock_cc,
            extra_flags: vec!["-O2".to_owned()],
            cache_dir,
            timeout_ms: 5_000,
            allowed_source_dirs: vec![allowed_dir],
        });
        assert!(matches!(
            compiler.compile_source_file(&src_bad, "my_gain"),
            Err(SimError::UnsafeDeck(_))
        ));

        let first = compiler.compile_source_file(&src_ok, "my_gain")?;
        assert!(!first.cache_hit);
        assert!(first.cm_path.is_file());
        let second = compiler.compile_source_file(&src_ok, "my_gain")?;
        assert!(second.cache_hit);
        assert_eq!(second.cm_path, first.cm_path);
        assert_eq!(fs::read_to_string(&count_file)?.lines().count(), 1);
        Ok(())
    }
}
