// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout tools on this computer, found like every other outside program: through the paths in
//! Preferences and the workspace, then the environment and the usual places.

use std::path::PathBuf;
use std::sync::Arc;

use ferrolayout_verify::{NativeToolHost, Tool, ToolLookup};

#[derive(Debug)]
struct SharedPaths;

const fn shared(tool: Tool) -> ferroschem_toolpaths::Tool {
    match tool {
        Tool::Magic => ferroschem_toolpaths::Tool::Magic,
        Tool::Klayout => ferroschem_toolpaths::Tool::Klayout,
        Tool::Netgen => ferroschem_toolpaths::Tool::Netgen,
    }
}

impl ToolLookup for SharedPaths {
    fn program(&self, tool: Tool) -> Option<PathBuf> {
        ferroschem_toolpaths::resolve(shared(tool)).map(|r| r.path)
    }

    fn var(&self, name: &str) -> Option<String> {
        // The same PDK folder that the symbol libraries come from.
        if name == ferroschem_toolpaths::Tool::PdkRoot.env_var() {
            let found = ferroschem_toolpaths::resolve(ferroschem_toolpaths::Tool::PdkRoot)?;
            return Some(found.path.to_string_lossy().into_owned());
        }
        std::env::var(name).ok()
    }
}

/// Runs Magic, KLayout and Netgen on this computer.
#[must_use]
pub fn native_tool_host() -> NativeToolHost {
    NativeToolHost::new(Arc::new(SharedPaths))
}

/// Where `tool` would be started from. `None` when it is not installed, so an app can say so before
/// anyone presses Run.
#[must_use]
pub fn find_layout_tool(tool: Tool) -> Option<String> {
    let path = SharedPaths.program(tool)?;
    path.is_file().then(|| path.to_string_lossy().into_owned())
}
