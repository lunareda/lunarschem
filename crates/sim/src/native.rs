// SPDX-License-Identifier: GPL-3.0-or-later
//! Native subprocess `ngspice` backend (`#[cfg(not(target_arch = "wasm32"))]`).

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::SimError;
use crate::backend::{
    DEFAULT_TIMEOUT_MS, MAX_EXTRA_FILE_BYTES, MAX_EXTRA_FILES, MAX_LOG_BYTES, MAX_TIMEOUT_MS,
    SimBackend, SimOutput, SimRequest,
};
use crate::config::validate_deck_safety;
use crate::raw::MAX_RAW_BYTES;
use crate::spiceinit::sanitize_spiceinit;

static RUN_SEQ: AtomicU64 = AtomicU64::new(1);

/// Native `ngspice` CLI subprocess runner implementing [`SimBackend`].
#[derive(Debug, Clone)]
pub struct NativeNgspiceBackend {
    pub ngspice_bin: PathBuf,
    pub default_timeout_ms: u64,
    pub max_raw_bytes: usize,
    pub max_log_bytes: usize,
    pub sandbox_include_dirs: Option<Vec<PathBuf>>,
}

impl Default for NativeNgspiceBackend {
    fn default() -> Self {
        let bin = env::var_os("NGSPICE_BIN")
            .filter(|s| !s.is_empty())
            .map_or_else(|| PathBuf::from("ngspice"), PathBuf::from);
        Self {
            ngspice_bin: bin,
            default_timeout_ms: DEFAULT_TIMEOUT_MS,
            max_raw_bytes: MAX_RAW_BYTES,
            max_log_bytes: MAX_LOG_BYTES,
            sandbox_include_dirs: None,
        }
    }
}

impl NativeNgspiceBackend {
    /// Construct a backend pointing at an explicit `ngspice` binary path.
    #[must_use]
    pub fn with_binary(path: impl Into<PathBuf>) -> Self {
        Self {
            ngspice_bin: path.into(),
            ..Self::default()
        }
    }

    /// Query `ngspice --version` and return the first non-empty version banner line.
    pub fn probe_version(&self) -> Result<String, SimError> {
        let out = Command::new(&self.ngspice_bin)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| {
                SimError::BackendUnavailable(format!(
                    "failed to launch `{}`: {e}",
                    self.ngspice_bin.display()
                ))
            })?;
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("** ")
                && !rest.is_empty()
            {
                return Ok(rest.trim().to_owned());
            }
        }
        let first = text
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("ngspice")
            .trim()
            .to_owned();
        Ok(first)
    }
}

impl SimBackend for NativeNgspiceBackend {
    fn name(&self) -> &'static str {
        "ngspice-native"
    }

    fn run(&self, request: &SimRequest) -> Result<SimOutput, SimError> {
        validate_deck_safety(&request.deck)?;
        let timeout_ms = if request.timeout_ms == 0 {
            self.default_timeout_ms
        } else {
            request.timeout_ms
        }
        .clamp(100, MAX_TIMEOUT_MS);

        let work_dir = request
            .working_dir
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir());

        let run_dir = TempRunDir::create()?;
        stage_extra_files(run_dir.path(), &request.extra_files)?;

        if let Some(allowed_dirs) = &self.sandbox_include_dirs {
            let mut effective_allowed = allowed_dirs.clone();
            let effective_work_dir = if !request.extra_files.is_empty() {
                effective_allowed.push(run_dir.path().to_path_buf());
                Some(run_dir.path())
            } else {
                work_dir.as_deref()
            };
            validate_sandbox_includes(&request.deck, &effective_allowed, effective_work_dir)?;
        }

        let staged_init = match request
            .spiceinit
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            Some(raw_init) => {
                let sanitized = sanitize_spiceinit(raw_init, None, &BTreeMap::new())?;
                if sanitized.text.trim().is_empty() {
                    None
                } else {
                    Some(sanitized.text)
                }
            }
            None => None,
        };

        let deck_path = run_dir.path().join("deck.cir");
        let raw_path = run_dir.path().join("out.raw");
        fs::write(&deck_path, request.deck.as_bytes())
            .map_err(|e| SimError::ExecutionFailed(format!("failed to write temp deck: {e}")))?;

        let started = Instant::now();
        let mut cmd = Command::new(&self.ngspice_bin);
        if let Some(init_text) = staged_init {
            let init_path = run_dir.path().join(".spiceinit");
            let mut final_init = init_text;
            let cwd_has_init = work_dir.as_ref().is_some_and(|wd| {
                wd.join(".spiceinit").exists()
                    || wd.join("spinit").exists()
                    || wd.join("spice.rc").exists()
            });
            let effective_cwd = if cwd_has_init || !request.extra_files.is_empty() {
                if let Some(wd) = &work_dir {
                    let wd_str = wd.to_string_lossy();
                    if wd_str.contains(['\n', '\r', '\0', '"', '\'', ';', '`', '|', '>', '<', '$'])
                    {
                        return Err(SimError::UnsafeDeck(
                            "working_dir contains unsafe characters for staged .spiceinit"
                                .to_owned(),
                        ));
                    }
                    final_init.push_str(&format!(
                        "\nsetcs sourcepath = ( $sourcepath \"{wd_str}\" )\n"
                    ));
                }
                run_dir.path()
            } else {
                work_dir.as_deref().unwrap_or_else(|| run_dir.path())
            };
            if let Some(allowed_dirs) = &self.sandbox_include_dirs {
                let mut effective_allowed = allowed_dirs.clone();
                effective_allowed.push(run_dir.path().to_path_buf());
                validate_sandbox_spiceinit(&final_init, &effective_allowed, Some(effective_cwd))?;
            }
            fs::write(&init_path, final_init.as_bytes()).map_err(|e| {
                SimError::ExecutionFailed(format!("failed to write staged .spiceinit: {e}"))
            })?;
            cmd.env("HOME", run_dir.path())
                .env("SPICE_USERINIT_DIR", run_dir.path())
                .current_dir(effective_cwd);
        } else {
            let effective_cwd = if !request.extra_files.is_empty() {
                run_dir.path()
            } else {
                work_dir.as_deref().unwrap_or_else(|| run_dir.path())
            };
            cmd.arg("-n").current_dir(effective_cwd);
        }

        cmd.arg("-b")
            .arg("-r")
            .arg(&raw_path)
            .arg(&deck_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                SimError::BackendUnavailable(format!(
                    "ngspice executable `{}` not found",
                    self.ngspice_bin.display()
                ))
            } else {
                SimError::ExecutionFailed(format!(
                    "failed to spawn `{}`: {e}",
                    self.ngspice_bin.display()
                ))
            }
        })?;

        let per_stream_cap = self.max_log_bytes / 2;
        let stdout_handle = child
            .stdout
            .take()
            .map(|pipe| thread::spawn(move || read_bounded_pipe(pipe, per_stream_cap)));
        let stderr_handle = child
            .stderr
            .take()
            .map(|pipe| thread::spawn(move || read_bounded_pipe(pipe, per_stream_cap)));

        let deadline = Duration::from_millis(timeout_ms);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if started.elapsed() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        join_log_thread(stdout_handle);
                        join_log_thread(stderr_handle);
                        return Err(SimError::Timeout { timeout_ms });
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(SimError::ExecutionFailed(format!(
                        "failed while waiting on ngspice: {e}"
                    )));
                }
            }
        };

        let stdout_text = join_log_thread(stdout_handle);
        let stderr_text = join_log_thread(stderr_handle);
        let log = combine_logs(&stdout_text, &stderr_text);
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let exit_code = status.code().unwrap_or(-1);

        let raw_bytes = match read_bounded_file(&raw_path, self.max_raw_bytes) {
            Ok(bytes) if !bytes.is_empty() => bytes,
            Ok(_) => {
                let excerpt = format_ngspice_failure_log(&stdout_text, &stderr_text, 30);
                return Err(SimError::ExecutionFailed(format!(
                    "ngspice exited with code {exit_code} and produced an empty .raw file\n{excerpt}"
                )));
            }
            Err(SimError::LimitExceeded(msg)) => return Err(SimError::LimitExceeded(msg)),
            Err(err) => {
                let excerpt = format_ngspice_failure_log(&stdout_text, &stderr_text, 30);
                return Err(SimError::ExecutionFailed(format!(
                    "ngspice exited with code {exit_code} without readable .raw ({err})\n{excerpt}"
                )));
            }
        };

        let simulator_version = extract_ngspice_version(&log);
        Ok(SimOutput {
            raw_bytes,
            log,
            exit_code,
            duration_ms,
            simulator_version,
        })
    }
}

/// Validate `.include` and `.lib` paths against `allowed_dirs` when sandbox mode is enabled.
pub fn validate_sandbox_includes(
    deck: &str,
    allowed_dirs: &[PathBuf],
    working_dir: Option<&Path>,
) -> Result<(), SimError> {
    let mut canonical_roots = Vec::with_capacity(allowed_dirs.len());
    for dir in allowed_dirs {
        let canon = fs::canonicalize(dir).map_err(|e| {
            SimError::InvalidConfig(format!(
                "invalid sandbox include dir `{}`: {e}",
                dir.display()
            ))
        })?;
        canonical_roots.push(canon);
    }

    let base_dir = working_dir
        .map(Path::to_path_buf)
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));

    for (idx, raw_line) in deck.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with("//") {
            continue;
        }
        let mut words = trimmed.split_ascii_whitespace();
        let first = words.next().unwrap_or("").to_ascii_lowercase();
        if !matches!(first.as_str(), ".include" | ".inc" | ".lib") {
            continue;
        }
        let rest = trimmed.get(first.len()..).unwrap_or("").trim_start();
        let target_str = extract_include_path(rest).ok_or_else(|| {
            SimError::UnsafeDeck(format!("missing path on `{first}` at line {line_no}"))
        })?;
        let candidate = Path::new(target_str);
        if candidate
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(SimError::UnsafeDeck(format!(
                "parent traversal `..` rejected in `{first}` at line {line_no}"
            )));
        }
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            base_dir.join(candidate)
        };
        let canon = fs::canonicalize(&resolved).map_err(|_| {
            SimError::UnsafeDeck(format!(
                "include path `{}` at line {line_no} could not be resolved inside sandbox",
                candidate.display()
            ))
        })?;
        if !canonical_roots.iter().any(|root| canon.starts_with(root)) {
            return Err(SimError::UnsafeDeck(format!(
                "include path `{}` at line {line_no} is outside --sandbox-includes",
                canon.display()
            )));
        }
    }
    Ok(())
}

/// Validate `osdi`, `pre_osdi`, `codemodel`, and `sourcepath` directories inside a
/// sanitized `.spiceinit` against `allowed_dirs` when sandbox mode is active.
pub fn validate_sandbox_spiceinit(
    spiceinit_text: &str,
    allowed_dirs: &[PathBuf],
    working_dir: Option<&Path>,
) -> Result<(), SimError> {
    let mut canonical_roots = Vec::with_capacity(allowed_dirs.len());
    for dir in allowed_dirs {
        let canon = fs::canonicalize(dir).map_err(|e| {
            SimError::InvalidConfig(format!(
                "invalid sandbox include dir `{}`: {e}",
                dir.display()
            ))
        })?;
        canonical_roots.push(canon);
    }

    let base_dir = working_dir
        .map(Path::to_path_buf)
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));

    for (idx, raw_line) in spiceinit_text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        let mut words = trimmed.split_ascii_whitespace();
        let first = words.next().unwrap_or("").to_ascii_lowercase();
        let rest = trimmed.get(first.len()..).unwrap_or("").trim_start();
        match first.as_str() {
            "osdi" | "pre_osdi" | "codemodel" => {
                let target_str = extract_include_path(rest).ok_or_else(|| {
                    SimError::UnsafeDeck(format!(
                        "missing path on `{first}` in spiceinit line {line_no}"
                    ))
                })?;
                check_sandbox_path(target_str, &base_dir, &canonical_roots, &first, line_no)?;
            }
            "set" | "setcs" => {
                let Some(rhs) = rest
                    .strip_prefix("sourcepath")
                    .map(str::trim_start)
                    .and_then(|s| s.strip_prefix('='))
                    .map(str::trim)
                else {
                    continue;
                };
                let inner = rhs
                    .strip_prefix('(')
                    .and_then(|s| s.strip_suffix(')'))
                    .unwrap_or(rhs);
                for item in inner.split_ascii_whitespace() {
                    let clean = item
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap_or(item);
                    if clean == "$sourcepath" || clean.is_empty() {
                        continue;
                    }
                    check_sandbox_path(clean, &base_dir, &canonical_roots, "sourcepath", line_no)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_sandbox_path(
    target_str: &str,
    base_dir: &Path,
    canonical_roots: &[PathBuf],
    directive: &str,
    line_no: usize,
) -> Result<(), SimError> {
    let candidate = Path::new(target_str);
    if candidate
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(SimError::UnsafeDeck(format!(
            "parent traversal `..` rejected in `{directive}` at spiceinit line {line_no}"
        )));
    }
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base_dir.join(candidate)
    };
    let canon = fs::canonicalize(&resolved).map_err(|_| {
        SimError::UnsafeDeck(format!(
            "`{directive}` path `{}` at spiceinit line {line_no} could not be resolved inside sandbox",
            candidate.display()
        ))
    })?;
    if !canonical_roots.iter().any(|root| canon.starts_with(root)) {
        return Err(SimError::UnsafeDeck(format!(
            "`{directive}` path `{}` at spiceinit line {line_no} is outside --sandbox-includes",
            canon.display()
        )));
    }
    Ok(())
}

fn extract_include_path(rest: &str) -> Option<&str> {
    let trimmed = rest.trim_start();
    if let Some(inner) = trimmed.strip_prefix('"') {
        let end = inner.find('"')?;
        return inner.get(..end).filter(|s| !s.is_empty());
    }
    if let Some(inner) = trimmed.strip_prefix('\'') {
        let end = inner.find('\'')?;
        return inner.get(..end).filter(|s| !s.is_empty());
    }
    trimmed
        .split_ascii_whitespace()
        .next()
        .filter(|s| !s.is_empty())
}

struct TempRunDir {
    path: PathBuf,
}

impl TempRunDir {
    fn create() -> Result<Self, SimError> {
        let seq = RUN_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = env::temp_dir().join(format!("ferroschem-sim-{pid}-{nanos}-{seq}"));
        fs::create_dir_all(&dir).map_err(|e| {
            SimError::ExecutionFailed(format!("failed to create temp sim dir: {e}"))
        })?;
        Ok(Self { path: dir })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempRunDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn read_bounded_pipe<R: Read>(mut reader: R, cap: usize) -> String {
    let mut captured = Vec::new();
    let mut buf = [0_u8; 4096];
    let mut truncated = false;
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if captured.len() < cap {
                    let take = n.min(cap - captured.len());
                    if let Some(slice) = buf.get(..take) {
                        captured.extend_from_slice(slice);
                    }
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
        }
    }
    let mut text = String::from_utf8_lossy(&captured).into_owned();
    if truncated {
        text.push_str("\n...[log truncated]");
    }
    text
}

fn join_log_thread(handle: Option<thread::JoinHandle<String>>) -> String {
    handle.and_then(|h| h.join().ok()).unwrap_or_default()
}

fn combine_logs(stdout: &str, stderr: &str) -> String {
    match (stdout.trim().is_empty(), stderr.trim().is_empty()) {
        (true, true) => String::new(),
        (false, true) => stdout.to_owned(),
        (true, false) => stderr.to_owned(),
        (false, false) => format!("{stdout}\n{stderr}"),
    }
}

fn read_bounded_file(path: &Path, max_bytes: usize) -> Result<Vec<u8>, SimError> {
    let file = File::open(path)
        .map_err(|e| SimError::ExecutionFailed(format!("cannot open {}: {e}", path.display())))?;
    let cap = u64::try_from(max_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut buf = Vec::new();
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(|e| SimError::ExecutionFailed(format!("cannot read {}: {e}", path.display())))?;
    if buf.len() > max_bytes {
        return Err(SimError::LimitExceeded(
            "the result file is too large: save fewer signals or simulate a shorter time",
        ));
    }
    Ok(buf)
}

fn extract_ngspice_version(log: &str) -> Option<String> {
    for line in log.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("** ")
            && rest.to_ascii_lowercase().contains("ngspice")
        {
            return Some(rest.trim().to_owned());
        }
    }
    None
}

fn is_diagnostic_error_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    [
        "error",
        "fatal",
        "undefined",
        "cannot",
        "unknown",
        "could not",
        "no such",
        "abort",
        "singular",
        "failed",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

fn format_ngspice_failure_log(stdout: &str, stderr: &str, max_lines: usize) -> String {
    let mut selected: Vec<String> = Vec::new();
    let mut push_unique = |line: &str| {
        if selected.len() >= max_lines {
            return;
        }
        if !selected.iter().any(|existing| existing == line) {
            selected.push(line.to_owned());
        }
    };

    for src in [stderr, stdout] {
        for raw in src.lines() {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && is_diagnostic_error_line(trimmed) {
                push_unique(trimmed);
            }
        }
    }

    let tail_src = if stderr.lines().any(|l| !l.trim().is_empty()) {
        stderr
    } else {
        stdout
    };
    let tail_lines: Vec<&str> = tail_src
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let start = tail_lines.len().saturating_sub(max_lines);
    for line in tail_lines.get(start..).unwrap_or(&[]) {
        push_unique(line);
    }

    selected.join("\n")
}

fn sanitize_extra_rel_path(raw: &str) -> Result<Vec<String>, SimError> {
    if raw.contains('\0') {
        return Err(SimError::UnsafeDeck(
            "model file path contains NUL byte".to_owned(),
        ));
    }
    let normalized = raw.replace('\\', "/");
    let stripped = normalized.trim_start_matches('/');
    let mut parts = Vec::new();
    for seg in stripped.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains(':') {
            return Err(SimError::UnsafeDeck(format!(
                "unsafe model file path `{raw}` rejected"
            )));
        }
        parts.push(seg.to_owned());
    }
    if parts.is_empty() {
        return Err(SimError::UnsafeDeck(
            "model file path cannot be empty".to_owned(),
        ));
    }
    Ok(parts)
}

fn write_staged_file(dst: &Path, content: &str) -> Result<(), SimError> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            SimError::ExecutionFailed(format!("failed to create staged model dir: {e}"))
        })?;
    }
    fs::write(dst, content.as_bytes())
        .map_err(|e| SimError::ExecutionFailed(format!("failed to write staged model file: {e}")))
}

fn stage_extra_files(run_dir: &Path, extra_files: &[(String, String)]) -> Result<(), SimError> {
    if extra_files.len() > MAX_EXTRA_FILES {
        return Err(SimError::LimitExceeded(
            "extra model file count exceeds 256-file limit",
        ));
    }
    let mut total_bytes = 0usize;
    let mut claimed_basenames: BTreeSet<String> = BTreeSet::new();
    for (rel_raw, content) in extra_files {
        total_bytes = total_bytes.saturating_add(content.len());
        if total_bytes > MAX_EXTRA_FILE_BYTES {
            return Err(SimError::LimitExceeded(
                "extra model files exceed 8 MiB limit",
            ));
        }
        let parts = sanitize_extra_rel_path(rel_raw)?;
        let mut full_dst = run_dir.to_path_buf();
        for seg in &parts {
            full_dst.push(seg);
        }
        write_staged_file(&full_dst, content)?;

        if parts.len() > 1 {
            let mut sub_dst = run_dir.to_path_buf();
            for seg in parts.iter().skip(1) {
                sub_dst.push(seg);
            }
            write_staged_file(&sub_dst, content)?;
        }

        if let Some(base) = parts.last()
            && claimed_basenames.insert(base.clone())
        {
            write_staged_file(&run_dir.join(base), content)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raw::parse_raw_bytes;
    use ferroschem_waveform::{SignalData, TraceProjection, analyze_bode};

    fn ngspice_available() -> bool {
        NativeNgspiceBackend::default().probe_version().is_ok()
    }

    #[test]
    fn live_ngspice_runs_rc_op_ac_and_tran() -> Result<(), Box<dyn std::error::Error>> {
        if !ngspice_available() {
            return Ok(());
        }
        let backend = NativeNgspiceBackend::default();
        let deck = "\
* FerroSchem RC low-pass verification
V1 in 0 DC 1 AC 1 PULSE(0 1 0 1n 1n 5u 10u)
R1 in out 1k
C1 out 0 1n
.op
.ac dec 20 1k 10Meg
.tran 50n 2u
.end
";
        let out = backend.run(&SimRequest::new(deck))?;
        assert_eq!(out.exit_code, 0);
        let ds = parse_raw_bytes(&out.raw_bytes)?;
        assert_eq!(ds.plots.len(), 3);

        // AC plot: theoretical -3dB = 1 / (2*pi*1k*1n) = 159.155 kHz
        let ac = ds
            .plots
            .iter()
            .find(|p| p.plot_name.to_ascii_lowercase().contains("ac"))
            .ok_or("missing AC plot")?;
        let freqs = ac.x_values().ok_or("missing AC frequency axis")?;
        let (_, vout_ac) = ac.signal_by_name("v(out)").ok_or("missing AC v(out)")?;
        let SignalData::Complex(vals) = &vout_ac.data else {
            return Err("expected complex AC samples".into());
        };
        let bode = analyze_bode(&freqs, vals).ok_or("bode analysis returned None")?;
        let f3db = bode.cutoff_3db_hz.ok_or("missing -3dB cutoff")?;
        let rel_err = (f3db - 159_154.94).abs() / 159_154.94;
        assert!(
            rel_err < 0.03,
            "expected ~159.15 kHz -3dB cutoff, got {f3db} Hz (rel_err={rel_err})"
        );
        assert!(
            bode.passband_gain_db.abs() < 0.1,
            "expected ~0 dB passband gain, got {}",
            bode.passband_gain_db
        );

        // OP plot: v(out) == 1.0 V
        let op = ds
            .plots
            .iter()
            .find(|p| p.plot_name.to_ascii_lowercase().contains("operating"))
            .ok_or("missing OP plot")?;
        let (_, vout) = op.signal_by_name("v(out)").ok_or("missing v(out) in OP")?;
        let v_dc = vout.data.real_at(0).ok_or("missing OP sample")?;
        assert!((v_dc - 1.0).abs() < 1e-6);

        // Tran plot sanity check
        let tran = ds
            .plots
            .iter()
            .find(|p| p.plot_name.to_ascii_lowercase().contains("transient"))
            .ok_or("missing Transient plot")?;
        assert!(tran.point_count() > 5);
        assert_eq!(TraceProjection::Real, TraceProjection::Real);
        Ok(())
    }

    #[test]
    fn native_backend_rejects_shell_escape_and_outside_sandbox_includes()
    -> Result<(), Box<dyn std::error::Error>> {
        let backend = NativeNgspiceBackend::default();
        let bad = "* unsafe\n.control\nshell id\n.endc\n.end\n";
        assert!(matches!(
            backend.run(&SimRequest::new(bad)),
            Err(SimError::UnsafeDeck(_))
        ));

        let sandbox = TempRunDir::create()?;
        let outside = TempRunDir::create()?;
        let outside_lib = outside.path().join("secret.lib");
        fs::write(&outside_lib, "* secret\n")?;
        let deck = format!(
            ".include \"{}\"\nV1 1 0 1\n.op\n.end\n",
            outside_lib.display()
        );
        let err = validate_sandbox_includes(&deck, &[sandbox.path().to_path_buf()], None);
        assert!(matches!(err, Err(SimError::UnsafeDeck(_))));

        let traversal = ".include \"../secret.lib\"\n";
        let err2 = validate_sandbox_includes(traversal, &[sandbox.path().to_path_buf()], None);
        assert!(matches!(err2, Err(SimError::UnsafeDeck(_))));

        // Extra files reject path traversal.
        let stage_dir = TempRunDir::create()?;
        let traversal_extra = vec![("../escape.lib".to_owned(), "* bad\n".to_owned())];
        assert!(matches!(
            stage_extra_files(stage_dir.path(), &traversal_extra),
            Err(SimError::UnsafeDeck(_))
        ));

        // Extra files resolve `.include qa_models.lib` cleanly in native ngspice.
        if backend.probe_version().is_ok() {
            let req = SimRequest {
                deck:
                    "* include extra\n.include qa_models.lib\nV1 in 0 1\nD1 in 0 DMOD\n.op\n.end\n"
                        .to_owned(),
                timeout_ms: DEFAULT_TIMEOUT_MS,
                working_dir: None,
                extra_files: vec![(
                    "qa-pdk/qa_models.lib".to_owned(),
                    ".model DMOD D\n".to_owned(),
                )],
                spiceinit: None,
            };
            let out = backend.run(&req)?;
            assert_eq!(out.exit_code, 0);
            let ds = parse_raw_bytes(&out.raw_bytes)?;
            assert_eq!(ds.plots.len(), 1);

            // Staged sanitized .spiceinit executes without leaking unsafe directives.
            let mut init_req =
                SimRequest::new("* with staged spiceinit\nV1 in 0 1\nR1 in 0 1k\n.op\n.end\n");
            init_req.spiceinit = Some("set ngbehavior=hsa ; comment\noption klu\n".to_owned());
            let init_out = backend.run(&init_req)?;
            assert_eq!(init_out.exit_code, 0);

            let mut bad_init_req = SimRequest::new("* bad init\nV1 in 0 1\n.op\n.end\n");
            bad_init_req.spiceinit = Some("shell id\n".to_owned());
            assert!(matches!(
                backend.run(&bad_init_req),
                Err(SimError::UnsafeDeck(_))
            ));
        }

        // Sandbox rejects spiceinit OSDI/sourcepath escapes and unsafe working_dir chars.
        let outside_osdi = outside.path().join("evil.osdi");
        fs::write(&outside_osdi, "fake")?;
        let sandbox_backend = NativeNgspiceBackend {
            sandbox_include_dirs: Some(vec![sandbox.path().to_path_buf()]),
            ..Default::default()
        };
        let mut osdi_escape_req = SimRequest::new("* osdi escape\nV1 1 0 1\n.op\n.end\n");
        osdi_escape_req.spiceinit = Some(format!("osdi \"{}\"\n", outside_osdi.display()));
        assert!(matches!(
            sandbox_backend.run(&osdi_escape_req),
            Err(SimError::UnsafeDeck(_))
        ));

        let evil_dir = outside.path().join("bad\"dir");
        if fs::create_dir_all(&evil_dir).is_ok() {
            let mut wd_escape_req = SimRequest::new("* wd escape\nV1 1 0 1\n.op\n.end\n");
            wd_escape_req.working_dir = Some(evil_dir.to_string_lossy().into_owned());
            wd_escape_req.extra_files = vec![("m.lib".into(), "* ok\n".into())];
            wd_escape_req.spiceinit = Some("option klu\n".to_owned());
            assert!(matches!(
                backend.run(&wd_escape_req),
                Err(SimError::UnsafeDeck(_))
            ));
        }
        Ok(())
    }

    #[test]
    fn failure_log_surfaces_stderr_diagnostics_past_blank_lines() {
        let mut stdout = String::new();
        for _ in 0..50 {
            stdout.push_str("\n\n");
        }
        stdout.push_str("Note: No compatibility mode selected!\n");
        let stderr = "\n\nUndefined parameter [vcc]\nCannot compute substitute\n\n";
        let excerpt = format_ngspice_failure_log(&stdout, stderr, 30);
        assert!(excerpt.contains("Undefined parameter [vcc]"));
        assert!(excerpt.contains("Cannot compute substitute"));
    }
}
