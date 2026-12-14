// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs the layout tools as child processes.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::VerifyError;
use crate::host::{LOG_CUT, MAX_TIMEOUT_MS, RUN_DIR, ToolHost, ToolOutput, ToolRequest};

/// Log text kept from the start and from the end of each stream.
const LOG_HEAD: usize = 4 * 1024 * 1024;
const LOG_TAIL: usize = 4 * 1024 * 1024;
/// Largest output file read back (1 GiB).
const MAX_OUTPUT_BYTES: usize = 1024 * 1024 * 1024;

static RUN_SEQ: AtomicU64 = AtomicU64::new(1);

/// [`ToolHost`] for desktop and command line.
#[derive(Debug, Clone, Default)]
pub struct NativeToolHost {
    /// Set by someone else to end the running tool, as a Stop button does.
    stop: Option<Arc<AtomicBool>>,
}

impl NativeToolHost {
    /// A host whose tools end soon after `stop` is set.
    #[must_use]
    pub const fn stoppable(stop: Arc<AtomicBool>) -> Self {
        Self { stop: Some(stop) }
    }

    fn stopped(&self) -> bool {
        self.stop
            .as_ref()
            .is_some_and(|s| s.load(Ordering::Relaxed))
    }
}

/// Where `tool` would be started from: its `*_BIN` variable, or the first match on `PATH`.
/// `None` when it is not installed, so an app can say so before anyone presses Run.
#[must_use]
pub fn find_tool(tool: crate::Tool) -> Option<String> {
    let (program, variable) = tool.program();
    if let Some(bin) = std::env::var_os(variable).filter(|v| !v.is_empty()) {
        let path = PathBuf::from(&bin);
        // A bare name is looked up on `PATH` like the default.
        if path.components().count() > 1 {
            return path.is_file().then(|| path.to_string_lossy().into_owned());
        }
        return on_path(&bin.to_string_lossy());
    }
    on_path(program)
}

fn on_path(name: &str) -> Option<String> {
    let dirs = std::env::var_os("PATH")?;
    std::env::split_paths(&dirs).find_map(|dir| {
        [name.to_owned(), format!("{name}.exe")]
            .iter()
            .map(|n| dir.join(n))
            .find(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned())
    })
}

impl ToolHost for NativeToolHost {
    fn read_file(&self, path: &str, max: usize) -> Result<Vec<u8>, VerifyError> {
        read_bounded(Path::new(path), max).map_err(|e| match e {
            ReadError::TooBig => {
                VerifyError::LimitExceeded(format!("`{path}` is larger than {max} bytes"))
            }
            ReadError::Io(e) => VerifyError::File {
                path: path.to_owned(),
                reason: e.to_string(),
            },
        })
    }

    fn resolve(&self, path: &str) -> Option<String> {
        fs::canonicalize(path)
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
    }

    fn list_dir(&self, path: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(path)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok().filter(|v| !v.trim().is_empty())
    }

    fn run(&self, request: &ToolRequest) -> Result<ToolOutput, VerifyError> {
        let dir = RunDir::create()?;
        let place = |text: &str| text.replace(RUN_DIR, &dir.path().to_string_lossy());
        for (name, data) in &request.files {
            let path = dir.inside(name)?;
            fs::write(&path, data).map_err(|e| failed("write", name, &e))?;
        }
        for (name, target) in &request.links {
            let path = dir.inside(name)?;
            link(Path::new(target), &path).map_err(|e| failed("link", name, &e))?;
        }

        let (program, variable) = request.tool.program();
        let binary = std::env::var_os(variable)
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| OsString::from(program));
        let mut cmd = Command::new(&binary);
        cmd.args(request.args.iter().map(|a| place(a)))
            .current_dir(dir.path())
            // Personal start-up files would make results differ from one machine to the next.
            .env("HOME", dir.path())
            .env("KLAYOUT_HOME", dir.path())
            .envs(request.env.iter().map(|(k, v)| (k, place(v))))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        own_group(&mut cmd);

        let started = Instant::now();
        let mut child = cmd.spawn().map_err(|e| {
            let name = binary.to_string_lossy();
            if e.kind() == ErrorKind::NotFound {
                VerifyError::ToolMissing(format!(
                    "{} was not found: no program `{name}` (set {variable} to its path)",
                    request.tool.label()
                ))
            } else {
                VerifyError::Failed(format!("cannot start `{name}`: {e}"))
            }
        })?;
        // Both pipes are read all the time: a tool that fills an unread pipe stops and waits forever.
        let out = child.stdout.take().map(|p| thread::spawn(|| read_log(p)));
        let err = child.stderr.take().map(|p| thread::spawn(|| read_log(p)));
        let limit = Duration::from_millis(request.timeout_ms.clamp(1000, MAX_TIMEOUT_MS));
        let status = loop {
            if self.stopped() {
                stop(&mut child);
                return Err(VerifyError::Stopped(request.tool.label().to_owned()));
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() < limit => thread::sleep(Duration::from_millis(15)),
                other => {
                    stop(&mut child);
                    return Err(match other {
                        Err(e) => VerifyError::Failed(format!("lost contact with the tool: {e}")),
                        _ => VerifyError::Timeout {
                            tool: request.tool.label().to_owned(),
                            seconds: limit.as_secs(),
                        },
                    });
                }
            }
        };
        let mut log = join(out);
        let errors = join(err);
        if !errors.trim().is_empty() {
            if !log.is_empty() && !log.ends_with('\n') {
                log.push('\n');
            }
            log.push_str(&errors);
        }

        let mut files = std::collections::BTreeMap::new();
        for name in &request.outputs {
            match read_bounded(&dir.inside(name)?, MAX_OUTPUT_BYTES) {
                Ok(data) => {
                    files.insert(name.clone(), data);
                }
                Err(ReadError::Io(e)) if e.kind() == ErrorKind::NotFound => {}
                Err(ReadError::Io(e)) => return Err(failed("read", name, &e)),
                Err(ReadError::TooBig) => {
                    return Err(VerifyError::LimitExceeded(format!(
                        "output `{name}` is larger than {MAX_OUTPUT_BYTES} bytes"
                    )));
                }
            }
        }
        Ok(ToolOutput {
            exit_code: status.code(),
            log,
            files,
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        })
    }
}

fn failed(what: &str, name: &str, e: &std::io::Error) -> VerifyError {
    VerifyError::Failed(format!("cannot {what} `{name}` for the run: {e}"))
}

enum ReadError {
    TooBig,
    Io(std::io::Error),
}

fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>, ReadError> {
    let file = File::open(path).map_err(ReadError::Io)?;
    let mut data = Vec::new();
    let limit = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
    file.take(limit)
        .read_to_end(&mut data)
        .map_err(ReadError::Io)?;
    if data.len() > max {
        return Err(ReadError::TooBig);
    }
    Ok(data)
}

/// Read a stream to its end, keeping only its first and last part.
fn read_log(mut pipe: impl Read) -> String {
    let mut head = Vec::new();
    let mut tail: Vec<u8> = Vec::new();
    let mut dropped = false;
    let mut buf = [0u8; 16 * 1024];
    while let Ok(n) = pipe.read(&mut buf) {
        if n == 0 {
            break;
        }
        let mut chunk = buf.get(..n).unwrap_or(&[]);
        let room = LOG_HEAD.saturating_sub(head.len()).min(chunk.len());
        head.extend_from_slice(chunk.get(..room).unwrap_or(&[]));
        chunk = chunk.get(room..).unwrap_or(&[]);
        tail.extend_from_slice(chunk);
        if tail.len() > LOG_TAIL * 2 {
            tail.drain(..tail.len() - LOG_TAIL);
            dropped = true;
        }
    }
    let mut text = String::from_utf8_lossy(&head).into_owned();
    if dropped {
        text.push_str(&format!("\n{LOG_CUT}\n"));
    }
    text.push_str(&String::from_utf8_lossy(&tail));
    text
}

fn join(handle: Option<thread::JoinHandle<String>>) -> String {
    handle.and_then(|h| h.join().ok()).unwrap_or_default()
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(windows)]
fn link(target: &Path, at: &Path) -> std::io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, at)
    } else {
        std::os::windows::fs::symlink_file(target, at)
    }
}

/// Magic and Netgen are shell scripts that start the real program. With a process group of their
/// own, both can be stopped together.
#[cfg(unix)]
fn own_group(cmd: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    cmd.process_group(0);
}

#[cfg(not(unix))]
fn own_group(_cmd: &mut Command) {}

fn stop(child: &mut Child) {
    #[cfg(unix)]
    {
        // The child leads its group, so its id is the group's; `-id` addresses the whole group.
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// A folder for one run, removed when the value is dropped, also after an error.
struct RunDir(PathBuf);

impl RunDir {
    fn create() -> Result<Self, VerifyError> {
        let base = std::env::temp_dir();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        for _ in 0..100 {
            let n = RUN_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!(
                "ferroschem-verify-{}-{nanos}-{n}",
                std::process::id()
            ));
            // `create_dir` fails when the name is taken, so nobody can prepare the folder for us.
            match fs::create_dir(&dir) {
                // macOS reaches its temporary folder through a link; tools print the real path.
                Ok(()) => return Ok(Self(fs::canonicalize(&dir).unwrap_or(dir))),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(failed("create", &dir.to_string_lossy(), &e)),
            }
        }
        Err(VerifyError::Failed(
            "cannot create a folder for the run".to_owned(),
        ))
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// A path inside the folder. Names come from our own code, but a cell name can be part of one.
    fn inside(&self, name: &str) -> Result<PathBuf, VerifyError> {
        let rel = Path::new(name);
        let plain = rel.components().all(|c| matches!(c, Component::Normal(_)));
        if !plain || name.is_empty() {
            return Err(VerifyError::Invalid(format!("unsafe file name `{name}`")));
        }
        Ok(self.0.join(rel))
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        // Links are removed as links; what they point to stays.
        let _ = fs::remove_dir_all(&self.0);
    }
}
