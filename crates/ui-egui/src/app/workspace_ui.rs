// SPDX-License-Identifier: GPL-3.0-or-later
//! The window's workspace: the folder opened with File > Open Workspace, the tool paths
//! set in Preferences, which workspaces' tool paths the user trusts, and recent workspaces.
//!
//! Nothing here touches the disk or starts a program. The host opens folders, lists their
//! design files, checks tools and writes settings, then reports back through the methods
//! below.

use std::collections::BTreeMap;
use std::path::Path;

use lunarschem_script::LoadedWorkspace;
use serde::{Deserialize, Serialize};

use crate::app::LunarSchemUi;
use crate::app::file_tabs::FileTabKind;
use crate::app::tabs::{PlatformRequest, TabSlot, file_name_from_path};
use crate::app::types::{AppView, HomeSection, HostRuntimeKind};
use crate::components::panel::PanelId;
use crate::workspace::NewFileKind;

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
    /// Where the path came from, in words ("found automatically", "workspace file"); `None`
    /// when no path is in use.
    pub source: Option<String>,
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
    /// Extra folders attached to each primary workspace root in the Explorer tree.
    pub extra_folders_by_root: BTreeMap<String, Vec<String>>,
}

/// An additional folder attached alongside the primary workspace in the Explorer tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceFolderEntry {
    pub root: String,
    pub name: String,
    pub files: Vec<String>,
    pub dirs: Vec<String>,
}

/// In-app modal dialog for workspace/file/folder creation, renaming, and deletion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceDialogState {
    NewWorkspace {
        /// The folder the workspace goes in.
        parent_dir: String,
        /// A new subfolder of `parent_dir` to create; empty uses `parent_dir` itself.
        name: String,
        kind: lunarschem_script::starter::WorkspaceKind,
        format_yaml: bool,
        pdk: String,
        use_designs_dir: bool,
        init_git: bool,
        /// Why the last attempt to create it failed, shown in the dialog.
        error: Option<String>,
    },
    NewFile {
        root: String,
        dir: String,
        name: String,
        kind: NewFileKind,
    },
    NewFolder {
        root: String,
        dir: String,
        name: String,
    },
    Rename {
        root: String,
        old_rel: String,
        new_name: String,
    },
    Move {
        root: String,
        old_rel: String,
        is_dir: bool,
        target_dir: String,
    },
    Delete {
        root: String,
        rel: String,
        is_dir: bool,
    },
    /// Whether to delete a design that is kept in the browser.
    DeleteStored { id: String, name: String },
    /// Where to save tab `tab_id` in the workspace, for a host with no file dialog of its own. Without a
    /// `root` it is the browser's storage, which has no folders.
    SaveAs {
        root: String,
        tab_id: u64,
        /// Close the tab once it is saved.
        close: bool,
        dir: String,
        name: String,
    },
}

/// State of the `Cmd/Ctrl+P` Quick Open file switcher overlay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuickOpenState {
    pub open: bool,
    pub query: String,
    pub focus_pending: bool,
    pub selected: Option<usize>,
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
    /// Its files, relative to `root`, for the file tree.
    pub files: Vec<String>,
    /// Its subdirectories (including empty ones), relative to `root`.
    pub dirs: Vec<String>,
    /// Counts up each time a folder of the workspace is listed again.
    pub files_revision: u64,
    /// Additional folders attached to this window's explorer (multi-root).
    pub extra_folders: Vec<WorkspaceFolderEntry>,
    pub trust_prompt: Option<TrustPrompt>,
    /// The filter typed above the file list and the settings view.
    pub filter: String,
    pub search_focus_pending: bool,
    pub(crate) draft: SettingDraft,
    /// Structured settings drafts: library search path input & PDK name/corner.
    pub(crate) lib_path_draft: String,
    /// Path text being typed on the Tools page, per tool key.
    pub(crate) tool_drafts: BTreeMap<String, String>,
    /// The last search inside the workspace's files.
    pub search: Option<crate::app::workspace_session::WorkspaceSearch>,
    /// Modal dialog currently open for workspace/file/folder actions.
    pub dialog: Option<WorkspaceDialogState>,
    /// Quick Open (`Cmd/Ctrl+P`) overlay state.
    pub quick_open: QuickOpenState,
    /// Summary of the last workspace check/clean/lock action.
    pub last_status_note: Option<String>,
    /// The workspace and whether its tools are trusted, given to new tabs.
    pub(crate) loaded: Option<(LoadedWorkspace, bool)>,
    /// The tab whose workspace tool paths are in the lookup.
    applied_tab: Option<u64>,
}

impl WorkspaceUi {
    /// Directory list (relative to `root`) for either the primary root or an extra folder.
    pub(crate) fn dirs_for_root(&self, root: &str) -> &[String] {
        if self.root.as_deref() == Some(root) {
            return &self.dirs;
        }
        self.extra_folders
            .iter()
            .find(|f| f.root == root)
            .map_or(&[], |f| f.dirs.as_slice())
    }
}

impl LunarSchemUi {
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
            Some(name) => format!("{name} - LunarSchem"),
            None => "LunarSchem".to_owned(),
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

    /// The host opened `root` into the active session; `files` are its files.
    /// Remembers it, asks about its tool paths when needed, and shows its page or panel.
    pub fn workspace_opened(&mut self, root: &str, files: Vec<String>) {
        self.workspace_opened_with_dirs(root, files, Vec::new());
    }

    /// The host opened `root` into the active session with both `files` and `dirs`.
    pub fn workspace_opened_with_dirs(
        &mut self,
        root: &str,
        files: Vec<String>,
        dirs: Vec<String>,
    ) {
        let root = root.to_owned();
        self.workspace_ui.prefs.recent.retain(|r| r != &root);
        self.workspace_ui.prefs.recent.insert(0, root.clone());
        self.workspace_ui
            .prefs
            .recent
            .truncate(MAX_RECENT_WORKSPACES);
        if let Some(prev) = self.workspace_ui.root.clone()
            && prev != root
        {
            self.prune_closed_workspace_sources(&prev);
        }
        for file in &mut self.digital.files {
            let path = file.disk_path.as_deref();
            let outside = path.is_some_and(|p| Path::new(p).strip_prefix(&root).is_err());
            file.elsewhere = outside && (file.in_project || file.elsewhere);
        }
        self.workspace_ui.root = Some(root);
        self.workspace_ui.files = files;
        self.workspace_ui.dirs = dirs;
        self.workspace_ui.extra_folders.clear();
        self.workspace_ui.search = None;
        self.workspace_ui.last_status_note = None;
        self.load_sources_of_open_tabs();
        self.check_workspace_trust();
        if let Some(note) = self.apply_workspace_ai() {
            self.toasts
                .push(crate::components::toast::Severity::Info, note);
        }
        if self.view == AppView::Home {
            self.home_section = HomeSection::Workspace;
        } else {
            self.open_panel(PanelId::Workspace);
        }
    }

    /// Update the file/folder listing for `root` (either the primary workspace or an attached
    /// folder) without changing the active view or Home section.
    pub fn refresh_workspace_files(&mut self, root: &str, files: Vec<String>, dirs: Vec<String>) {
        self.prune_missing_workspace_sources(root, &files);
        self.workspace_ui.files_revision = self.workspace_ui.files_revision.wrapping_add(1);
        if self.workspace_ui.root.as_deref() == Some(root) {
            self.workspace_ui.files = files;
            self.workspace_ui.dirs = dirs;
            return;
        }
        if let Some(extra) = self
            .workspace_ui
            .extra_folders
            .iter_mut()
            .find(|e| e.root == root)
        {
            extra.files = files;
            extra.dirs = dirs;
        }
    }

    /// Remove deleted files (or files under a deleted directory) from in-memory digital sources
    /// and close any clean source tabs pointing at them. Dirty tabs are kept so unsaved edits
    /// are never lost.
    pub fn remove_deleted_workspace_paths(&mut self, deleted_prefix: &str) {
        let matches_deleted =
            |disk_path: &str| Path::new(disk_path).strip_prefix(deleted_prefix).is_ok();
        let mut to_remove = Vec::new();
        for file in &mut self.digital.files {
            if file.disk_path.as_deref().is_some_and(matches_deleted) {
                if file.is_dirty() {
                    file.in_project = false;
                } else {
                    to_remove.push(file.id);
                }
            }
        }
        self.drop_digital_sources(&to_remove);
    }

    /// Drop clean in-memory HDL sources under `root` that disappeared from disk (for example,
    /// deleted in the Workspace panel or externally via Finder/terminal).
    fn prune_missing_workspace_sources(&mut self, root: &str, present_rel_files: &[String]) {
        let host = self.layout_tool_host.0.clone();
        let on_disk = |path: &str| host.as_ref().is_some_and(|h| h.stamp(path).is_some());
        let mut to_remove = Vec::new();
        for file in &mut self.digital.files {
            let Some(disk_path) = file.disk_path.as_deref() else {
                continue;
            };
            let Ok(rel) = Path::new(disk_path).strip_prefix(root) else {
                continue;
            };
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if rel_str.is_empty()
                || rel_str
                    .split('/')
                    .any(|part| lunarschem_script::folder::SKIPPED_DIRS.contains(&part))
            {
                continue;
            }
            if crate::workspace::WorkspaceFileKind::classify(&rel_str)
                != crate::workspace::WorkspaceFileKind::Hdl
            {
                continue;
            }
            // The listing stops in very deep and very large folders.
            if present_rel_files.iter().any(|p| p == &rel_str) || on_disk(disk_path) {
                continue;
            }
            if file.is_dirty() {
                file.in_project = false;
            } else {
                to_remove.push(file.id);
            }
        }
        if !to_remove.is_empty() {
            // They may come back, as when another branch is checked out.
            self.digital.project = None;
        }
        self.drop_digital_sources(&to_remove);
    }

    /// Drop clean background `in_project` digital sources from a workspace that was just closed
    /// or replaced, while keeping explicitly open tabs intact, and what their last run said.
    fn prune_closed_workspace_sources(&mut self, root: &str) {
        self.digital.forget_reports();
        let mut to_remove = Vec::new();
        for file in &self.digital.files {
            if !file.in_project || file.is_dirty() {
                continue;
            }
            let Some(disk_path) = file.disk_path.as_deref() else {
                continue;
            };
            if Path::new(disk_path).strip_prefix(root).is_err() {
                continue;
            }
            let has_tab = self
                .file_tabs
                .iter()
                .any(|tab| tab.source() == Some(file.id));
            if !has_tab {
                to_remove.push(file.id);
            }
        }
        self.drop_digital_sources(&to_remove);
        // Opened again, its sources are read again.
        self.digital.project = None;
    }

    /// A workspace that is opened again finds the source tabs that stayed open when it was closed:
    /// read the other sources that they need.
    fn load_sources_of_open_tabs(&mut self) {
        let Some(root) = self.workspace_ui.root.as_deref() else {
            return;
        };
        let inside = |file: &crate::digital::state::DigitalFile| {
            let path = file.disk_path.as_deref();
            path.is_some_and(|path| Path::new(path).strip_prefix(root).is_ok())
        };
        let mut open = self.file_tabs.iter().filter_map(|tab| tab.source());
        if open.any(|id| self.digital.file_by_id(id).is_some_and(inside)) {
            self.load_project_beside();
        }
    }

    fn drop_digital_sources(&mut self, ids: &[u64]) {
        if ids.is_empty() {
            return;
        }
        for &id in ids {
            let tab_id = self
                .file_tabs
                .iter()
                .find(|tab| tab.source() == Some(id))
                .map(crate::app::file_tabs::FileTab::id);
            if let Some(tab_id) = tab_id {
                self.close_file_tab(tab_id);
            }
            self.digital.remove_file(id);
        }
        self.digital.modules_key = None;
        self.refresh_hdl_modules();
    }

    /// Attach an additional workspace/project folder into the multi-root explorer.
    pub fn attach_workspace_folder(&mut self, root: String, files: Vec<String>, dirs: Vec<String>) {
        if self.workspace_ui.root.as_deref() == Some(root.as_str()) {
            self.refresh_workspace_files(&root, files, dirs);
            return;
        }
        let name = file_name_from_path(&root).to_owned();
        if let Some(existing) = self
            .workspace_ui
            .extra_folders
            .iter_mut()
            .find(|e| e.root == root)
        {
            existing.name = name;
            existing.files = files;
            existing.dirs = dirs;
        } else {
            self.workspace_ui.extra_folders.push(WorkspaceFolderEntry {
                root: root.clone(),
                name,
                files,
                dirs,
            });
        }
        if let Some(primary) = self.workspace_ui.root.clone() {
            let list = self
                .workspace_ui
                .prefs
                .extra_folders_by_root
                .entry(primary)
                .or_default();
            if !list.contains(&root) {
                list.push(root);
            }
        }
        if self.view == AppView::Workspace {
            self.open_panel(PanelId::Workspace);
        }
    }

    /// Remove an attached extra folder from the multi-root explorer.
    pub fn detach_workspace_folder(&mut self, root: &str) {
        self.workspace_ui.extra_folders.retain(|e| e.root != root);
        if let Some(primary) = self.workspace_ui.root.as_deref()
            && let Some(list) = self
                .workspace_ui
                .prefs
                .extra_folders_by_root
                .get_mut(primary)
        {
            list.retain(|r| r != root);
            if list.is_empty() {
                self.workspace_ui
                    .prefs
                    .extra_folders_by_root
                    .remove(primary);
            }
        }
    }

    /// Attached folder roots persisted for the currently open primary workspace.
    #[must_use]
    pub fn saved_extra_folders(&self) -> Vec<String> {
        self.workspace_ui
            .root
            .as_deref()
            .and_then(|root| self.workspace_ui.prefs.extra_folders_by_root.get(root))
            .cloned()
            .unwrap_or_default()
    }

    /// All files across the primary workspace and attached folders: `(root_name, root_path, rel_path)`.
    #[must_use]
    pub fn all_workspace_files(&self) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        if let Some(root) = &self.workspace_ui.root {
            let name = self
                .workspace_name()
                .unwrap_or_else(|| file_name_from_path(root).to_owned());
            for rel in &self.workspace_ui.files {
                out.push((name.clone(), root.clone(), rel.clone()));
            }
        }
        for extra in &self.workspace_ui.extra_folders {
            for rel in &extra.files {
                out.push((extra.name.clone(), extra.root.clone(), rel.clone()));
            }
        }
        out
    }

    /// Open or close the `Cmd/Ctrl+P` Quick Open overlay.
    pub fn toggle_quick_open(&mut self) {
        let next = !self.workspace_ui.quick_open.open;
        self.workspace_ui.quick_open.open = next;
        if next {
            self.workspace_ui.quick_open.query.clear();
            self.workspace_ui.quick_open.selected = Some(0);
            self.workspace_ui.quick_open.focus_pending = true;
        }
    }

    /// Open the Workspace Explorer panel (if in workspace view) and focus its search/filter box.
    pub fn open_workspace_search(&mut self) {
        self.view = AppView::Workspace;
        self.open_panel(PanelId::Workspace);
        self.workspace_ui.search_focus_pending = true;
    }

    /// Prompt for a folder to attach as a secondary root in the Explorer tree.
    pub fn request_add_workspace_folder(&mut self) {
        self.platform_requests
            .push(PlatformRequest::AddWorkspaceFolderDialog);
    }

    /// Open `root` (or prompt when `None`) in a new window.
    pub fn request_open_workspace_new_window(&mut self, root: Option<String>) {
        self.platform_requests
            .push(PlatformRequest::OpenWorkspaceInNewWindow { root });
    }

    /// Open the in-app New Workspace dialog.
    pub fn open_new_workspace_dialog(&mut self) {
        let parent_dir = self
            .workspace_ui
            .root
            .as_deref()
            .and_then(|r| r.rsplit_once(['/', '\\']).map(|(p, _)| p.to_owned()))
            .unwrap_or_default();
        self.workspace_ui.dialog = Some(WorkspaceDialogState::NewWorkspace {
            parent_dir,
            name: String::new(),
            kind: Default::default(),
            format_yaml: false,
            pdk: String::new(),
            use_designs_dir: true,
            init_git: true,
            error: None,
        });
    }

    /// Update the parent directory inside an open `NewWorkspace` dialog.
    pub fn set_new_workspace_parent_dir(&mut self, dir: String) {
        if let Some(WorkspaceDialogState::NewWorkspace {
            parent_dir, error, ..
        }) = &mut self.workspace_ui.dialog
        {
            *parent_dir = dir;
            *error = None;
        }
    }

    /// The host's answer to [`PlatformRequest::CreateNewWorkspace`]: success closes the New
    /// Workspace dialog; a failure is shown inside it, so the user can change the folder or
    /// name and try again. Without the dialog open, the error is returned to be reported.
    pub fn finish_new_workspace(&mut self, result: Result<(), String>) -> Result<(), String> {
        let open = matches!(
            self.workspace_ui.dialog,
            Some(WorkspaceDialogState::NewWorkspace { .. })
        );
        match result {
            Ok(()) => {
                if open {
                    self.workspace_ui.dialog = None;
                }
                Ok(())
            }
            Err(message) => match &mut self.workspace_ui.dialog {
                Some(WorkspaceDialogState::NewWorkspace { error, .. }) => {
                    *error = Some(message);
                    Ok(())
                }
                _ => Err(message),
            },
        }
    }

    /// Open the dialog for a new file of `kind` inside `(root, dir)`.
    pub fn open_new_file_dialog(&mut self, root: String, dir: String, kind: NewFileKind) {
        self.workspace_ui.dialog = Some(WorkspaceDialogState::NewFile {
            root,
            dir,
            name: String::new(),
            kind,
        });
    }

    /// Open the New Folder dialog inside `(root, dir)`.
    pub fn open_new_folder_dialog(&mut self, root: String, dir: String) {
        self.workspace_ui.dialog = Some(WorkspaceDialogState::NewFolder {
            root,
            dir,
            name: String::new(),
        });
    }

    /// Open the Rename dialog for `(root, rel)`.
    pub fn open_rename_dialog(&mut self, root: String, old_rel: String) {
        let base = old_rel.rsplit('/').next().unwrap_or(&old_rel).to_owned();
        self.workspace_ui.dialog = Some(WorkspaceDialogState::Rename {
            root,
            old_rel,
            new_name: base,
        });
    }

    /// Open the Move to Folder dialog for `(root, old_rel, is_dir)`.
    pub fn open_move_dialog(&mut self, root: String, old_rel: String, is_dir: bool) {
        let target_dir = std::iter::once("")
            .chain(
                self.workspace_ui
                    .dirs_for_root(&root)
                    .iter()
                    .map(String::as_str),
            )
            .find(|dir| crate::workspace::validate_move_target(&old_rel, dir, is_dir).is_ok())
            .unwrap_or("")
            .to_owned();
        self.workspace_ui.dialog = Some(WorkspaceDialogState::Move {
            root,
            old_rel,
            is_dir,
            target_dir,
        });
    }

    /// Open the Delete confirmation dialog for `(root, rel, is_dir)`.
    pub fn open_delete_dialog(&mut self, root: String, rel: String, is_dir: bool) {
        self.workspace_ui.dialog = Some(WorkspaceDialogState::Delete { root, rel, is_dir });
    }

    /// Update any open tab paths after a workspace file or directory rename.
    pub fn update_open_paths_after_rename(&mut self, old_prefix: &str, new_prefix: &str) {
        // Compared as paths: Windows writes them with either separator.
        let remap = |path: &str| -> Option<String> {
            let rest = Path::new(path).strip_prefix(old_prefix).ok()?;
            if rest.as_os_str().is_empty() {
                return Some(new_prefix.to_owned());
            }
            let path = Path::new(new_prefix).join(rest);
            Some(path.to_string_lossy().into_owned())
        };
        let remap_files = |session: &mut lunarschem_engine::Session| {
            session.known_files = std::mem::take(&mut session.known_files)
                .into_iter()
                .map(|(path, stamp)| (remap(&path).unwrap_or(path), stamp))
                .collect();
            for source in session.sheet_sources.values_mut() {
                if let Some(updated) = remap(source) {
                    *source = updated;
                }
            }
        };
        remap_files(&mut self.session);
        if let Some(current) = self.source_path.as_deref().and_then(remap) {
            let name = file_name_from_path(&current).to_owned();
            self.session.set_top_document_name(Some(name));
            self.source_path = Some(current);
        }
        for slot in &mut self.tabs {
            let TabSlot::Inactive(tab) = slot else {
                continue;
            };
            remap_files(&mut tab.session);
            if let Some(updated) = tab.source_path.as_deref().and_then(remap) {
                let name = file_name_from_path(&updated).to_owned();
                tab.session.set_top_document_name(Some(name));
                tab.source_path = Some(updated);
            }
        }
        for tab in &mut self.file_tabs {
            let Some(updated) = tab.path.as_deref().and_then(remap) else {
                continue;
            };
            tab.name = file_name_from_path(&updated).to_owned();
            if let FileTabKind::Layout { layout, .. } = &mut tab.kind {
                layout.path = Some(updated.clone());
            }
            tab.path = Some(updated);
        }
        for file in &mut self.digital.files {
            let Some(old) = file.disk_path.take() else {
                continue;
            };
            let updated = remap(&old);
            if let Some(updated) = &updated {
                // The project's part of the path, or the name of a file outside of it.
                let plain = |path: &str| match cfg!(windows) {
                    true => path.replace('\\', "/"),
                    false => path.to_owned(),
                };
                let (old, updated) = (plain(&old), plain(updated));
                let base = old.strip_suffix(file.path.as_str());
                let path = base.and_then(|base| updated.strip_prefix(base));
                file.path = path
                    .unwrap_or_else(|| file_name_from_path(&updated))
                    .to_owned();
            }
            file.disk_path = Some(updated.unwrap_or(old));
        }
    }

    /// Queue a file open request in the active workspace context.
    pub fn request_open_workspace_file(&mut self, root: &str, rel_path: &str) {
        let lower = rel_path.to_ascii_lowercase();
        let is_design = lower.ends_with(".lsch")
            || lower.ends_with(".lsym")
            || lower.ends_with(".fsch")
            || lower.ends_with(".fsym")
            || lower.ends_with(".sch")
            || lower.ends_with(".sym");
        if is_design {
            let full = format!("{}/{rel_path}", root.trim_end_matches(['/', '\\']));
            self.request_open_recent(full);
        } else {
            self.platform_requests
                .push(PlatformRequest::OpenWorkspaceFile {
                    root: root.to_owned(),
                    rel_path: rel_path.to_owned(),
                });
        }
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
        if let Some(prev) = self.workspace_ui.root.clone() {
            self.prune_closed_workspace_sources(&prev);
        }
        self.workspace_ui.search = None;
        self.session.close_workspace();
        self.workspace_ui.root = None;
        self.workspace_ui.files.clear();
        self.workspace_ui.dirs.clear();
        self.workspace_ui.extra_folders.clear();
        self.workspace_ui.loaded = None;
        self.workspace_ui.trust_prompt = None;
        self.workspace_ui.last_status_note = None;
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
    /// active tab changed. Any tab without its own workspace takes the window's.
    pub(crate) fn sync_workspace_tab(&mut self) {
        if self.workspace_ui.applied_tab == Some(self.active_tab_id) {
            return;
        }
        self.workspace_ui.applied_tab = Some(self.active_tab_id);
        // A sheet that was never saved is in no workspace: it does not stay in the one before.
        let elsewhere = |ws: &LoadedWorkspace| Some(&ws.root) != self.workspace_ui.root.as_ref();
        if self.source_path.is_none()
            && self.workspace_ui.loaded.is_some()
            && self.session.workspace().is_some_and(elsewhere)
        {
            self.session.close_workspace();
        }
        Self::apply_window_workspace_to(self.workspace_ui.loaded.as_ref(), &mut self.session);
        self.session.apply_workspace_tools();
    }

    /// Install the window's active workspace into `session` when `session` does not hold
    /// another workspace (or holds an older copy of the same workspace root).
    pub(crate) fn apply_window_workspace_to(
        loaded: Option<&(LoadedWorkspace, bool)>,
        session: &mut lunarschem_engine::Session,
    ) {
        let Some((loaded, trusted)) = loaded else {
            return;
        };
        let take = match session.workspace() {
            None => true,
            Some(ws) => ws.root == loaded.root && ws != loaded,
        };
        if take {
            session.install_workspace(loaded.clone());
            session.trust_workspace_tools(*trusted);
        }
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
    let mut add = |cfg: &lunarschem_script::ProjectConfig, file: &str| {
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

    /// A drawing made in one workspace and never saved named that one in the top bar when another
    /// was open, and the layout made there showed no result.
    #[test]
    fn an_unsaved_sheet_goes_along_to_the_next_workspace() {
        let mut ui = LunarSchemUi::new();
        for (root, name) in [("/a", "first"), ("/b", "second")] {
            let mut vfs = lunarschem_script::MemoryVfs::new(root);
            let config = format!("[project]\nname = \"{name}\"\n");
            vfs.insert_file(format!("{root}/lunarschem.toml"), config);
            let loaded = lunarschem_script::load_workspace(root, &vfs);
            assert!(loaded.is_ok(), "{loaded:?}");
            let Ok(loaded) = loaded else { return };
            ui.open_new_tab();
            ui.session.install_workspace(loaded);
            ui.workspace_opened(root, Vec::new());
            assert!(ui.switch_tab(0));
            ui.sync_workspace_tab();
            assert_eq!(ui.workspace_name().as_deref(), Some(name));
        }
    }

    #[test]
    fn trust_is_asked_once_per_fingerprint() {
        let mut ui = LunarSchemUi::new();
        let mut vfs = lunarschem_script::MemoryVfs::new("/w");
        vfs.insert_file(
            "/w/lunarschem.toml",
            "[tools]\nngspice = \"/opt/sim/bin/ngspice\"\n",
        );
        let loaded = lunarschem_script::load_workspace("/w", &vfs);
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
        lunarschem_toolpaths::clear_layer(lunarschem_toolpaths::Layer::Workspace);
    }
}
