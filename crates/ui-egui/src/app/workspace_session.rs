// SPDX-License-Identifier: GPL-3.0-or-later
//! What a workspace remembers and offers beyond its settings: the AI provider it prefers,
//! the files that were open, and searching inside its files.

use lunarschem_assistant::AiProviderKind;
use lunarschem_engine::Circuit;
use lunarschem_script::SessionState;

use crate::app::LunarSchemUi;
use crate::app::file_tabs::FileTab;
use crate::app::tabs::PlatformRequest;
use crate::workspace::WorkspaceFileKind;

/// Most search hits kept; the list says when there were more.
pub const MAX_SEARCH_HITS: usize = 300;
/// Longest line shown for a hit, in characters.
const MAX_HIT_CHARS: usize = 160;

/// One line that matched a search inside the workspace's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// The file, relative to the workspace.
    pub file: String,
    /// The line number, from 1.
    pub line: usize,
    pub text: String,
}

/// The result of searching inside the workspace's files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceSearch {
    pub query: String,
    pub hits: Vec<SearchHit>,
    /// Files read.
    pub searched: usize,
    /// More lines matched than are kept.
    pub truncated: bool,
}

/// Search `files` (relative name and text) for `query`, ignoring case.
#[must_use]
pub fn search_texts<'a>(
    query: &str,
    files: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> WorkspaceSearch {
    let needle = query.trim().to_lowercase();
    let mut out = WorkspaceSearch {
        query: query.trim().to_owned(),
        ..WorkspaceSearch::default()
    };
    if needle.is_empty() {
        return out;
    }
    for (file, text) in files {
        out.searched += 1;
        for (index, line) in text.lines().enumerate() {
            if !line.to_lowercase().contains(&needle) {
                continue;
            }
            if out.hits.len() == MAX_SEARCH_HITS {
                out.truncated = true;
                return out;
            }
            let trimmed = line.trim();
            let text = if trimmed.chars().count() > MAX_HIT_CHARS {
                let cut: String = trimmed.chars().take(MAX_HIT_CHARS).collect();
                format!("{cut}\u{2026}")
            } else {
                trimmed.to_owned()
            };
            out.hits.push(SearchHit {
                file: file.to_owned(),
                line: index + 1,
                text,
            });
        }
    }
    out
}

impl LunarSchemUi {
    /// Search inside the workspace's files for the text in the filter box.
    pub fn request_search_workspace(&mut self) {
        let Some(root) = self.workspace_ui.root.clone() else {
            return;
        };
        let query = self.workspace_ui.filter.trim().to_owned();
        if query.is_empty() {
            self.workspace_ui.search = None;
            return;
        }
        self.platform_requests
            .push(PlatformRequest::SearchWorkspace { root, query });
    }

    /// Open the file of `hit`; one that opens as text at its line.
    pub(crate) fn open_search_hit(&mut self, root: &str, hit: &SearchHit) {
        let kind = WorkspaceFileKind::classify(&hit.file);
        if matches!(kind, WorkspaceFileKind::Hdl | WorkspaceFileKind::Model) {
            let line = u32::try_from(hit.line).unwrap_or(u32::MAX);
            if self.show_source_line(&hit.file, line) {
                return;
            }
            self.digital.pending_reveal = Some((hit.file.clone(), line));
        }
        self.request_open_workspace_file(root, &hit.file);
    }

    /// The host searched the workspace.
    pub fn set_workspace_search(&mut self, search: WorkspaceSearch) {
        self.workspace_ui.search = Some(search);
    }

    /// Pick the AI provider and model that the workspace's `[ai]` section names, when the
    /// user has set that provider up in Preferences > AI. A coding assistant is a program
    /// on this computer, so it is started only for a workspace whose tools are trusted.
    /// Returns a note for the user when the named provider is not set up.
    pub fn apply_workspace_ai(&mut self) -> Option<String> {
        let ws = self.session.workspace()?;
        let choice = ws.merged.ai.clone();
        let trusted = self.session.workspace_info()["tools_trusted"] == true;
        let wanted = choice.provider.as_deref()?.trim().to_owned();
        if wanted.is_empty() || !self.show_ai_features {
            return None;
        }
        let found = self
            .assistant
            .settings
            .providers
            .iter()
            .find(|p| p.id == wanted || p.name.eq_ignore_ascii_case(&wanted))
            .cloned();
        let Some(provider) = found else {
            return Some(format!(
                "This workspace asks for the AI provider \u{201c}{wanted}\u{201d}, which is not \
                 set up in Preferences > AI."
            ));
        };
        let coding = matches!(provider.kind, AiProviderKind::CodingAssistant { .. });
        if coding && !trusted {
            return None;
        }
        if self.assistant.settings.active.as_deref() != Some(provider.id.as_str())
            && !self.select_ai_provider(&provider.id)
        {
            return None;
        }
        if let Some(model) = choice.model.as_deref().filter(|m| !m.trim().is_empty())
            && !coding
        {
            self.select_ai_model(model.trim());
        }
        None
    }

    /// The workspace's files open in tabs, relative to its folder, and the one shown.
    #[must_use]
    pub fn workspace_open_files(&self) -> Option<(String, SessionState)> {
        let root = self.workspace_ui.root.clone()?;
        let prefix = format!("{}/", root.trim_end_matches(['/', '\\']));
        let mut state = SessionState::default();
        // A file in front of the document is the one shown.
        let front = self.active_file_tab().map(FileTab::id);
        let documents = self.tab_summaries().into_iter();
        let documents = documents.map(|tab| (tab.source_path, tab.active && front.is_none()));
        let files = self.file_tabs().iter();
        let files = files.map(|tab| (tab.path.clone(), front == Some(tab.id())));
        for (path, active) in documents.chain(files) {
            let Some(rel) = path
                .unwrap_or_default()
                .replace('\\', "/")
                .strip_prefix(&prefix)
                .map(str::to_owned)
            else {
                continue;
            };
            if active {
                state.active = Some(rel.clone());
            }
            if !state.open.contains(&rel) {
                state.open.push(rel);
            }
        }
        let runs = self.run_choices_in(&prefix).into_iter();
        state.runs = runs.collect();
        state.runs.retain(|_, choice| {
            !choice.circuit.is_empty() && choice.circuit != Circuit::Schematic.name()
        });
        Some((root, state))
    }

    /// The files the workspace had open when it was last closed, as absolute paths, the one
    /// shown last at the end so it ends up in front.
    #[must_use]
    pub fn workspace_saved_files(&self) -> Vec<String> {
        let Some(ws) = self.session.workspace() else {
            return Vec::new();
        };
        let session = &ws.local.session;
        let root = ws.root.trim_end_matches(['/', '\\']);
        let safe = |rel: &&String| !rel.starts_with('/') && !rel.split('/').any(|p| p == "..");
        let mut files: Vec<String> = session
            .open
            .iter()
            .filter(safe)
            .filter(|rel| session.active.as_ref() != Some(*rel))
            .map(|rel| format!("{root}/{rel}"))
            .collect();
        if let Some(active) = session.active.as_ref().filter(safe) {
            files.push(format!("{root}/{active}"));
        }
        files
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ignores_case_and_keeps_line_numbers() {
        let files = [("a.sch", "C {res.sym}\nN 0 0 VDD\n"), ("b.sch", "vdd here")];
        let found = search_texts(" vdd ", files);
        assert_eq!(found.searched, 2);
        assert_eq!(found.hits.len(), 2);
        assert_eq!(found.hits[0].file, "a.sch");
        assert_eq!(found.hits[0].line, 2);
        assert!(!found.truncated);
        assert!(search_texts("  ", files).hits.is_empty());
    }

    #[test]
    fn search_stops_at_the_limit() {
        let text = "x\n".repeat(MAX_SEARCH_HITS + 5);
        let found = search_texts("x", [("big.sch", text.as_str())]);
        assert_eq!(found.hits.len(), MAX_SEARCH_HITS);
        assert!(found.truncated);
    }
}
