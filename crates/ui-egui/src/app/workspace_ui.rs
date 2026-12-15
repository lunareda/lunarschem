// SPDX-License-Identifier: GPL-3.0-or-later
//! The window's workspace: the folder opened with File > Open Workspace, the tool paths
//! set in Preferences, which workspaces' tool paths the user trusts, and recent workspaces.
//!
//! Nothing here touches the disk or starts a program. The host opens folders, lists their
//! design files, checks tools and writes settings, then reports back through the methods
//! below.

use std::collections::BTreeMap;

use ferroschem_script::LoadedWorkspace;
use serde::{Deserialize, Serialize};

use crate::app::FerroSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::app::types::{AppView, HomeSection, HostRuntimeKind};

/// How many recent workspaces are kept.
pub const MAX_RECENT_WORKSPACES: usize = 12;
/// How many trusted workspaces are remembered before the list is pruned.
const MAX_TRUSTED_WORKSPACES: usize = 64;

/// One external tool on the Preferences Tools page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolPathRow {
    /// The tool's key, as in a workspace file's `[tools]` table.
    pub key: String,
    pub label: String,
    /// The path in use exists.
    pub found: bool,
    /// The path in use, or empty when none was found.
    pub path: String,
    /// Where the path came from, in words ("found automatically", "workspace file").
    pub source: String,
    pub version: Option<String>,
}

/// The question asked before a workspace's tool paths are used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustPrompt {
    pub root: String,
    pub name: String,
    pub fingerprint: String,
    /// What the workspace would set: tool paths, the PDK folder and startup scripts.
    pub lines: Vec<String>,
}

/// Settings kept with the app's preferences.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspacePrefs {
    /// Most recent first.
    pub recent: Vec<String>,
    /// Open the last workspace again at start.
    pub reopen_last: bool,
    /// Workspace folder to the fingerprint of the tool paths the user trusted there.
    pub trusted: BTreeMap<String, String>,
    /// Tool key to path, from Preferences > Tools.
    pub tool_overrides: BTreeMap<String, String>,
}

/// A setting being edited in the workspace settings view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingDraft {
    pub key: String,
    pub value: String,
    pub local: bool,
}

/// The window's workspace state.
#[derive(Debug, Clone, Default)]
pub struct WorkspaceUi {
    pub prefs: WorkspacePrefs,
    /// The folder opened as the window's workspace.
    pub root: Option<String>,
    /// Its design files, relative to `root`, for the file list.
    pub files: Vec<String>,
    pub trust_prompt: Option<TrustPrompt>,
    /// The filter typed above the file list and the settings view.
    pub filter: String,
    pub(crate) draft: SettingDraft,
    /// Path text being typed on the Tools page, per tool key.
    pub(crate) tool_drafts: BTreeMap<String, String>,
    /// The last search inside the workspace's files.
    pub search: Option<crate::app::workspace_session::WorkspaceSearch>,
    /// The workspace and whether its tools are trusted, given to new empty tabs.
    loaded: Option<(LoadedWorkspace, bool)>,
    /// The tab whose workspace tool paths are in the lookup.
    applied_tab: Option<u64>,
}

impl FerroSchemUi {
    /// The open workspace's name, for the title bar and the Start page.
    #[must_use]
    pub fn workspace_name(&self) -> Option<String> {
        if let Some(ws) = self.session.workspace() {
            return Some(ws.name());
        }
        self.workspace_ui
            .root
            .as_deref()
            .map(|root| crate::app::tabs::file_name_from_path(root).to_owned())
    }

    /// The window title: the workspace's name first when one is open.
    #[must_use]
    pub fn window_title(&self) -> String {
        match self.workspace_name() {
            Some(name) => format!("{name} - FerroSchem"),
            None => "FerroSchem".to_owned(),
        }
    }

    /// File > Open Workspace.
    pub fn request_open_workspace(&mut self) {
        self.platform_requests
            .push(PlatformRequest::OpenWorkspaceDialog);
    }

    /// Open a workspace from the recent list.
    pub fn request_open_recent_workspace(&mut self, root: &str) {
        self.platform_requests.push(PlatformRequest::OpenWorkspace {
            root: root.to_owned(),
        });
    }

    /// The host opened `root` into the active session; `files` are its design files.
    /// Remembers it, asks about its tool paths when needed, and shows its page.
    pub fn workspace_opened(&mut self, root: &str, files: Vec<String>) {
        let root = root.to_owned();
        self.workspace_ui.prefs.recent.retain(|r| r != &root);
        self.workspace_ui.prefs.recent.insert(0, root.clone());
        self.workspace_ui
            .prefs
            .recent
            .truncate(MAX_RECENT_WORKSPACES);
        self.workspace_ui.root = Some(root);
        self.workspace_ui.files = files;
        self.workspace_ui.search = None;
        self.check_workspace_trust();
        if let Some(note) = self.apply_workspace_ai() {
            self.toasts
                .push(crate::components::toast::Severity::Info, note);
        }
        self.view = AppView::Home;
        self.home_section = HomeSection::Workspace;
    }

    /// Forget a recent workspace whose folder is gone.
    pub fn forget_recent_workspace(&mut self, root: &str) {
        self.workspace_ui.prefs.recent.retain(|r| r != root);
    }

    /// Close the window's workspace. Open tabs keep their settings until they are closed.
    pub fn close_window_workspace(&mut self) {
        if let Some((root, state)) = self.workspace_open_files() {
            self.platform_requests
                .push(PlatformRequest::SaveWorkspaceSession { root, state });
        }
        self.workspace_ui.search = None;
        self.session.close_workspace();
        self.workspace_ui.root = None;
        self.workspace_ui.files.clear();
        self.workspace_ui.loaded = None;
        self.workspace_ui.trust_prompt = None;
        self.request_refresh_environment_status();
    }

    /// After a workspace is installed in the active session: use its tool paths at once
    /// when the user trusted these exact ones before, or ask.
    pub fn check_workspace_trust(&mut self) {
        let Some(ws) = self.session.workspace() else {
            return;
        };
        let fingerprint = ws.tools_fingerprint();
        let root = ws.root.clone();
        // The browser starts no programs, so it has nothing to ask about.
        let web = self.env_status.runtime == HostRuntimeKind::WebWasm;
        if web {
            self.session.trust_workspace_tools(false);
            self.workspace_ui.trust_prompt = None;
        } else if fingerprint.is_empty()
            || self.workspace_ui.prefs.trusted.get(&root) == Some(&fingerprint)
        {
            self.session.trust_workspace_tools(true);
            self.workspace_ui.trust_prompt = None;
        } else {
            self.workspace_ui.trust_prompt = Some(TrustPrompt {
                name: ws.name(),
                lines: trust_lines(ws),
                root,
                fingerprint,
            });
        }
        self.remember_window_workspace();
        self.request_refresh_environment_status();
    }

    /// The answer to the trust question.
    pub fn answer_workspace_trust(&mut self, trust: bool) {
        let Some(prompt) = self.workspace_ui.trust_prompt.take() else {
            return;
        };
        let same = self
            .session
            .workspace()
            .is_some_and(|ws| ws.root == prompt.root);
        if trust {
            let prefs = &mut self.workspace_ui.prefs;
            prefs
                .trusted
                .insert(prompt.root.clone(), prompt.fingerprint.clone());
            // Keep the saved list small: past the limit, only recent workspaces stay.
            if prefs.trusted.len() > MAX_TRUSTED_WORKSPACES {
                let recent = prefs.recent.clone();
                prefs
                    .trusted
                    .retain(|root, _| root == &prompt.root || recent.contains(root));
            }
        }
        if same {
            self.session.trust_workspace_tools(trust);
            self.remember_window_workspace();
            if trust {
                // A coding assistant the workspace names waits for this yes.
                let _ = self.apply_workspace_ai();
            }
        }
        self.request_refresh_environment_status();
    }

    /// Set (or with `None`, reset to automatic) the path of the tool named `key`.
    pub fn set_tool_override(&mut self, key: &str, path: Option<String>) {
        let overrides = &mut self.workspace_ui.prefs.tool_overrides;
        match path.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()) {
            Some(path) => {
                overrides.insert(key.to_owned(), path);
            }
            None => {
                overrides.remove(key);
            }
        }
        self.workspace_ui.tool_drafts.remove(key);
        self.request_refresh_environment_status();
    }

    /// Ask the host for a file picker for the tool named `key`.
    pub fn request_browse_tool_path(&mut self, key: &str) {
        self.platform_requests
            .push(PlatformRequest::BrowseToolPath {
                tool: key.to_owned(),
            });
    }

    /// Ask the host to write one setting into the open workspace's file.
    pub fn request_save_workspace_setting(&mut self, key: &str, value: Option<&str>, local: bool) {
        let Some(root) = self.session.workspace().map(|ws| ws.root.clone()) else {
            self.report_error("open a workspace first");
            return;
        };
        self.platform_requests
            .push(PlatformRequest::SaveWorkspaceSetting {
                root,
                key: key.trim().to_owned(),
                value: value.map(str::to_owned),
                local,
            });
    }

    /// Once a frame: put the active tab's workspace tool paths into the lookup when the
    /// active tab changed. A new empty tab takes the window's workspace.
    pub(crate) fn sync_workspace_tab(&mut self) {
        if self.workspace_ui.applied_tab == Some(self.active_tab_id) {
            return;
        }
        self.workspace_ui.applied_tab = Some(self.active_tab_id);
        if let Some((loaded, trusted)) = self.workspace_ui.loaded.clone() {
            // A new empty tab takes the window's workspace; a tab holding an older copy of
            // it (the files changed since) takes the new one.
            let take = match self.session.workspace() {
                None => self.source_path.is_none(),
                Some(ws) => ws.root == loaded.root && *ws != loaded,
            };
            if take {
                self.session.install_workspace(loaded);
                self.session.trust_workspace_tools(trusted);
            }
        }
        self.session.apply_workspace_tools();
    }

    /// Keep the active session's workspace for new tabs, when it is the window's.
    fn remember_window_workspace(&mut self) {
        let Some(ws) = self.session.workspace() else {
            return;
        };
        if self.workspace_ui.root.as_deref() == Some(ws.root.as_str()) {
            let trusted = self.session.workspace_info()["tools_trusted"]
                .as_bool()
                .unwrap_or(false);
            self.workspace_ui.loaded = Some((ws.clone(), trusted));
        }
        self.workspace_ui.applied_tab = Some(self.active_tab_id);
    }
}

/// What a workspace would set, one line each, for the trust question.
fn trust_lines(ws: &LoadedWorkspace) -> Vec<String> {
    let mut lines = Vec::new();
    let mut add = |cfg: &ferroschem_script::ProjectConfig, file: &str| {
        for (key, path) in &cfg.tools {
            lines.push(format!("{key} = {path}  ({file})"));
        }
        if let Some(root) = &cfg.pdk.root {
            lines.push(format!("PDK folder = {root}  ({file})"));
        }
        for script in &cfg.scripts.startup {
            lines.push(format!("startup script {script}  ({file})"));
        }
    };
    if let Some(parent) = &ws.parent {
        add(&parent.shared, "parent workspace");
    }
    add(&ws.shared, "workspace file");
    add(&ws.local, "local file");
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_is_asked_once_per_fingerprint() {
        let mut ui = FerroSchemUi::new();
        let mut vfs = ferroschem_script::MemoryVfs::new("/w");
        vfs.insert_file(
            "/w/ferroschem.toml",
            "[tools]\nngspice = \"/opt/sim/bin/ngspice\"\n",
        );
        let loaded = ferroschem_script::load_workspace("/w", &vfs);
        assert!(loaded.is_ok(), "{loaded:?}");
        let Ok(loaded) = loaded else { return };
        ui.session.install_workspace(loaded.clone());
        ui.workspace_opened("/w", Vec::new());
        let asked = ui.workspace_ui.trust_prompt.clone();
        assert!(asked.is_some_and(|p| p.lines.iter().any(|l| l.contains("ngspice"))));
        ui.answer_workspace_trust(true);
        assert_eq!(ui.session.workspace_info()["tools_trusted"], true);

        // The same tool paths are trusted without asking again.
        ui.session.install_workspace(loaded);
        ui.check_workspace_trust();
        assert!(ui.workspace_ui.trust_prompt.is_none());
        assert_eq!(ui.session.workspace_info()["tools_trusted"], true);
        ferroschem_toolpaths::clear_layer(ferroschem_toolpaths::Layer::Workspace);
    }
}
