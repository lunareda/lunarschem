// SPDX-License-Identifier: GPL-3.0-or-later
//! Checking a tool: whether its path exists, and what version it reports.
//!
//! The Preferences Tools page, `ferroschem doctor` and `tools.status` all show the same
//! [`ToolStatus`], so the app and the command line never disagree about a tool.

use std::path::Path;
use std::time::Duration;

use crate::{ResolvedTool, Source, Tool, ToolKind};

/// How long a version check may take before it is given up.
pub const VERSION_TIME_LIMIT: Duration = Duration::from_secs(3);

/// A tool's resolved path, where it came from, whether it exists, and its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolStatus {
    pub tool: Tool,
    /// What the tool resolved to; `None` when nothing names it and it was not found.
    pub resolved: Option<ResolvedTool>,
    /// The program file or folder exists.
    pub found: bool,
    /// The first line the program printed for its version option, when asked for.
    pub version: Option<String>,
}

impl ToolStatus {
    /// The path in use, empty when there is none.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.resolved
            .as_ref()
            .map_or(Path::new(""), |r| r.path.as_path())
    }

    /// Where the path came from; `None` when there is no path, so a missing tool never
    /// claims to have been "found automatically".
    #[must_use]
    pub fn source(&self) -> Option<Source> {
        self.resolved.as_ref().map(|r| r.source)
    }
}

/// Resolve `tool` and check it, asking for its version when `with_version` is set.
#[must_use]
pub fn status(tool: Tool, with_version: bool) -> ToolStatus {
    let resolved = crate::resolve(tool);
    let found = resolved.as_ref().is_some_and(|r| {
        !r.path.as_os_str().is_empty()
            && match tool.kind() {
                ToolKind::Program => r.path.is_file(),
                ToolKind::Folder => r.path.is_dir(),
            }
    });
    let version = match (&resolved, with_version && found, tool.version_args()) {
        (Some(r), true, Some(args)) => probe_version(&r.path, args, VERSION_TIME_LIMIT),
        _ => None,
    };
    ToolStatus {
        tool,
        resolved,
        found,
        version,
    }
}

/// The most read of what a program says about itself.
#[cfg(not(target_arch = "wasm32"))]
const MAX_VERSION_BYTES: u64 = 64 * 1024;

/// Run `program args` and return the first line it prints, or `None` when it cannot start,
/// fails, or takes longer than `limit`.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn probe_version(program: &Path, args: &[&str], limit: Duration) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let mut child = crate::launch::prepare(&mut Command::new(program))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    // Read while it runs: a program waits when nobody takes what it writes.
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.by_ref().take(MAX_VERSION_BYTES).read_to_end(&mut text);
                let _ = tx.send(String::from_utf8_lossy(&text).into_owned());
                let _ = std::io::copy(&mut pipe, &mut std::io::sink());
            }
        });
        rx
    };
    let out = read(child.stdout.take().map(|pipe| Box::new(pipe) as _));
    let err = read(child.stderr.take().map(|pipe| Box::new(pipe) as _));
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    // Something that the program started can hold a pipe open after its end.
    let rest = Duration::from_secs(1);
    let text = out.recv_timeout(rest).unwrap_or_default();
    if text.trim().is_empty() {
        return first_version_line(&err.recv_timeout(rest).unwrap_or_default());
    }
    first_version_line(&text)
}

/// No programs run in the browser.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn probe_version(_program: &Path, _args: &[&str], _limit: Duration) -> Option<String> {
    None
}

/// The first line that names a version, trimmed and kept short.
#[must_use]
pub fn first_version_line(text: &str) -> Option<String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.clone().next()?;
    let pick = lines
        .find(|l| {
            l.to_ascii_lowercase().contains("version") || l.chars().any(|c| c.is_ascii_digit())
        })
        .unwrap_or(first);
    Some(pick.chars().take(120).collect())
}
