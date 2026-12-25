// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Tcl in a sheet or a project file may see of the computer.
//!
//! A sheet runs its `tcleval(...)` as soon as it is drawn, and its author can be anyone. So it reads files
//! only from the project, its libraries and the PDK, and only the variables that say where those are.

use std::path::{Component, Path};

use crate::ScriptError;
use crate::host::ScriptVfs;

/// Folders that start with a dot hold keys and settings of other programs. This one is xschem's own.
const OPEN_DOT_FOLDER: &str = ".xschem";

/// Whether the value of the variable `name` is likely a secret.
#[must_use]
pub fn is_private_env(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let words = [
        "KEY", "TOKEN", "SECRET", "PASS", "CRED", "AUTH", "COOKIE", "SESSION", "DATABASE",
    ];
    words.iter().any(|word| name.contains(word)) || name.split('_').any(|word| word == "PAT")
}

/// Whether a sheet may read the variable `name`: those of the PDK, of xschem and of the simulators, and
/// where the user's own folder is.
fn is_design_env(name: &str) -> bool {
    let known = ["HOME", "USER", "PWD", "TMPDIR", "STD_CELL_LIBRARY"];
    let starts = ["PDK", "XSCHEM", "SPICE", "NGSPICE", "KLAYOUT", "TCL"];
    !is_private_env(name)
        && (known.contains(&name) || starts.iter().any(|start| name.starts_with(start)))
}

/// `inner`, without what the author of a file must not get at.
#[derive(Debug, Clone)]
pub struct ConfinedVfs<V> {
    inner: V,
    /// The folders whose files can be read.
    folders: Vec<String>,
    /// For the start-up file of a project: it can run scripts from elsewhere, and read variables that a
    /// team sets for its projects.
    is_config: bool,
}

impl<V: ScriptVfs> ConfinedVfs<V> {
    /// For the sheets of a design with these folders.
    pub fn for_sheets(inner: V, folders: Vec<String>) -> Self {
        Self {
            inner,
            folders,
            is_config: false,
        }
    }

    /// For the start-up file of a project with these folders.
    pub fn for_config(inner: V, folders: Vec<String>) -> Self {
        Self {
            inner,
            folders,
            is_config: true,
        }
    }

    fn check(&self, path: &str) -> Result<(), ScriptError> {
        let within = |file: &Path, folder: &str| {
            let folder = self.inner.real_path(folder);
            let folder = Path::new(&folder);
            // The root of the disk is no folder of a project.
            let rest = file
                .strip_prefix(folder)
                .ok()
                .filter(|_| folder.parent().is_some());
            rest.is_some_and(|rest| {
                rest.components().all(|part| match part {
                    Component::Normal(name) => {
                        name == OPEN_DOT_FOLDER || !name.to_string_lossy().starts_with('.')
                    }
                    _ => false,
                })
            })
        };
        let file = self.inner.real_path(path);
        if self
            .folders
            .iter()
            .any(|folder| within(Path::new(&file), folder))
        {
            return Ok(());
        }
        Err(ScriptError::Eval(format!(
            "couldn't read file \"{path}\": it is outside of the project, its libraries and the PDK"
        )))
    }
}

impl<V: ScriptVfs> ScriptVfs for ConfinedVfs<V> {
    fn read_to_string(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        if !self.is_config {
            self.check(path)?;
        }
        self.inner.read_to_string(path, max_bytes)
    }

    fn read_data(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        self.check(path)?;
        self.inner.read_data(path, max_bytes)
    }

    /// Only the order of the pins is taken from it.
    fn read_include(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        self.inner.read_include(path, max_bytes)
    }

    fn real_path(&self, path: &str) -> String {
        self.inner.real_path(path)
    }

    fn exists(&self, path: &str) -> bool {
        self.inner.exists(path)
    }

    fn is_dir(&self, path: &str) -> bool {
        self.inner.is_dir(path)
    }

    fn is_file(&self, path: &str) -> bool {
        self.inner.is_file(path)
    }

    fn current_dir(&self) -> String {
        self.inner.current_dir()
    }

    fn env_var(&self, name: &str) -> Option<String> {
        let may = if self.is_config {
            !is_private_env(name)
        } else {
            is_design_env(name)
        };
        self.inner.env_var(name).filter(|_| may)
    }
}
