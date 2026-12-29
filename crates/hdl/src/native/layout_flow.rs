// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs LibreLane for a [`LayoutRequest`] and brings its results to the project (ADR 0042).
//!
//! LibreLane starts OpenROAD, Yosys and the other tools itself. When they are installed they are
//! used as they are. Otherwise LibreLane's container has them, which needs Docker or Podman.
//!
//! The run has a folder of its own in the user's cache, because a run leaves many files and its
//! tools do not take every folder name. Only the results go to the project, and only when there is a
//! layout, so that a failed run leaves the last good one alone.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use lunarschem_core::sha256_hex;
use lunarschem_toolpaths::Tool;
use serde_json::Value;

use super::process::{Limits, StepResult, run_step};
use super::stage::RunDir;
use crate::missing;
use crate::{
    Diagnostic, HdlError, LayoutReport, LayoutRequest, LayoutStep, MAX_LOG_BYTES, Severity,
    Simulator, parse_diagnostics,
};

/// The name of the run in its folder.
const RUN: &str = "lunarschem";
/// The first step after synthesis.
const AFTER_SYNTHESIS: &str = "Checker.YosysUnmappedCells";
/// The report's file among the results.
const REPORT: &str = "layout.json";
/// Largest timing file read, unpacked.
const MAX_TIMING_FILE: u64 = 1024 * 1024 * 1024;
/// Largest metrics or settings file read.
const MAX_TEXT_FILE: u64 = 64 * 1024 * 1024;
/// Most problems kept in a report.
const MAX_PROBLEMS: usize = 20;
/// The variable that names the container program LibreLane starts, and its older name.
const ENGINE_VARS: [&str; 2] = ["LIBRELANE_CONTAINER_ENGINE", "OPENLANE_CONTAINER_ENGINE"];
/// What LibreLane says when it finds no container program, or one that does not answer.
const NO_ENGINE: &str = "No compatible container engine found";

/// The results that go to the project: their kind in LibreLane, here, and their ending.
const VIEWS: [(&str, &str, &str); 7] = [
    ("gds", "gds", "gds"),
    ("def", "def", "def"),
    ("lef", "lef", "lef"),
    ("nl", "netlist", "nl.v"),
    ("pnl", "powered_netlist", "pnl.v"),
    ("spice", "spice", "spice"),
    ("sdc", "constraints", "sdc"),
];

/// How LibreLane can be started here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutTools {
    /// Its tools are installed.
    Installed,
    /// Its container has them.
    Container,
}

/// Whether a layout can be made here, and how.
///
/// # Errors
/// [`HdlError::Run`] says what to install.
pub fn find_layout_tools(container: Option<bool>) -> Result<LayoutTools, HdlError> {
    let found = |tool| lunarschem_toolpaths::resolve(tool).map(|r| r.path);
    let librelane = found(Tool::Librelane).ok_or_else(|| {
        HdlError::Run(format!(
            "{}; install it (librelane.readthedocs.io) or set its path in Preferences > Tools",
            missing::LIBRELANE
        ))
    })?;
    // Nix installs LibreLane with its tools, which only LibreLane itself sees then.
    let real = lunarschem_files::real_path(&librelane).unwrap_or(librelane);
    let installed = real.starts_with("/nix/store") || found(Tool::Openroad).is_some();
    if installed && container != Some(true) {
        return Ok(LayoutTools::Installed);
    }
    if container != Some(false) && found(Tool::Docker).is_some() {
        return Ok(LayoutTools::Container);
    }
    Err(HdlError::Run(format!(
        "{} (OpenROAD, Yosys and others). Install LibreLane with Nix, which brings them, or install Docker or Podman",
        missing::LIBRELANE_TOOLS
    )))
}

/// The folder of the run whose results go to `out_dir`. The command line names that from the current
/// folder, and two projects can have a `layout/top` each.
fn work_dir(out_dir: &str) -> PathBuf {
    let full = std::path::absolute(out_dir).unwrap_or_else(|_| PathBuf::from(out_dir));
    let key = sha256_hex(full.to_string_lossy().as_bytes());
    let key: String = key.chars().take(16).collect();
    lunarschem_toolpaths::folders::cache_dir("LUNARSCHEM_LAYOUT_CACHE", "layout").join(key)
}

/// What LibreLane needs to find the programs that LunarSchem found. It looks on `PATH` only, and an
/// app opened from the Finder or a menu has a short one, without `/usr/local/bin` on a Mac.
fn tool_environment(tools: &LayoutTools) -> Vec<(OsString, OsString)> {
    let found = |tool| lunarschem_toolpaths::resolve(tool).map(|r| r.path);
    let programs: Vec<PathBuf> = match tools {
        LayoutTools::Container => found(Tool::Docker).into_iter().collect(),
        LayoutTools::Installed => [
            Tool::Openroad,
            Tool::Yosys,
            Tool::Verilator,
            Tool::Klayout,
            Tool::Magic,
            Tool::Netgen,
        ]
        .into_iter()
        .filter_map(found)
        .collect(),
    };
    let mut env = Vec::new();
    let path = std::env::var_os("PATH").unwrap_or_default();
    if let Some(path) = path_with(&path, &programs) {
        env.push(("PATH".into(), path));
    }
    let named = ENGINE_VARS
        .iter()
        .any(|name| std::env::var_os(name).is_some());
    if *tools == LayoutTools::Container
        && !named
        && let Some(engine) = programs.into_iter().next()
    {
        env.push((ENGINE_VARS[0].into(), engine.into_os_string()));
    }
    env
}

/// `path` with the folders of `programs` that it lacks at its end, so that what it has still comes
/// first. `None` when it has them all.
fn path_with(path: &OsStr, programs: &[PathBuf]) -> Option<OsString> {
    let mut dirs: Vec<PathBuf> = std::env::split_paths(path).collect();
    let had = dirs.len();
    for program in programs {
        let folder = program.parent().filter(|dir| dir.is_absolute());
        if let Some(folder) = folder
            && !dirs.iter().any(|dir| dir == folder)
        {
            dirs.push(folder.to_path_buf());
        }
    }
    if dirs.len() == had {
        return None;
    }
    std::env::join_paths(dirs).ok()
}

/// Why a run ended before its flow began, from the end of its log. Of a Python error only the
/// message is kept: the lines of code before it say nothing to a user.
fn last_words(log: &str) -> Vec<String> {
    const TRACEBACK: &str = "Traceback (most recent call last):";
    if let Some((_, trace)) = log.rsplit_once(TRACEBACK) {
        // The code is indented, and the message is not.
        let message: Vec<&str> = trace
            .lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with(char::is_whitespace))
            .collect();
        if message.iter().any(|line| line.contains(NO_ENGINE)) {
            return vec![
                "LibreLane cannot use Docker or Podman. Start it, then make the layout again"
                    .into(),
            ];
        }
        if !message.is_empty() {
            return message.into_iter().take(6).map(str::to_owned).collect();
        }
    }
    let mut last: Vec<String> = log
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(6)
        .map(str::to_owned)
        .collect();
    last.reverse();
    last
}

fn failed(what: &str) -> impl FnOnce(std::io::Error) -> HdlError {
    let what = what.to_owned();
    move |e| HdlError::Run(format!("cannot {what}: {e}"))
}

/// Make the layout. A run that came to an end is a result, with what went wrong in it.
///
/// # Errors
/// An invalid request, tools that are missing, or files that cannot be read or written.
pub fn run_layout(request: &LayoutRequest, cancel: &AtomicBool) -> Result<LayoutReport, HdlError> {
    request.validate()?;
    let tools = find_layout_tools(request.container)?;
    let work = work_dir(&request.out_dir);
    if work.exists() {
        fs::remove_dir_all(&work).map_err(failed("clear the last run"))?;
    }
    fs::create_dir_all(&work).map_err(failed("make a folder for the run"))?;
    let work = lunarschem_files::real_path(&work).map_err(failed("find the run's folder"))?;
    let env = tool_environment(&tools);
    let run = Run {
        request,
        tools,
        limits: Limits {
            deadline: Instant::now() + Duration::from_millis(request.timeout_ms()),
            timeout_ms: request.timeout_ms(),
            cancel,
            dump_cap: None,
            env,
        },
        files: RunDir::keep(work),
        log: String::new(),
    };
    run.all()
}

struct Run<'a> {
    request: &'a LayoutRequest,
    tools: LayoutTools,
    limits: Limits<'a>,
    files: RunDir,
    log: String,
}

impl Run<'_> {
    fn all(mut self) -> Result<LayoutReport, HdlError> {
        let started = Instant::now();
        for folder in [
            self.files.path().to_string_lossy(),
            self.request.pdk_root.as_str().into(),
        ] {
            if folder.contains(char::is_whitespace) {
                return Err(HdlError::NotSupported(format!(
                    "a layout with a space in the folder `{folder}`; the layout tools do not take one"
                )));
            }
        }
        for file in &self.request.design.files {
            let path = format!("src/{}", file.path);
            self.files.write(&path, file.text.as_bytes())?;
        }
        let libs = self.cell_libs()?;

        // The size of the cells is known after synthesis, and the size of the die follows from it.
        self.configure(&libs, None)?;
        let mut step = self.start(&["--overwrite", "--to", "Yosys.Synthesis"])?;
        if step.stop.is_none() && step.code == Some(0) {
            let area = self.metrics()["design__instance__area"].as_f64();
            self.configure(&libs, area)?;
            step = self.start(&["--from", AFTER_SYNTHESIS])?;
        }
        let mut report = self.collect(&step)?;
        report.duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.deliver(&mut report)?;
        Ok(report)
    }

    fn configure(
        &self,
        libs: &BTreeMap<String, Vec<String>>,
        cell_area: Option<f64>,
    ) -> Result<(), HdlError> {
        let config = self.request.config("src", libs, cell_area);
        let text = serde_json::to_vec_pretty(&config)
            .map_err(|e| HdlError::Run(format!("cannot write the settings: {e}")))?;
        self.files.write("config.json", &text)
    }

    /// Run a part of the flow.
    fn start(&mut self, part: &[&str]) -> Result<StepResult, HdlError> {
        let folder = self.files.path().to_path_buf();
        let mut args: Vec<OsString> = Vec::new();
        if self.tools == LayoutTools::Container {
            // The run's folder is in the container already; naming it lets a stop find the container.
            args.extend(["--docker-no-tty", "--docker-mount"].map(OsString::from));
            args.push(folder.clone().into_os_string());
            args.push("--dockerized".into());
        }
        let request = self.request;
        args.extend(["--manual-pdk", "--pdk-root", &request.pdk_root].map(OsString::from));
        args.extend(["--pdk", &request.pdk].map(OsString::from));
        if let Some(library) = &request.cell_library {
            args.extend(["--scl", library].map(OsString::from));
        }
        args.extend(["--run-tag", RUN, "--condensed"].map(OsString::from));
        args.extend(part.iter().map(OsString::from));
        args.push("config.json".into());
        let program = super::program(Tool::Librelane);
        let result = run_step(
            "LibreLane",
            &program,
            &args,
            &folder,
            &self.limits,
            &mut self.log,
            MAX_LOG_BYTES,
        )?;
        if result.stop.is_some() && self.tools == LayoutTools::Container {
            stop_container(&folder);
        }
        Ok(result)
    }

    /// The timing files of the cells, by corner, unpacked into the run's folder. Some PDKs have them
    /// packed only, which not every step of the flow reads. Empty when the PDK's own will do.
    fn cell_libs(&self) -> Result<BTreeMap<String, Vec<String>>, HdlError> {
        let request = self.request;
        let pdk = Path::new(&request.pdk_root).join(&request.pdk);
        let settings = pdk.join("libs.tech/librelane");
        let common = read_text(&settings.join("config.tcl")).map_err(|_| {
            HdlError::Run(format!(
                "{} has no settings for LibreLane in {}",
                request.pdk,
                settings.display()
            ))
        })?;
        let library = request
            .cell_library
            .clone()
            .or_else(|| default_library(&common))
            .unwrap_or_default();
        let own = read_text(&settings.join(&library).join("config.tcl")).unwrap_or_default();
        let mut found = BTreeMap::new();
        for text in [&common, &own] {
            found.extend(timing_files(text, request, &library));
        }
        let packed = |path: &String| path.ends_with(".gz") || !Path::new(path).is_file();
        if !found.values().flatten().any(packed) {
            return Ok(BTreeMap::new());
        }
        for path in found.values_mut().flatten() {
            let source = if path.ends_with(".gz") || Path::new(path).is_file() {
                path.clone()
            } else {
                format!("{path}.gz")
            };
            let name = Path::new(&source)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let bytes = unpack(Path::new(&source))?;
            let to = format!("lib/{}", name.trim_end_matches(".gz"));
            self.files.write(&to, &bytes)?;
            *path = format!("dir::{to}");
        }
        Ok(found)
    }

    fn run_folder(&self) -> PathBuf {
        self.files.path().join("runs").join(RUN)
    }

    /// The state after the last step that ended: its results and what was measured.
    fn state(&self) -> Value {
        let mut steps = step_folders(&self.run_folder());
        steps.sort_by_key(|(step, _)| std::cmp::Reverse(step.number));
        let states = steps.iter().map(|(_, path)| path.join("state_out.json"));
        states
            .filter_map(|path| read_text(&path).ok())
            .find_map(|text| serde_json::from_str(&without_special_numbers(&text)).ok())
            .unwrap_or_default()
    }

    fn metrics(&self) -> Value {
        self.state()["metrics"].clone()
    }

    fn collect(&self, step: &StepResult) -> Result<LayoutReport, HdlError> {
        let mut report = LayoutReport::new(self.request, &self.metrics());
        report.stop.clone_from(&step.stop);
        let errors = read_text(&self.run_folder().join("error.log")).unwrap_or_default();
        let lines = errors
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty());
        report.problems = lines.map(str::to_owned).collect();
        if report.problems.is_empty() && step.stop.is_none() && step.code != Some(0) {
            // It ended before the flow began: the last words say why.
            report.problems = last_words(&self.log);
        }
        // The reason comes last.
        let extra = report.problems.len().saturating_sub(MAX_PROBLEMS);
        report.problems.drain(..extra);
        report.diagnostics = self.diagnostics();
        Ok(report)
    }

    /// The mistakes that the first step, Verilator's check, found, in files as the request names
    /// them.
    fn diagnostics(&self) -> Vec<Diagnostic> {
        let log = self
            .run_folder()
            .join("01-verilator-lint/verilator-lint.log");
        let mut found =
            parse_diagnostics(Simulator::Verilator, &read_text(&log).unwrap_or_default());
        let folder = self.files.path().file_name();
        let folder = folder.unwrap_or_default().to_string_lossy();
        let sources = format!("{folder}/src/");
        found.retain(|d| d.severity == Severity::Error && d.file.is_some());
        for file in found.iter_mut().filter_map(|d| d.file.as_mut()) {
            if let Some((_, name)) = file.split_once(&sources) {
                *file = name.to_owned();
            }
        }
        found
    }

    /// Put the results into the project. A layout there that was edited since it was made is kept
    /// under another name.
    fn deliver(&self, report: &mut LayoutReport) -> Result<(), HdlError> {
        let state = self.state();
        let view = |kind: &str| state[kind].as_str().map(|path| self.here(path));
        let Some(gds) = view("gds").filter(|path| path.is_file()) else {
            report.judge();
            return Ok(());
        };
        let out = Path::new(&self.request.out_dir);
        fs::create_dir_all(out).map_err(failed("make the folder of the layout"))?;
        let top = self.request.top();
        keep_edited(out, top)?;
        for (kind, name, ending) in VIEWS {
            let Some(from) = view(kind).filter(|path| path.is_file()) else {
                continue;
            };
            let file = format!("{top}.{ending}");
            let bytes = fs::read(&from).map_err(failed(&format!("read {file}")))?;
            lunarschem_files::write_file(&out.join(&file), &bytes)
                .map_err(failed(&format!("write {file}")))?;
            report.files.insert(name.to_owned(), file);
        }
        let bytes = fs::read(gds).map_err(failed("read the layout"))?;
        report.gds_sha256 = Some(sha256_hex(&bytes));
        report.judge();
        let text = serde_json::to_vec_pretty(&report)
            .map_err(|e| HdlError::Run(format!("cannot write the report: {e}")))?;
        lunarschem_files::write_file(&out.join(REPORT), &text).map_err(failed("write the report"))
    }

    /// A path the flow wrote down, on this computer: in the container a Windows folder has
    /// another name.
    fn here(&self, path: &str) -> PathBuf {
        let marker = format!("runs/{RUN}/");
        match path.split_once(&marker) {
            Some((_, rest)) => self.run_folder().join(rest),
            None => PathBuf::from(path),
        }
    }
}

/// Rename the layout in `out` when it is not the one the last run wrote.
fn keep_edited(out: &Path, top: &str) -> Result<(), HdlError> {
    let path = out.join(format!("{top}.gds"));
    let Ok(bytes) = fs::read(&path) else {
        return Ok(());
    };
    let written = read_layout_report(out).and_then(|report| report.gds_sha256);
    if written == Some(sha256_hex(&bytes)) {
        return Ok(());
    }
    let free = (1..10_000)
        .map(|n| out.join(format!("{top}.edited-{n}.gds")))
        .find(|path| !path.exists())
        .ok_or_else(|| HdlError::Run("too many edited layouts are kept already".to_owned()))?;
    fs::rename(&path, free).map_err(failed("keep the edited layout"))
}

/// End the container that has `folder`, which goes on when LibreLane is stopped.
fn stop_container(folder: &Path) {
    let engine = super::program(Tool::Docker);
    let mut filter = OsString::from("volume=");
    filter.push(folder);
    let mut list = Command::new(&engine);
    list.args(["ps", "--quiet", "--filter"]).arg(filter);
    let listed = lunarschem_toolpaths::launch::without_window(&mut list).output();
    let Ok(listed) = listed else { return };
    for id in String::from_utf8_lossy(&listed.stdout).split_whitespace() {
        let mut kill = Command::new(&engine);
        kill.args(["kill", id]);
        let _ = lunarschem_toolpaths::launch::without_window(&mut kill).output();
    }
}

fn read_text(path: &Path) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_TEXT_FILE)
        .read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The bytes of a file, unpacked when it is packed.
fn unpack(path: &Path) -> Result<Vec<u8>, HdlError> {
    let what = format!("read {}", path.display());
    let file = fs::File::open(path).map_err(failed(&what))?;
    let mut bytes = Vec::new();
    let read = if path.extension().is_some_and(|e| e == "gz") {
        flate2::read::MultiGzDecoder::new(file)
            .take(MAX_TIMING_FILE)
            .read_to_end(&mut bytes)
    } else {
        file.take(MAX_TIMING_FILE).read_to_end(&mut bytes)
    };
    read.map_err(failed(&what))?;
    Ok(bytes)
}

/// The library a PDK's settings choose when nobody else does.
fn default_library(settings: &str) -> Option<String> {
    let after = settings.split("set ::env(STD_CELL_LIBRARY)").nth(1)?;
    let name = after.lines().next()?.trim().trim_matches('"');
    (!name.is_empty() && !name.contains(['$', '['])).then(|| name.to_owned())
}

/// The timing files by corner in a PDK's settings, a Tcl script with entries such as
/// `dict set ::env(CELL_LIBS) *_tt_025C_1v80 "<files>"`. What is not written plainly is left out.
fn timing_files(
    settings: &str,
    request: &LayoutRequest,
    library: &str,
) -> BTreeMap<String, Vec<String>> {
    let mut found = BTreeMap::new();
    for entry in settings.split("dict set ::env(").skip(1) {
        let Some((name, rest)) = entry.split_once(')') else {
            continue;
        };
        if !matches!(name, "CELL_LIBS" | "LIB") {
            continue;
        }
        // The corner is a word, in quotes or not, and the files are in quotes.
        let rest = rest.trim_start();
        let corner = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"'),
            None => rest.split_once(char::is_whitespace),
        };
        let Some((corner, rest)) = corner else {
            continue;
        };
        let files = rest.split('"').nth(1).unwrap_or_default();
        let files: Vec<String> = files
            .replace("$::env(PDK_ROOT)", &request.pdk_root)
            .replace("$::env(PDK)", &request.pdk)
            .replace("$::env(STD_CELL_LIBRARY)", library)
            .split(|c: char| c.is_whitespace() || c == '\\')
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect();
        let plain = |text: &str| !text.is_empty() && !text.contains(['$', '[', ' ']);
        if plain(corner) && !files.is_empty() && files.iter().all(|path| plain(path)) {
            found.insert(corner.to_owned(), files);
        }
    }
    found
}

fn step_folders(run: &Path) -> Vec<(LayoutStep, PathBuf)> {
    let entries = fs::read_dir(run).into_iter().flatten().flatten();
    entries
        .take(1_000)
        .filter_map(|entry| {
            let step = LayoutStep::from_folder(&entry.file_name().to_string_lossy())?;
            Some((step, entry.path()))
        })
        .collect()
}

/// Where the run for `out_dir` is. `None` before its first step.
#[must_use]
pub fn layout_progress(out_dir: &str) -> Option<LayoutStep> {
    let steps = step_folders(&work_dir(out_dir).join("runs").join(RUN));
    steps
        .into_iter()
        .map(|(step, _)| step)
        .max_by_key(|step| step.number)
}

/// The report of the last layout in `out_dir`.
#[must_use]
pub fn read_layout_report(out_dir: &Path) -> Option<LayoutReport> {
    serde_json::from_str(&read_text(&out_dir.join(REPORT)).ok()?).ok()
}

/// Python's JSON with `null` for `NaN` and `Infinity`, which are none. In a text they are a name.
fn without_special_numbers(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    // The parts between quotes take turns; a quote after a `\` is part of the text.
    let mut in_text = false;
    let mut rest = json;
    while !rest.is_empty() {
        let mut escaped = false;
        let end = rest.find(|c: char| {
            let ends = c == '"' && !escaped;
            escaped = in_text && c == '\\' && !escaped;
            ends
        });
        let (part, after) = rest.split_at(end.map_or(rest.len(), |end| end + 1));
        if in_text {
            out.push_str(part);
        } else {
            let part = part
                .replace("-Infinity", "null")
                .replace("Infinity", "null");
            out.push_str(&part.replace("NaN", "null"));
        }
        in_text = !in_text;
        rest = after;
    }
    out
}

#[cfg(test)]
mod tests;
