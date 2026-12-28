// SPDX-License-Identifier: GPL-3.0-or-later
//! Run one simulator step: an argument list (never a shell), a time limit shared by the whole
//! run, a cancel flag, capped output, and a watch on the waveform file's size.

use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use lunarschem_toolpaths::group::Group;

use crate::{HdlError, TIME_LIMIT, missing};

/// How often a running step is checked for its deadline, a cancel and the waveform size.
const POLL: Duration = Duration::from_millis(25);
/// The waveform size is read every this many polls.
const DUMP_CHECK_EVERY: u32 = 4;

/// The limits a run's steps share.
pub(crate) struct Limits<'a> {
    pub deadline: Instant,
    pub timeout_ms: u64,
    pub cancel: &'a AtomicBool,
    /// Stop when a `.vcd` or `.fst` file in the step's folder passes this many bytes.
    pub dump_cap: Option<u64>,
    /// Extra environment variables for every step.
    pub env: Vec<(OsString, OsString)>,
}

/// How a step ended.
pub(crate) struct StepResult {
    pub code: Option<i32>,
    /// Why the step was stopped, when it was.
    pub stop: Option<String>,
}

/// Run `program` with `args` in `cwd`, appending its output to `log` (at most `log_cap`
/// bytes in all). A program that cannot be found is an error naming `tool`.
pub(crate) fn run_step(
    tool: &str,
    program: &Path,
    args: &[OsString],
    cwd: &Path,
    limits: &Limits<'_>,
    log: &mut String,
    log_cap: usize,
) -> Result<StepResult, HdlError> {
    if limits.cancel.load(Ordering::Relaxed) {
        return Ok(StepResult {
            code: None,
            stop: Some("cancelled".into()),
        });
    }
    append_capped(log, &command_line(program, args), log_cap);
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .envs(limits.env.iter().map(|(k, v)| (k, v)));
    lunarschem_toolpaths::launch::prepare(&mut command);
    // A stop also ends the compilers a build step starts.
    Group::prepare(&mut command);
    let mut child = command.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            HdlError::Run(format!(
                "{tool}{}{}`); install it or set its path in Preferences > Tools",
                missing::NOT_FOUND,
                program.display()
            ))
        } else {
            HdlError::Run(format!("cannot start `{}`: {e}", program.display()))
        }
    })?;
    let group = Group::of(&child);
    let cap = log_cap.saturating_sub(log.len()) / 2;
    let out = child
        .stdout
        .take()
        .map(|p| thread::spawn(move || read_capped(p, cap)));
    let err = child
        .stderr
        .take()
        .map(|p| thread::spawn(move || read_capped(p, cap)));

    let mut stop = None;
    let mut polls = 0u32;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) => {}
            Err(e) => {
                stop = Some(format!("lost track of the program: {e}"));
                group.stop(&mut child);
                break None;
            }
        }
        polls = polls.wrapping_add(1);
        if Instant::now() >= limits.deadline {
            stop = Some(format!(
                "{TIME_LIMIT} of {} s",
                limits.timeout_ms as f64 / 1000.0
            ));
        } else if limits.cancel.load(Ordering::Relaxed) {
            stop = Some("cancelled".into());
        } else if polls.is_multiple_of(DUMP_CHECK_EVERY)
            && let Some(cap) = limits.dump_cap
            && let Some((name, size)) = largest_dump(cwd)
            && size > cap
        {
            stop = Some(format!(
                "stopped when the waveform {name} passed {} MB",
                cap / (1024 * 1024)
            ));
        }
        if stop.is_some() {
            group.stop(&mut child);
            break None;
        }
        thread::sleep(POLL);
    };
    for handle in [out, err].into_iter().flatten() {
        let text = handle.join().unwrap_or_default();
        append_capped(log, &text, log_cap);
    }
    if let Some(reason) = &stop {
        append_capped(log, &format!("LunarSchem: {reason}\n"), log_cap);
    }
    Ok(StepResult { code, stop })
}

fn command_line(program: &Path, args: &[OsString]) -> String {
    let mut line = format!("$ {}", program.display());
    for arg in args {
        line.push(' ');
        line.push_str(&arg.to_string_lossy());
    }
    line.push('\n');
    line
}

/// The largest `.vcd` or `.fst` file directly in `dir`, with its size.
pub(crate) fn largest_dump(dir: &Path) -> Option<(String, u64)> {
    dump_files(dir)
        .into_iter()
        .filter_map(|path| {
            let size = fs::metadata(&path).ok()?.len();
            Some((path.file_name()?.to_string_lossy().into_owned(), size))
        })
        .max_by_key(|(_, size)| *size)
}

/// The `.vcd` and `.fst` files directly in `dir`, newest first.
pub(crate) fn dump_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(PathBuf, Option<std::time::SystemTime>)> = entries
        .flatten()
        .take(10_000)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("vcd") || e.eq_ignore_ascii_case("fst"))
        })
        .map(|p| {
            let modified = fs::metadata(&p).and_then(|m| m.modified()).ok();
            (p, modified)
        })
        .collect();
    found.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    found.into_iter().map(|(p, _)| p).collect()
}

fn read_capped<R: Read>(mut reader: R, cap: usize) -> String {
    let mut kept = Vec::new();
    let mut buf = [0u8; 8192];
    let mut cut = false;
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let room = cap.saturating_sub(kept.len());
                let take = n.min(room);
                kept.extend_from_slice(buf.get(..take).unwrap_or_default());
                cut |= take < n;
            }
        }
    }
    let mut text = String::from_utf8_lossy(&kept).into_owned();
    if cut {
        text.push_str("\n... [output cut]\n");
    }
    text
}

pub(crate) fn append_capped(log: &mut String, text: &str, cap: usize) {
    let room = cap.saturating_sub(log.len());
    if room == 0 {
        return;
    }
    let mut end = text.len().min(room);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    log.push_str(text.get(..end).unwrap_or_default());
    if !log.ends_with('\n') {
        log.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On Windows a stopped build left its compilers running, and the run waited for them to end.
    #[test]
    fn a_stopped_step_does_not_wait_for_what_it_started() -> Result<(), HdlError> {
        let (shell, args) = if cfg!(windows) {
            let helper = "start /b ping -n 20 127.0.0.1 & ping -n 20 127.0.0.1";
            ("cmd", ["/D", "/C", helper])
        } else {
            ("sh", ["-e", "-c", "sleep 20 & sleep 20"])
        };
        let started = Instant::now();
        let cancel = AtomicBool::new(false);
        let limits = Limits {
            deadline: started + Duration::from_secs(1),
            timeout_ms: 1000,
            cancel: &cancel,
            dump_cap: None,
            env: Vec::new(),
        };
        let args = args.map(OsString::from);
        let mut log = String::new();
        let dir = std::env::temp_dir();
        let step = run_step(
            "shell",
            Path::new(shell),
            &args,
            &dir,
            &limits,
            &mut log,
            10_000,
        )?;
        assert!(
            step.stop.is_some() && started.elapsed() < Duration::from_secs(10),
            "{log}"
        );
        Ok(())
    }
}
