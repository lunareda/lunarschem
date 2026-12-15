// SPDX-License-Identifier: GPL-3.0-or-later
//! Checking a tool: whether its path exists, and what version it reports.
//!
//! The Preferences Tools page, `ferroschem doctor` and `tools.status` all show the same
//! [`ToolStatus`], so the app and the command line never disagree about a tool.

use std::path::Path;
use std::time::Duration;

use crate::{ResolvedTool, Tool, ToolKind};

/// How long a version check may take before it is given up.
pub const VERSION_TIME_LIMIT: Duration = Duration::from_secs(3);

/// A tool's resolved path, where it came from, whether it exists, and its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolStatus {
    pub resolved: ResolvedTool,
    /// The program file or folder exists.
    pub found: bool,
    /// The first line the program printed for its version option, when asked for.
    pub version: Option<String>,
}

/// Resolve `tool` and check it, asking for its version when `with_version` is set.
#[must_use]
pub fn status(tool: Tool, with_version: bool) -> ToolStatus {
    let resolved = crate::resolve(tool).unwrap_or(ResolvedTool {
        tool,
        path: std::path::PathBuf::new(),
        source: crate::Source::Auto,
    });
    let path = resolved.path.as_path();
    let found = !resolved.path.as_os_str().is_empty()
        && match tool.kind() {
            ToolKind::Program => path.is_file(),
            ToolKind::Folder => path.is_dir(),
        };
    let version = match (with_version && found, tool.version_args()) {
        (true, Some(args)) => probe_version(path, args, VERSION_TIME_LIMIT),
        _ => None,
    };
    ToolStatus {
        resolved,
        found,
        version,
    }
}

/// Run `program args` and return the first line it prints, or `None` when it cannot start,
/// fails, or takes longer than `limit`.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn probe_version(program: &Path, args: &[&str], limit: Duration) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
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
    let mut text = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut text);
    }
    if text.trim().is_empty()
        && let Some(mut err) = child.stderr.take()
    {
        let _ = err.read_to_string(&mut text);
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
