// SPDX-License-Identifier: GPL-3.0-or-later
//! What a verification run needs from the machine it runs on.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::VerifyError;

/// Default time limit (10 minutes) and the longest one that can be asked for (6 hours).
pub const DEFAULT_TIMEOUT_MS: u64 = 10 * 60 * 1000;
pub const MAX_TIMEOUT_MS: u64 = 6 * 60 * 60 * 1000;

/// Stands for the run's own folder in [`ToolRequest::args`] and [`ToolRequest::env`]; the folder has
/// no name before the run starts.
pub const RUN_DIR: &str = "@RUN_DIR@";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Magic,
    Klayout,
    Netgen,
}

impl Tool {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Magic => "Magic",
            Self::Klayout => "KLayout",
            Self::Netgen => "Netgen",
        }
    }

    /// Program name and the environment variable that overrides it.
    #[must_use]
    pub const fn program(self) -> (&'static str, &'static str) {
        match self {
            Self::Magic => ("magic", "MAGIC_BIN"),
            Self::Klayout => ("klayout", "KLAYOUT_BIN"),
            Self::Netgen => ("netgen", "NETGEN_BIN"),
        }
    }

    /// The same tool in the shared tool lookup.
    #[must_use]
    pub const fn shared(self) -> ferroschem_toolpaths::Tool {
        match self {
            Self::Magic => ferroschem_toolpaths::Tool::Magic,
            Self::Klayout => ferroschem_toolpaths::Tool::Klayout,
            Self::Netgen => ferroschem_toolpaths::Tool::Netgen,
        }
    }
}

/// One run of a tool in an empty folder of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRequest {
    pub tool: Tool,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Files to create in the run's folder: name and contents.
    pub files: Vec<(String, Vec<u8>)>,
    /// Links to create in the run's folder: name and the file or folder it points to. Scripts then use
    /// a plain name whatever characters the real path holds, and large layouts are not copied.
    pub links: Vec<(String, String)>,
    /// Files to read back afterwards. Missing ones are left out of [`ToolOutput::files`].
    pub outputs: Vec<String>,
    pub timeout_ms: u64,
}

impl ToolRequest {
    #[must_use]
    pub const fn new(tool: Tool) -> Self {
        Self {
            tool,
            args: Vec::new(),
            env: BTreeMap::new(),
            files: Vec::new(),
            links: Vec::new(),
            outputs: Vec::new(),
            timeout_ms: DEFAULT_TIMEOUT_MS,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolOutput {
    /// `None` when the program was ended by a signal, as in a crash.
    pub exit_code: Option<i32>,
    /// Standard output and errors, in the middle shortened when very long.
    pub log: String,
    pub files: BTreeMap<String, Vec<u8>>,
    pub duration_ms: u64,
}

/// Stands in a log where its middle was left out.
pub const LOG_CUT: &str = "[... part of the log left out ...]";

impl ToolOutput {
    /// An output file as text.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<String> {
        self.files
            .get(name)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }
}

/// Access to files and layout tools. Desktop and CLI use [`crate::NativeToolHost`].
pub trait ToolHost: Send + Sync + std::fmt::Debug {
    /// Read a file of at most `max` bytes.
    ///
    /// # Errors
    /// [`VerifyError::File`] or [`VerifyError::LimitExceeded`].
    fn read_file(&self, path: &str, max: usize) -> Result<Vec<u8>, VerifyError>;

    /// The absolute form of an existing path, or `None`.
    fn resolve(&self, path: &str) -> Option<String>;

    /// Names in a folder, sorted; empty when there is no such folder.
    fn list_dir(&self, path: &str) -> Vec<String>;

    /// An environment variable, such as `PDK_ROOT`.
    fn var(&self, name: &str) -> Option<String>;

    /// Run a tool to its end.
    ///
    /// # Errors
    /// When the tool is missing, cannot start or runs out of time. A tool that ends with a failure
    /// code is not an error here; the caller judges its report.
    fn run(&self, request: &ToolRequest) -> Result<ToolOutput, VerifyError>;
}
