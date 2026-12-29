// SPDX-License-Identifier: GPL-3.0-or-later
//! Native subprocess `ngspice` backend (`#[cfg(not(target_arch = "wasm32"))]`).

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lunarschem_files::plain_names;

use crate::SimError;
use crate::backend::{
    DEFAULT_TIMEOUT_MS, MAX_EXTRA_FILE_BYTES, MAX_EXTRA_FILES, MAX_LOG_BYTES, MAX_TIMEOUT_MS,
    SimBackend, SimOutput, SimRequest,
};
use crate::control::{
    RESULTS_FILE, analyses_as_cards, control_changes_circuit, control_runs_analyses,
    with_binary_results, with_result_writes,
};
use crate::cosim::{
    DIGITAL_VCD_FILE, MAX_DIGITAL_VCD_BYTES, validate_cosim_models, with_digital_capture,
};
use crate::deck::saves::{source_dirs, supply_save_file};
use crate::deck::trim::trim_deck;
use crate::measure::{EMPTY_VECTOR, NOTHING_WRITTEN, with_measure_capture, without_empty_vectors};
use crate::raw::MAX_RAW_BYTES;
use crate::run::launch::retry_busy;
use crate::run::live::{LivePreview, preview, preview_unless};
use crate::run::{raw_columns, written};
use crate::safety::{validate_project_file, validate_run_deck, validate_run_file};
use crate::spiceinit::sanitize_spiceinit;
use crate::{foreign_osdi::load_from_source, openvaf::OpenVafConfig};

static RUN_SEQ: AtomicU64 = AtomicU64::new(1);

/// Native `ngspice` CLI subprocess runner implementing [`SimBackend`].
#[derive(Debug, Clone)]
pub struct NativeNgspiceBackend {
    /// An explicit `ngspice` program; `None` resolves it through `lunarschem_toolpaths` each
    /// run, so a path found after start-up or changed in Preferences is used at once.
    pub ngspice_bin: Option<PathBuf>,
    pub default_timeout_ms: u64,
    pub max_raw_bytes: usize,
    pub max_log_bytes: usize,
    pub sandbox_include_dirs: Option<Vec<PathBuf>>,
}

impl Default for NativeNgspiceBackend {
    fn default() -> Self {
        Self {
            ngspice_bin: None,
            default_timeout_ms: DEFAULT_TIMEOUT_MS,
            max_raw_bytes: MAX_RAW_BYTES,
            max_log_bytes: MAX_LOG_BYTES,
            sandbox_include_dirs: None,
        }
    }
}

impl NativeNgspiceBackend {
    /// The `ngspice` program a run starts now.
    #[must_use]
    pub fn program(&self) -> PathBuf {
        self.ngspice_bin
            .clone()
            .map(lunarschem_toolpaths::from_any_folder)
            .unwrap_or_else(|| lunarschem_toolpaths::program(lunarschem_toolpaths::Tool::Ngspice))
    }

    /// Construct a backend pointing at an explicit `ngspice` binary path.
    #[must_use]
    pub fn with_binary(path: impl Into<PathBuf>) -> Self {
        Self {
            ngspice_bin: Some(path.into()),
            ..Self::default()
        }
    }

    /// Query `ngspice --version` and return the first non-empty version banner line.
    pub fn probe_version(&self) -> Result<String, SimError> {
        let program = self.program();
        let mut cmd = Command::new(&program);
        cmd.arg("--version").stdin(Stdio::null());
        lunarschem_toolpaths::launch::prepare(&mut cmd);
        let out = retry_busy(|| cmd.output()).map_err(|e| {
            SimError::BackendUnavailable(format!("failed to launch `{}`: {e}", program.display()))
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
        self.run_until(request, &AtomicBool::new(false))
    }

    fn run_until(&self, request: &SimRequest, stop: &AtomicBool) -> Result<SimOutput, SimError> {
        self.execute(request, stop, &AtomicBool::new(false), None)
    }

    fn run_watched(
        &self,
        request: &SimRequest,
        stop: &AtomicBool,
        keep: &AtomicBool,
        watch: &mut dyn FnMut(LivePreview),
    ) -> Result<SimOutput, SimError> {
        self.execute(request, stop, keep, Some(watch))
    }
}

/// How often a watched run is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(400);
/// The most rows one look reads.
const PREVIEW_BYTES: usize = 16 * 1024 * 1024;

impl NativeNgspiceBackend {
    /// Run, and run once more without empty vectors if `write` then saved nothing.
    fn execute(
        &self,
        request: &SimRequest,
        stop: &AtomicBool,
        keep: &AtomicBool,
        mut watch: Option<&mut dyn FnMut(LivePreview)>,
    ) -> Result<SimOutput, SimError> {
        let first = watch
            .as_mut()
            .map(|w| &mut **w as &mut dyn FnMut(LivePreview));
        let result = self.execute_once(request, stop, keep, first, false);
        let nothing = match &result {
            Ok(output) => output.log.contains(NOTHING_WRITTEN),
            Err(e) => {
                let said = e.to_string();
                said.contains(NOTHING_WRITTEN) || said.contains(EMPTY_VECTOR)
            }
        };
        if nothing && !stop.load(Ordering::Relaxed) {
            return self.execute_once(request, stop, keep, watch, true);
        }
        result
    }

    fn execute_once(
        &self,
        request: &SimRequest,
        stop: &AtomicBool,
        keep: &AtomicBool,
        mut watch: Option<&mut dyn FnMut(LivePreview)>,
        drop_empty: bool,
    ) -> Result<SimOutput, SimError> {
        validate_run_deck(&request.deck)?;
        validate_cosim_models(&request.deck, &request.cosim.libraries)?;
        for (name, text) in &request.extra_files {
            let check = validate_run_file(text)
                .and_then(|()| validate_cosim_models(text, &request.cosim.libraries));
            check.map_err(|e| in_file(name, e))?;
        }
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
            .filter(|p| p.is_dir())
            // ngspice runs elsewhere, so a path from here would not lead back.
            .and_then(|p| std::path::absolute(p).ok());

        if let Some(dir) = &work_dir {
            check_project_includes(&request.deck, dir)?;
        }

        let run_dir = TempRunDir::create()?;
        let with_copies = copy_blocks(request, run_dir.path())?;
        let blocks_copied = with_copies.is_some();
        let request = with_copies.as_ref().unwrap_or(request);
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
            check_extra_includes(run_dir.path(), &request.extra_files, &effective_allowed)?;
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
        let vcd_path = run_dir.path().join(DIGITAL_VCD_FILE);
        let captured = with_digital_capture(
            &request.deck,
            &request.cosim.digital_nodes,
            &vcd_path.to_string_lossy(),
            &raw_path.to_string_lossy(),
        )?;
        // A deck's own `.meas` results are skipped when `-r` names the raw file.
        let measured = match &captured {
            Some(_) => None,
            None => with_measure_capture(&request.deck, &raw_path.to_string_lossy())?,
        };
        // A testbench whose control block runs the analyses writes its own results.
        let own_control =
            captured.is_none() && measured.is_none() && control_runs_analyses(&request.deck);
        let written_to = own_control
            .then(|| with_result_writes(&request.deck))
            .flatten();
        let deck_text = captured
            .as_deref()
            .or(measured.as_deref())
            .or(written_to.as_deref())
            .unwrap_or(&request.deck);
        let dropped = drop_empty
            .then(|| without_empty_vectors(deck_text))
            .flatten();
        let deck_text = dropped.as_deref().unwrap_or(deck_text);
        // Only the definitions the circuit uses, which ngspice reads many times faster.
        let from = work_dir
            .as_deref()
            .filter(|_| request.extra_files.is_empty())
            .unwrap_or_else(|| run_dir.path());
        let search = source_dirs(staged_init.as_deref().unwrap_or(""), |name| {
            env::var(name).ok()
        });
        let supplied = supply_save_file(deck_text, from, run_dir.path(), &search);
        let deck_text = supplied.as_deref().unwrap_or(deck_text);
        let trimmed = env::var_os("LUNARSCHEM_FULL_MODELS")
            .is_none()
            .then(|| trim_deck(deck_text, from, &search))
            .flatten();
        let deck_text = trimmed.as_deref().unwrap_or(deck_text);
        fs::write(&deck_path, with_binary_results(deck_text))
            .map_err(|e| SimError::ExecutionFailed(format!("failed to write temp deck: {e}")))?;

        let started = Instant::now();
        let program = self.program();
        let mut cmd = Command::new(&program);
        // A variable the user set themselves wins.
        for (name, value) in lunarschem_toolpaths::ngspice_env(&program) {
            if env::var_os(name).is_none() {
                cmd.env(name, value);
            }
        }
        // Its files go to a folder of this run, from which ngspice still finds what the
        // schematic's folder holds.
        let staged_init = if own_control {
            let mut text = staged_init.unwrap_or_default();
            if let Some(wd) = &work_dir {
                let wd = wd.to_string_lossy();
                if wd.contains(['\n', '\r', '\0', '"', '\'', ';', '`', '|', '>', '<', '$']) {
                    return Err(SimError::UnsafeDeck(
                        "working_dir contains unsafe characters for staged .spiceinit".to_owned(),
                    ));
                }
                text.push_str(&format!(
                    "\nsetcs sourcepath = ( $sourcepath \"{wd}\" \"{wd}/simulations\" )\n"
                ));
            }
            Some(text)
        } else if blocks_copied {
            // It runs in its own folder, where the copies are, and needs a way back to the design's.
            Some(staged_init.unwrap_or_default())
        } else {
            staged_init
        };
        // Compiled models of another system are built again from the PDK's sources.
        let mut notes = Vec::new();
        let staged_init = match staged_init {
            Some(text) if self.sandbox_include_dirs.is_none() => {
                match load_from_source(&text, |n| env::var(n).ok(), &OpenVafConfig::default()) {
                    Some((text, said)) => {
                        notes = said;
                        Some(text)
                    }
                    None => Some(text),
                }
            }
            other => other,
        };
        if let Some(init_text) = staged_init {
            let init_path = run_dir.path().join(".spiceinit");
            let mut final_init = init_text;
            let cwd_has_init = work_dir.as_ref().is_some_and(|wd| {
                wd.join(".spiceinit").exists()
                    || wd.join("spinit").exists()
                    || wd.join("spice.rc").exists()
            });
            let in_run_dir =
                cwd_has_init || !request.extra_files.is_empty() || own_control || blocks_copied;
            let effective_cwd = if in_run_dir {
                if let Some(wd) = &work_dir
                    && !own_control
                {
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

        cmd.arg("-b");
        // A captured or measured deck writes its raw file itself (see `with_digital_capture`
        // and `with_measure_capture`).
        if captured.is_none() && measured.is_none() && !own_control {
            cmd.arg("-r").arg(&raw_path);
        }
        cmd.arg(&deck_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        lunarschem_toolpaths::launch::prepare(&mut cmd);

        let mut child = retry_busy(|| cmd.spawn()).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                SimError::BackendUnavailable(format!(
                    "ngspice executable `{}` not found",
                    program.display()
                ))
            } else {
                SimError::ExecutionFailed(format!("failed to spawn `{}`: {e}", program.display()))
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
        // A measured run writes its file only at its end, so a second ngspice writes the same
        // circuit's points as they come, for the preview alone. The results are the first one's.
        let preview_path = run_dir.path().join("preview.raw");
        // A block that changes the circuit is previewed by what it has written so far.
        let cards = (own_control && !control_changes_circuit(&request.deck))
            .then(|| analyses_as_cards(&request.deck));
        let shadowed = measured
            .is_some()
            .then_some(request.deck.as_str())
            .or(cards.as_deref());
        let before = written::names(run_dir.path());
        let shadow = shadowed
            .filter(|deck| watch.is_some() && has_spare_core(deck))
            .and_then(|deck| {
                Shadow::start(&cmd, run_dir.path(), deck, (from, &search), &preview_path)
            });
        let results_path = run_dir.path().join(RESULTS_FILE);
        let watched_path = if shadow.is_some() {
            &preview_path
        } else if own_control {
            &results_path
        } else {
            &raw_path
        };

        let mut looked = Instant::now();
        let mut written = 0;
        let status = loop {
            if let Some(watch) = watch.as_mut()
                && looked.elapsed() >= LOOK_EVERY
            {
                let size = fs::metadata(watched_path).map_or(0, |m| m.len());
                if size != written {
                    written = size;
                    // Stop and the time limit do not wait for a preview.
                    let ended = || stop.load(Ordering::SeqCst) || started.elapsed() >= deadline;
                    if let Some(partial) = preview_unless(watched_path, PREVIEW_BYTES, &ended) {
                        watch(partial);
                    }
                }
                // From its end, so that slow looks do not follow each other without a pause.
                looked = Instant::now();
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    let stopped = stop.load(Ordering::SeqCst);
                    if stopped || started.elapsed() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        if (!stopped || keep.load(Ordering::SeqCst))
                            && let Some(watch) = watch.as_mut()
                            && let Some(all) = preview(watched_path, self.max_raw_bytes)
                        {
                            watch(LivePreview { last: true, ..all });
                        }
                        join_log_thread(stdout_handle);
                        join_log_thread(stderr_handle);
                        return Err(if stopped {
                            SimError::Stopped
                        } else {
                            SimError::Timeout { timeout_ms }
                        });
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
        let mut log = combine_logs(&stdout_text, &stderr_text);
        if !notes.is_empty() {
            log = format!("{}\n{log}", notes.join("\n"));
        }
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let exit_code = status.code().unwrap_or(-1);

        if own_control {
            if let Some(wd) = &work_dir {
                written::keep(
                    run_dir.path(),
                    &before,
                    RESULTS_FILE,
                    &wd.join("simulations"),
                );
            }
            let all = written::raw_results(run_dir.path(), &before, self.max_raw_bytes)?;
            fs::write(&raw_path, all).map_err(|e| {
                SimError::ExecutionFailed(format!("failed to gather the results: {e}"))
            })?;
        }

        let without_inner = if raw_columns::has_layout(deck_text) {
            raw_columns::read_without_inner_currents(&raw_path, self.max_raw_bytes)
        } else {
            None
        };
        let raw = match without_inner {
            Some(bytes) => Ok(bytes),
            None => read_bounded_file(&raw_path, self.max_raw_bytes),
        };
        let raw_bytes = match raw {
            // Without one finished analysis, ngspice writes its table of constants.
            Ok(bytes) if raw_columns::only_constants(&bytes) => {
                return Err(no_results(exit_code, &stdout_text, &stderr_text));
            }
            Ok(bytes) if !bytes.is_empty() => bytes,
            Ok(_) => {
                return Err(no_results(exit_code, &stdout_text, &stderr_text));
            }
            Err(SimError::LimitExceeded(msg)) => return Err(SimError::LimitExceeded(msg)),
            // A netlist it cannot read: no file at all.
            Err(_) if !raw_path.exists() => {
                return Err(no_results(exit_code, &stdout_text, &stderr_text));
            }
            Err(err) => {
                let excerpt = format_ngspice_failure_log(&stdout_text, &stderr_text, 30);
                return Err(SimError::ExecutionFailed(format!(
                    "ngspice exited with code {exit_code} without readable .raw ({err})\n{excerpt}"
                )));
            }
        };

        let simulator_version = extract_ngspice_version(&log);
        let digital_vcd = if captured.is_some() {
            read_bounded_file(&vcd_path, MAX_DIGITAL_VCD_BYTES)
                .ok()
                .filter(|b| !b.is_empty())
        } else {
            None
        };
        Ok(SimOutput {
            raw_bytes,
            log,
            exit_code,
            duration_ms,
            simulator_version,
            digital_vcd,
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
        let canon = lunarschem_files::real_path(dir).map_err(|e| {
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
        let canon = lunarschem_files::real_path(&resolved).map_err(|_| {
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
        let canon = lunarschem_files::real_path(dir).map_err(|e| {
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
                // One line can set more than one variable.
                for (at, name) in rest.match_indices("sourcepath") {
                    let after = rest.get(at + name.len()..).unwrap_or("").trim_start();
                    let Some(value) = after.strip_prefix('=').map(str::trim_start) else {
                        continue;
                    };
                    let items = match value.strip_prefix('(') {
                        Some(list) => quoted_words(list.split(')').next().unwrap_or("")),
                        None => quoted_words(value).into_iter().take(1).collect(),
                    };
                    for item in items {
                        if item != "$sourcepath" && !item.is_empty() {
                            check_sandbox_path(
                                &item,
                                &base_dir,
                                &canonical_roots,
                                "sourcepath",
                                line_no,
                            )?;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The words of `text`, where quotes keep spaces in a word and are taken off.
fn quoted_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_quotes = false;
    for c in text.chars() {
        if c == '"' {
            in_quotes = !in_quotes;
        } else if c.is_ascii_whitespace() && !in_quotes {
            words.push(std::mem::take(&mut word));
        } else {
            word.push(c);
        }
    }
    words.push(word);
    words.retain(|word| !word.is_empty());
    words
}

fn in_file(name: &str, error: SimError) -> SimError {
    match error {
        SimError::UnsafeDeck(why) => SimError::UnsafeDeck(format!("{name}: {why}")),
        other => other,
    }
}

/// The files that the `.include` and `.lib` lines of `text` name.
fn included_files(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter_map(|line| {
        let line = line.trim_start();
        let word = line.split_ascii_whitespace().next()?;
        let known = [".include", ".inc", ".lib"];
        let is_include = known.iter().any(|known| word.eq_ignore_ascii_case(known));
        extract_include_path(line.get(word.len()..)?).filter(|_| is_include)
    })
}

/// The files sent with a deck include others as well. They may not name one outside of `allowed`. A file
/// is staged in up to three places, and a name with `..` leads elsewhere from each.
fn check_extra_includes(
    run_dir: &Path,
    extra_files: &[(String, String)],
    allowed: &[PathBuf],
) -> Result<(), SimError> {
    let roots: Vec<PathBuf> = allowed
        .iter()
        .filter_map(|dir| lunarschem_files::real_path(dir).ok())
        .collect();
    for (name, text) in extra_files {
        let parts = sanitize_extra_rel_path(name)?;
        let folder: PathBuf = parts.iter().take(parts.len().saturating_sub(1)).collect();
        let below: PathBuf = folder.iter().skip(1).collect();
        let folders = [
            run_dir.join(folder),
            run_dir.join(below),
            run_dir.to_path_buf(),
        ];
        for file in included_files(text) {
            for from in &folders {
                let Ok(real) = lunarschem_files::real_path(from.join(file)) else {
                    continue;
                };
                if !roots.iter().any(|root| real.starts_with(root)) {
                    return Err(SimError::UnsafeDeck(format!(
                        "{name} includes `{file}`, which is outside --sandbox-includes"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Most files of a project looked at before a run, and the largest one.
const MAX_CHECKED_FILES: usize = 256;
const MAX_CHECKED_BYTES: usize = 8 * 1024 * 1024;

/// ngspice also runs the commands in the files that a deck includes. Those in the folder of the project
/// came with it, from anyone, so they are looked at like the deck.
fn check_project_includes(deck: &str, project: &Path) -> Result<(), SimError> {
    let Ok(project) = lunarschem_files::real_path(project) else {
        return Ok(());
    };
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    let mut texts = vec![(project.clone(), deck.to_owned())];
    while let Some((folder, text)) = texts.pop() {
        for file in included_files(&text) {
            let found = [&folder, &project].map(|from| from.join(file));
            let found = found
                .iter()
                .find_map(|p| lunarschem_files::real_path(p).ok());
            let Some(path) = found.filter(|path| path.starts_with(&project)) else {
                continue;
            };
            if seen.len() >= MAX_CHECKED_FILES || !seen.insert(path.clone()) {
                continue;
            }
            let Ok(bytes) = read_bounded_file(&path, MAX_CHECKED_BYTES) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            validate_project_file(&text).map_err(|e| in_file(file, e))?;
            let folder = path
                .parent()
                .map_or_else(|| project.clone(), Path::to_path_buf);
            texts.push((folder, text));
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
    let canon = lunarschem_files::real_path(&resolved).map_err(|_| {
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

/// Whether a second ngspice can run without slowing the first, on a deck it would compute alike.
fn has_spare_core(deck: &str) -> bool {
    let random = ["agauss", "gauss(", "aunif", "unif(", "trnoise", "trrandom"];
    let deck = deck.to_ascii_lowercase();
    thread::available_parallelism().is_ok_and(|n| n.get() >= 4)
        && !random.iter().any(|word| deck.contains(word))
}

/// The second ngspice of a watched, measured run. It ends when dropped.
struct Shadow(std::process::Child);

impl Shadow {
    /// `main`'s program, folder and environment on `deck` as it is, writing `raw` as it goes.
    /// `None` when it cannot start: the run then has no preview.
    fn start(
        main: &Command,
        dir: &Path,
        deck: &str,
        (from, search): (&Path, &[PathBuf]),
        raw: &Path,
    ) -> Option<Self> {
        let path = dir.join("preview.cir");
        let trimmed = env::var_os("LUNARSCHEM_FULL_MODELS")
            .is_none()
            .then(|| trim_deck(deck, from, search))
            .flatten();
        let deck = with_binary_results(trimmed.as_deref().unwrap_or(deck));
        fs::write(&path, deck).ok()?;
        let mut cmd = Command::new(main.get_program());
        for (name, value) in main.get_envs() {
            if let Some(value) = value {
                cmd.env(name, value);
            }
        }
        if let Some(cwd) = main.get_current_dir() {
            cmd.current_dir(cwd);
        }
        // All of the first one's flags, but not the deck it names last.
        let flags = main.get_args().count().checked_sub(1)?;
        cmd.args(main.get_args().take(flags))
            .arg("-r")
            .arg(raw)
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        lunarschem_toolpaths::launch::prepare(&mut cmd);
        cmd.spawn().ok().map(Self)
    }
}

impl Drop for Shadow {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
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
        let dir = env::temp_dir().join(format!("lunarschem-sim-{pid}-{nanos}-{seq}"));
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
            "the result file is too large: save fewer signals, turn off Save device currents (`--no-currents`), or simulate a shorter time",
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

/// A run that ended without results: what ngspice says is wrong comes first, how it ended last.
fn no_results(exit_code: i32, stdout: &str, stderr: &str) -> SimError {
    let excerpt = format_ngspice_failure_log(stdout, stderr, 30);
    let end = format!("ngspice exited with code {exit_code} and gave no results");
    SimError::ExecutionFailed(if excerpt.is_empty() {
        end
    } else {
        format!("{excerpt}\n{end}")
    })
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

/// `request` with its digital blocks copied into `run_dir` under short names, when ngspice could
/// not find them where they are; see [`plain_names`].
fn copy_blocks(request: &SimRequest, run_dir: &Path) -> Result<Option<SimRequest>, SimError> {
    let blocks = &request.cosim.libraries;
    if blocks.iter().all(|b| plain_names::fits_model_line(b)) {
        return Ok(None);
    }
    let copies = plain_names::copy_plain(blocks, run_dir)
        .map_err(|e| SimError::ExecutionFailed(format!("cannot copy a digital block: {e}")))?;
    let mut request = request.clone();
    request.deck = plain_names::name_copies(&request.deck, &copies);
    for (_, text) in &mut request.extra_files {
        *text = plain_names::name_copies(text, &copies);
    }
    Ok(Some(request))
}

fn stage_extra_files(run_dir: &Path, extra_files: &[(String, String)]) -> Result<(), SimError> {
    if extra_files.len() > MAX_EXTRA_FILES {
        return Err(SimError::LimitExceeded(
            "extra model file count exceeds the limit of 8192",
        ));
    }
    let mut total_bytes = 0usize;
    let mut claimed_basenames: BTreeSet<String> = BTreeSet::new();
    for (rel_raw, content) in extra_files {
        total_bytes = total_bytes.saturating_add(content.len());
        if total_bytes > MAX_EXTRA_FILE_BYTES {
            return Err(SimError::LimitExceeded(
                "extra model files exceed the 96 MiB limit",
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
mod tests;
