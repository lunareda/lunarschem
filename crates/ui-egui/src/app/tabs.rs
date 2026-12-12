// SPDX-License-Identifier: GPL-3.0-or-later
//! Multi-document workspace tabs (`WorkspaceTab`) and platform-agnostic file I/O
//! intent queue (`PlatformRequest`) for [`FerroSchemUi`] (ADR 0006).
//!
//! Keeping file dialogs, filesystem reads/writes, assistant HTTP transport, and
//! secret storage behind [`PlatformRequest`] lets `L4 ferroschem-ui-egui` stay
//! 100% `wasm32`-clean and headlessly testable while host runners supply native or
//! browser implementations.

use std::mem;

use ferroschem_assistant::{HttpRequest, SecretString};
use ferroschem_core::{Document, Symbol, SymbolResolver};
use ferroschem_engine::Session;
use ferroschem_render::Camera2d;
use serde_json::{Value, json};

use crate::app::FerroSchemUi;
use crate::app::types::{
    AppView, NetlistExportFormat, NetlistPreviewState, RibbonTab, UiConnectivityCache, UiNetDetails,
};
use crate::components::panel::PanelLayout;
use crate::home::samples::builtin_samples;
use crate::sim::panel::SimUiState;
use crate::waveform::state::WaveformUiState;

/// Platform-agnostic file I/O intent emitted by [`FerroSchemUi`] and drained by the host runner
/// (`apps/ferroschem-desktop` via `rfd` + `std::fs`, or `apps/ferroschem-web` via browser APIs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformRequest {
    /// Prompt the user to pick a `.sch`, `.sym`, `.fsch`, or `.fsym` file to open in a tab.
    OpenFileDialog,
    /// Prompt the user to pick a symbol / PDK folder (or bundle) to import into the library.
    ImportLibraryFolder,
    /// Re-open a document previously recorded in the Start/Home page `Recent` list.
    OpenRecent { id: String },
    /// Save `tab_id` directly to its known `path` with the serialized document `text`.
    SaveFile {
        tab_id: u64,
        path: String,
        format: String,
        text: String,
    },
    /// Prompt the user for a destination path for `tab_id`; the host resolves the format from
    /// the chosen extension and calls [`FerroSchemUi::export_tab_text`] before writing.
    SaveFileAsDialog {
        tab_id: u64,
        suggested_name: String,
        is_symbol: bool,
    },
    /// Prompt the user for a destination path and write the generated netlist (`SPICE`, `Verilog`, or `VHDL`).
    ExportNetlistDialog {
        format: NetlistExportFormat,
        suggested_name: String,
        content: String,
    },
    /// Dispatch an outgoing BYOA assistant HTTP POST request on a background worker / browser `fetch`.
    AssistantHttp {
        request_id: u64,
        request: HttpRequest,
    },
    /// Load a stored assistant API key from the host's [`ferroschem_assistant::SecretStore`].
    AssistantSecretLoad { slot: String },
    /// Persist an assistant API key into the host's [`ferroschem_assistant::SecretStore`].
    AssistantSecretSave { slot: String, secret: SecretString },
    /// Remove an assistant API key from the host's [`ferroschem_assistant::SecretStore`].
    AssistantSecretDelete { slot: String },
    /// Run a prepared SPICE deck asynchronously on the host's `ngspice` backend.
    RunSimulation {
        run_id: u64,
        tab_id: u64,
        deck: String,
        timeout_ms: u64,
        working_dir: Option<String>,
        spiceinit: Option<String>,
        spiceinit_wasm: Option<String>,
    },
    /// Cancel an in-flight asynchronous simulation run.
    CancelSimulation { run_id: u64 },
    /// Probe `GET <url>/health` on a local `ferroschem-cli sim-bridge` instance (Web only).
    TestSimBridge { url: String },
    /// Prompt the user to import an external SPICE `.raw` waveform file (`append = true` overlays onto existing plots).
    ///
    /// The host answers with [`FerroSchemUi::deliver_raw_import_to`] or
    /// [`FerroSchemUi::deliver_raw_stream_to`], naming `tab_id`.
    ImportRawFile { tab_id: u64, append: bool },
    /// Save or download raw `.raw` waveform bytes.
    ExportRawFile {
        suggested_name: String,
        bytes: Vec<u8>,
    },
    /// Save or download an exported SVG or PNG waveform plot image.
    ExportPlotImage {
        suggested_name: String,
        mime: String,
        bytes: Vec<u8>,
    },
    /// Prompt the user to pick a `.lua` or `.tcl` script to load into the Script Console
    /// and execute immediately via `script.eval` (Desktop + Web).
    OpenScriptFileDialog,
    /// Run a user-selected local `.py` script on Desktop against the live control channel.
    ///
    /// Explicit user action only — never exposed to AI/MCP commands and unsupported on Web.
    RunPythonScript {
        run_id: u64,
        path: Option<String>,
        timeout_ms: u64,
    },
    /// Cancel an in-flight Desktop `.py` script subprocess.
    CancelPythonScript { run_id: u64 },
    /// Ask the host to refresh live environment/toolchain telemetry (non-blocking).
    RefreshEnvironmentStatus,
}

/// Complete per-document state parked for an inactive tab in [`FerroSchemUi`].
///
/// The active tab's fields live directly on [`FerroSchemUi`] (using an active-slot zipper
/// pattern) and swap in/out via [`std::mem::replace`] with zero cloning of `Session`.
pub struct WorkspaceTab {
    pub id: u64,
    pub session: Session,
    pub source_path: Option<String>,
    pub saved_cursor: usize,
    pub camera: Camera2d,
    pub connectivity: Option<UiConnectivityCache>,
    pub selected_net: Option<String>,
    pub inspected_net: Option<UiNetDetails>,
    pub netlist_preview: NetlistPreviewState,
    pub erc_panel: crate::checks::erc::ErcPanelState,
    pub sim_ui: SimUiState,
    pub waveform_ui: WaveformUiState,
    pub cached_revision: Option<u64>,
    pub pending_fit: bool,
    pub refit_on_viewport_change: bool,
    pub fitted_canvas_size: Option<(f32, f32)>,
}

impl WorkspaceTab {
    /// Human-visible tab title derived from `session.document_name`.
    #[must_use]
    pub fn title(&self) -> &str {
        self.session.document_name.as_deref().unwrap_or(
            if matches!(self.session.document, Document::Symbol(_)) {
                "Untitled.fsym"
            } else {
                "Untitled.fsch"
            },
        )
    }

    /// True when the sheet's active history cursor differs from the last saved cursor.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.session.history().cursor() != self.saved_cursor
    }
}

/// Read-only summary of one open workspace tab for Top App Bar rendering and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabSummary {
    pub index: usize,
    pub id: u64,
    pub title: String,
    pub source_path: Option<String>,
    pub dirty: bool,
    pub active: bool,
    pub revision: u64,
}

/// Input payload describing one persisted tab to restore into [`FerroSchemUi`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredTabInput {
    pub title: String,
    pub source_path: Option<String>,
    pub text: String,
    pub dirty: bool,
}

/// Pending confirmation prompt when closing a tab with unsaved edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingTabClose {
    pub index: usize,
    pub tab_id: u64,
    pub title: String,
}

/// Slot inside [`FerroSchemUi`]'s tab vector: exactly one slot is [`TabSlot::Active`],
/// whose live fields sit directly on [`FerroSchemUi`].
pub(crate) enum TabSlot {
    Active { id: u64 },
    Inactive(Box<WorkspaceTab>),
}

/// Infer the `doc.export` format string (`"xschem"` or `"native"`) from a filename or path.
#[must_use]
pub fn infer_export_format(path_or_name: &str) -> &'static str {
    let lower = path_or_name.to_ascii_lowercase();
    if lower.ends_with(".sch") || lower.ends_with(".sym") {
        "xschem"
    } else {
        "native"
    }
}

/// Suggest a netlist export filename (`<stem>.cir`, `<stem>.v`, or `<stem>.vhdl`) from the
/// active document name.
#[must_use]
pub fn suggested_netlist_name(doc_name: Option<&str>, format: NetlistExportFormat) -> String {
    let raw = doc_name.unwrap_or("design");
    let file_part = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stem = file_part
        .rsplit_once('.')
        .map_or(file_part, |(s, _)| if s.is_empty() { file_part } else { s });
    format!("{stem}.{}", format.extension())
}

/// Extract the terminal filename component from a slash- or backslash-delimited path string.
#[must_use]
pub fn file_name_from_path(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
}

fn normalize_symbol_key(raw: &str) -> String {
    raw.trim().replace('\\', "/")
}

impl FerroSchemUi {
    /// Stable identifier of the currently active workspace tab.
    #[must_use]
    pub const fn active_tab_id(&self) -> u64 {
        self.active_tab_id
    }

    /// Number of open document tabs (always at least `1`).
    #[must_use]
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Zero-based index of the currently active tab in [`Self::tab_summaries`].
    #[must_use]
    pub const fn active_tab_index(&self) -> usize {
        self.active_tab
    }

    /// True when the active tab has unsaved edits relative to `saved_cursor`.
    #[must_use]
    pub fn is_active_dirty(&self) -> bool {
        self.session.history().cursor() != self.saved_cursor
    }

    /// Snapshot metadata for every open tab in display order.
    #[must_use]
    pub fn tab_summaries(&self) -> Vec<TabSummary> {
        let mut out = Vec::with_capacity(self.tabs.len());
        for (index, slot) in self.tabs.iter().enumerate() {
            match slot {
                TabSlot::Active { id } => {
                    let default_title = if matches!(self.session.document, Document::Symbol(_)) {
                        "Untitled.fsym"
                    } else {
                        "Untitled.fsch"
                    };
                    let title = self
                        .session
                        .document_name
                        .as_deref()
                        .unwrap_or(default_title)
                        .to_owned();
                    out.push(TabSummary {
                        index,
                        id: *id,
                        title,
                        source_path: self.source_path.clone(),
                        dirty: self.is_active_dirty(),
                        active: true,
                        revision: self.session.revision(),
                    });
                }
                TabSlot::Inactive(tab) => {
                    out.push(TabSummary {
                        index,
                        id: tab.id,
                        title: tab.title().to_owned(),
                        source_path: tab.source_path.clone(),
                        dirty: tab.is_dirty(),
                        active: false,
                        revision: tab.session.revision(),
                    });
                }
            }
        }
        out
    }

    /// Associate a backing file path (and reset dirty tracking) on the active tab.
    pub fn set_active_source_path(&mut self, path: Option<String>) {
        if let Some(ref p) = path {
            let name = file_name_from_path(p).to_owned();
            self.record_recent(p.clone(), name);
        }
        self.source_path = path;
        self.saved_cursor = self.session.history().cursor();
    }

    /// Mark `tab_id` as cleanly saved (optionally updating its path and display filename).
    pub fn mark_tab_saved(&mut self, tab_id: u64, path: Option<String>) -> bool {
        if self.active_tab_id == tab_id {
            self.saved_cursor = self.session.history().cursor();
            if let Some(p) = path {
                let name = file_name_from_path(&p).to_owned();
                self.session.document_name = Some(name.clone());
                self.source_path = Some(p.clone());
                self.record_recent(p, name);
            }
            return true;
        }
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot
                && tab.id == tab_id
            {
                tab.saved_cursor = tab.session.history().cursor();
                if let Some(p) = path {
                    let name = file_name_from_path(&p).to_owned();
                    tab.session.document_name = Some(name.clone());
                    tab.source_path = Some(p.clone());
                    self.record_recent(p, name);
                }
                return true;
            }
        }
        false
    }

    /// Open a fresh blank schematic in a new tab and make it active.
    pub fn open_new_tab(&mut self) -> u64 {
        let mut session = Session::new();
        session.set_library_provider(self.library_provider.clone());
        if !self.pdk_vars_override.is_empty() {
            session.sync_pdk_vars(&self.pdk_vars_override, true);
        }
        self.seed_edited_symbols(&mut session);
        let _ = session.execute(
            "doc.load",
            &json!({ "name": "Untitled.fsch", "text": "(ferroschem_sch (version 1))\n" }),
        );
        self.activate_fresh_session(session, None)
    }

    /// Open a fresh blank symbol in a new tab and switch to the workspace Edit ribbon.
    pub fn open_new_symbol_tab(&mut self) -> u64 {
        let mut session = Session::new();
        session.set_library_provider(self.library_provider.clone());
        if !self.pdk_vars_override.is_empty() {
            session.sync_pdk_vars(&self.pdk_vars_override, true);
        }
        self.seed_edited_symbols(&mut session);
        let _ = session.execute(
            "doc.new",
            &json!({ "kind": "symbol", "name": "Untitled.fsym" }),
        );
        let id = self.activate_fresh_session(session, None);
        self.view = AppView::Workspace;
        self.ribbon_tab = RibbonTab::Edit;
        id
    }

    /// Generate a symbol from the active schematic (`"classic"` or `"power_tb"`) and open it
    /// in a new editable symbol tab while registering it for live cross-tab schematic preview.
    pub fn make_symbol_from_active_schematic(&mut self, pin_layout: &str) -> Result<u64, String> {
        let result = self
            .session
            .execute(
                "sym.generate_from_schematic",
                &json!({
                    "pin_layout": pin_layout,
                    "preserve_existing_props": true,
                    "register": true,
                }),
            )
            .map_err(|e| {
                self.last_command_error = Some(e.to_string());
                e.to_string()
            })?;
        let symbol_name = result
            .get("symbol_name")
            .and_then(Value::as_str)
            .ok_or_else(|| "sym.generate_from_schematic returned no `symbol_name`".to_owned())?;
        let text = result
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "sym.generate_from_schematic returned no `text`".to_owned())?;
        let id = self.open_document_in_new_tab(symbol_name, text, None)?;
        self.sync_active_symbol_to_other_tabs();
        self.view = AppView::Workspace;
        self.ribbon_tab = RibbonTab::Edit;
        Ok(id)
    }

    /// Focus an already-open symbol tab matching `symbol_ref`, or resolve and open it in a new tab.
    pub fn open_symbol_for_editing(&mut self, symbol_ref: &str) -> Result<u64, String> {
        let norm_ref = normalize_symbol_key(symbol_ref);
        if norm_ref.is_empty() {
            let err = "symbol reference cannot be empty".to_owned();
            self.last_command_error = Some(err.clone());
            return Err(err);
        }
        let target_base = file_name_from_path(&norm_ref);

        if let Some(existing_id) = self.find_open_symbol_tab_id(&norm_ref, target_base)
            && let Some(idx) = self.find_tab_index_by_id(existing_id)
        {
            if self.active_tab_id != existing_id {
                let _ = self.switch_tab(idx);
            }
            self.view = AppView::Workspace;
            self.ribbon_tab = RibbonTab::Edit;
            return Ok(existing_id);
        }

        let resolved = self
            .edited_symbols
            .get(&norm_ref)
            .cloned()
            .or_else(|| self.edited_symbols.get(target_base).cloned())
            .or_else(|| {
                let _ = self.session.ensure_symbol_loaded(&norm_ref);
                self.session.resolver().resolve_symbol(&norm_ref).cloned()
            })
            .ok_or_else(|| {
                let msg = format!("symbol `{norm_ref}` not found in active libraries");
                self.last_command_error = Some(msg.clone());
                msg
            })?;

        self.open_symbol_value(&norm_ref, resolved)
    }

    /// Open the symbol referenced by the currently selected schematic instance in an editor tab.
    pub fn open_selected_instance_symbol(&mut self) -> Result<u64, String> {
        let (sym_ref, embedded) = {
            let Some(sch) = self.session.document.as_schematic() else {
                let msg = "active document is not a schematic".to_owned();
                self.last_command_error = Some(msg.clone());
                return Err(msg);
            };
            let Some(&idx) = self.session.selection.instances.first() else {
                let msg = "select an instance to edit its symbol".to_owned();
                self.last_command_error = Some(msg.clone());
                return Err(msg);
            };
            let Some(inst) = sch.instances.get(idx) else {
                let msg = "selected instance out of bounds".to_owned();
                self.last_command_error = Some(msg.clone());
                return Err(msg);
            };
            (inst.symbol.clone(), inst.embedded_symbol.clone())
        };
        match self.open_symbol_for_editing(&sym_ref) {
            Ok(id) => Ok(id),
            Err(err) => {
                if let Some(sym) = embedded {
                    self.last_command_error = None;
                    self.open_symbol_value(&normalize_symbol_key(&sym_ref), sym)
                } else {
                    Err(err)
                }
            }
        }
    }

    /// Parse and open a schematic/symbol document in a brand-new tab (validate-before-mutate).
    ///
    /// Returns the new tab's stable `tab_id` on success; on parse error existing tabs remain
    /// untouched.
    pub fn open_document_in_new_tab(
        &mut self,
        name: &str,
        text: &str,
        source_path: Option<String>,
    ) -> Result<u64, String> {
        let mut session = Session::new();
        session.set_library_provider(self.library_provider.clone());
        if !self.pdk_vars_override.is_empty() {
            session.sync_pdk_vars(&self.pdk_vars_override, true);
        }
        self.seed_edited_symbols(&mut session);
        session
            .execute("doc.load", &json!({ "name": name, "text": text }))
            .map_err(|e| e.to_string())?;
        let recent_id = source_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(name)
            .to_owned();
        let id = self.activate_fresh_session(session, source_path);
        self.record_recent(recent_id, name);
        Ok(id)
    }

    /// Replace all open workspace tabs from persisted snapshots (used by offline startup restore).
    ///
    /// Each tab is parsed independently so a corrupt entry is skipped without losing other valid
    /// tabs. Built-in sample symbols are seeded first and `companion_symbols` overlay them so
    /// user-supplied `.sym`/`.fsym` definitions always take precedence.
    ///
    /// Returns the number of tabs restored (`0` leaves existing tabs untouched).
    pub fn replace_workspace_tabs(
        &mut self,
        tabs: Vec<RestoredTabInput>,
        active_index: usize,
        companion_symbols: &[(String, String)],
    ) -> usize {
        let mut built: Vec<WorkspaceTab> = Vec::new();
        for item in tabs {
            let mut session = Session::new();
            session.set_library_provider(self.library_provider.clone());
            if !self.pdk_vars_override.is_empty() {
                session.sync_pdk_vars(&self.pdk_vars_override, true);
            }
            // Seed built-in sample symbols so restored built-in schematics keep full graphics.
            for sample in builtin_samples() {
                for &(sym_name, sym_text) in sample.symbols {
                    let _ = session.execute(
                        "lib.register_symbol",
                        &json!({ "name": sym_name, "text": sym_text }),
                    );
                }
            }
            for (sym_name, sym_text) in companion_symbols {
                let _ = session.execute(
                    "lib.register_symbol",
                    &json!({ "name": sym_name, "text": sym_text }),
                );
            }
            self.seed_edited_symbols(&mut session);
            if session
                .execute(
                    "doc.load",
                    &json!({ "name": item.title, "text": item.text }),
                )
                .is_err()
            {
                continue;
            }
            let id = self.next_tab_id;
            self.next_tab_id = self.next_tab_id.saturating_add(1);
            let saved_cursor = if item.dirty {
                usize::MAX
            } else {
                session.history().cursor()
            };
            built.push(WorkspaceTab {
                id,
                session,
                source_path: item.source_path,
                saved_cursor,
                camera: Camera2d::default(),
                connectivity: None,
                selected_net: None,
                inspected_net: None,
                netlist_preview: NetlistPreviewState::default(),
                erc_panel: crate::checks::erc::ErcPanelState::default(),
                sim_ui: SimUiState::default(),
                waveform_ui: WaveformUiState::default(),
                cached_revision: None,
                pending_fit: true,
                refit_on_viewport_change: true,
                fitted_canvas_size: None,
            });
        }

        let count = built.len();
        if count == 0 {
            return 0;
        }
        let target_active = active_index.min(count - 1);
        let mut new_slots: Vec<TabSlot> = Vec::with_capacity(count);
        let mut active_tab_val: Option<WorkspaceTab> = None;

        for (idx, tab) in built.into_iter().enumerate() {
            if idx == target_active {
                new_slots.push(TabSlot::Active { id: tab.id });
                active_tab_val = Some(tab);
            } else {
                new_slots.push(TabSlot::Inactive(Box::new(tab)));
            }
        }

        if let Some(active) = active_tab_val {
            self.change_panels(PanelLayout::show_documents);
            let _ = self.swap_active_tab(active);
            self.waveform_ui.apply_sidebar_default(self.waveform_mode());
            self.close_all_pinned();
            self.tabs = new_slots;
            self.active_tab = target_active;
            self.pending_tab_close = None;
            self.reset_transient_state();
            self.inspector_draft_key = None;
            self.sync_from_revision();
        }
        count
    }

    /// Drop a blank tab that the tab just appended takes the place of.
    pub(crate) fn discard_replaced_tab(&mut self, index: usize) {
        if index < self.active_tab && self.active_tab == self.tabs.len().saturating_sub(1) {
            if let Some(blank) = self.tab_id_at(index) {
                self.move_pinned(blank, self.active_tab_id);
            }
            self.tabs.swap_remove(index);
            self.active_tab = index;
        }
    }

    /// Switch the active tab to `index` (zero-clone swap via [`std::mem::replace`]).
    pub fn switch_tab(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || index == self.active_tab {
            return false;
        }
        self.change_panels(PanelLayout::show_documents);
        if !self.swap_tabs(index) {
            return false;
        }
        self.waveform_ui.apply_sidebar_default(self.waveform_mode());
        self.reset_transient_state();
        self.inspector_draft_key = None;
        // The incoming document may be unchanged yet never netlisted, or netlisted
        // before an edit to a shared symbol.
        self.cached_revision = None;
        self.sync_from_revision();
        true
    }

    /// Make the parked tab at `index` the live one, with none of the other
    /// effects of switching to it.
    pub(crate) fn swap_tabs(&mut self, index: usize) -> bool {
        let old_index = self.active_tab;
        let Some(target_slot) = self.tabs.get_mut(index) else {
            return false;
        };
        let target_id = match target_slot {
            TabSlot::Inactive(tab) => tab.id,
            TabSlot::Active { .. } => return false,
        };
        let previous_target = mem::replace(target_slot, TabSlot::Active { id: target_id });
        let TabSlot::Inactive(incoming) = previous_target else {
            return false;
        };
        let parked = self.swap_active_tab(*incoming);
        if let Some(old_slot) = self.tabs.get_mut(old_index) {
            *old_slot = TabSlot::Inactive(Box::new(parked));
        }
        self.active_tab = index;
        true
    }

    /// Request closing the tab at `index`, prompting for confirmation if it has unsaved edits.
    ///
    /// Returns `true` when the tab was closed immediately, or `false` when confirmation is pending
    /// or `index` is out of range.
    pub fn request_close_tab(&mut self, index: usize) -> bool {
        let summaries = self.tab_summaries();
        let Some(summary) = summaries.get(index) else {
            return false;
        };
        if !summary.dirty {
            return self.close_tab(index);
        }
        self.pending_tab_close = Some(PendingTabClose {
            index,
            tab_id: summary.id,
            title: summary.title.clone(),
        });
        false
    }

    /// Confirm discarding unsaved edits for [`FerroSchemUi::pending_tab_close`].
    pub fn confirm_discard_pending_tab_close(&mut self) -> bool {
        let Some(pending) = self.pending_tab_close.take() else {
            return false;
        };
        let idx = self
            .find_tab_index_by_id(pending.tab_id)
            .unwrap_or(pending.index);
        self.close_tab(idx)
    }

    /// Cancel [`FerroSchemUi::pending_tab_close`] without closing any tab.
    pub fn cancel_pending_tab_close(&mut self) {
        self.pending_tab_close = None;
    }

    /// Close the tab at `index`. Closing the last remaining tab resets it to a clean blank
    /// schematic so the workspace always maintains a valid active tab.
    pub fn close_tab(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() {
            return false;
        }
        if let Some(tab_id) = self.tab_id_at(index) {
            self.close_pinned_of(tab_id);
        }
        if self.tabs.len() == 1 {
            self.pending_tab_close = None;
            self.new_schematic();
            self.source_path = None;
            self.saved_cursor = self.session.history().cursor();
            // A new id, so that work still pending for the closed document is dropped.
            self.active_tab_id = self.next_tab_id;
            self.next_tab_id = self.next_tab_id.saturating_add(1);
            self.tabs = vec![TabSlot::Active {
                id: self.active_tab_id,
            }];
            self.sync_window_cover();
            return true;
        }
        if let Some(pending) = &self.pending_tab_close
            && self.tab_id_at(index) == Some(pending.tab_id)
        {
            self.pending_tab_close = None;
        }
        if index == self.active_tab {
            let neighbor = if index + 1 < self.tabs.len() {
                index + 1
            } else {
                index.saturating_sub(1)
            };
            let _ = self.switch_tab(neighbor);
        }
        if let TabSlot::Inactive(tab) = self.tabs.remove(index)
            && let Some(run_id) = tab.sim_ui.active_run_id
        {
            self.platform_requests
                .push(PlatformRequest::CancelSimulation { run_id });
        }
        if index < self.active_tab {
            self.active_tab = self.active_tab.saturating_sub(1);
        }
        true
    }

    /// Export `tab_id`'s document text via `Session::execute("doc.export", ...)` in `format`
    /// (`"native"` or `"xschem"`).
    pub fn export_tab_text(&mut self, tab_id: u64, format: &str) -> Result<String, String> {
        let val = if self.active_tab_id == tab_id {
            self.session
                .execute("doc.export", &json!({ "format": format }))
                .map_err(|e| e.to_string())?
        } else {
            let mut found = None;
            for slot in &mut self.tabs {
                if let TabSlot::Inactive(tab) = slot
                    && tab.id == tab_id
                {
                    found = Some(
                        tab.session
                            .execute("doc.export", &json!({ "format": format }))
                            .map_err(|e| e.to_string())?,
                    );
                    break;
                }
            }
            found.ok_or_else(|| format!("tab {tab_id} no longer exists"))?
        };

        val.get("text")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "doc.export returned no `text` field".to_owned())
    }

    /// Drain all queued [`PlatformRequest`] intents for the host app to fulfill.
    pub fn drain_platform_requests(&mut self) -> Vec<PlatformRequest> {
        mem::take(&mut self.platform_requests)
    }

    /// Inspect queued [`PlatformRequest`] intents without draining them.
    #[must_use]
    pub fn pending_platform_requests(&self) -> &[PlatformRequest] {
        &self.platform_requests
    }

    /// Enqueue [`PlatformRequest::OpenFileDialog`].
    pub fn request_open_file(&mut self) {
        self.platform_requests.push(PlatformRequest::OpenFileDialog);
    }

    /// Enqueue [`PlatformRequest::OpenRecent`] for a clickable entry in the Start/Home `Recent` list.
    pub fn request_open_recent(&mut self, id: impl Into<String>) {
        self.platform_requests
            .push(PlatformRequest::OpenRecent { id: id.into() });
    }

    /// Save the active tab to its existing `source_path`, or fall back to [`Self::request_save_as`].
    pub fn request_save(&mut self) {
        let Some(path) = self.source_path.clone() else {
            self.request_save_as();
            return;
        };
        let format = infer_export_format(&path).to_owned();
        let tab_id = self.active_tab_id;
        match self.export_tab_text(tab_id, &format) {
            Ok(text) => {
                self.platform_requests.push(PlatformRequest::SaveFile {
                    tab_id,
                    path,
                    format,
                    text,
                });
            }
            Err(err) => {
                self.last_command_error = Some(err);
            }
        }
    }

    /// Enqueue [`PlatformRequest::SaveFileAsDialog`] for the active tab.
    pub fn request_save_as(&mut self) {
        let is_symbol = matches!(self.session.document, Document::Symbol(_));
        let default_name = if is_symbol {
            "Untitled.fsym"
        } else {
            "Untitled.fsch"
        };
        let suggested_name = self
            .session
            .document_name
            .clone()
            .unwrap_or_else(|| default_name.to_owned());
        self.platform_requests
            .push(PlatformRequest::SaveFileAsDialog {
                tab_id: self.active_tab_id,
                suggested_name,
                is_symbol,
            });
    }

    /// Generate a netlist via `Session::execute(format.command_id(), ...)` and enqueue
    /// [`PlatformRequest::ExportNetlistDialog`].
    pub fn request_export_netlist(&mut self, format: NetlistExportFormat) {
        let params = match format {
            NetlistExportFormat::Spice => json!({ "lvs_ignore": self.netlist_preview.spice_lvs }),
            NetlistExportFormat::Verilog => {
                json!({ "verilog_2001": self.netlist_preview.verilog_2001 })
            }
            NetlistExportFormat::Vhdl => json!({}),
        };
        match self.session.execute(format.command_id(), &params) {
            Ok(val) => {
                if let Some(content) = val.get(format.json_text_key()).and_then(Value::as_str) {
                    let suggested_name =
                        suggested_netlist_name(self.session.document_name.as_deref(), format);
                    self.platform_requests
                        .push(PlatformRequest::ExportNetlistDialog {
                            format,
                            suggested_name,
                            content: content.to_owned(),
                        });
                } else {
                    self.last_command_error = Some(format!(
                        "{} returned no `{}` payload",
                        format.command_id(),
                        format.json_text_key()
                    ));
                }
            }
            Err(err) => {
                self.last_command_error = Some(err.to_string());
            }
        }
    }

    /// Enqueue [`PlatformRequest::ImportLibraryFolder`] so the host opens a folder/PDK picker.
    pub fn request_import_library_folder(&mut self) {
        self.platform_requests
            .push(PlatformRequest::ImportLibraryFolder);
    }

    pub(crate) fn sync_active_symbol_to_other_tabs(&mut self) {
        let Document::Symbol(sym) = &self.session.document else {
            return;
        };
        let Some(raw_name) = self.session.document_name.as_deref() else {
            return;
        };
        let key = normalize_symbol_key(raw_name);
        if key.is_empty() {
            return;
        }
        let sym_clone = sym.clone();
        self.edited_symbols.insert(key.clone(), sym_clone.clone());
        self.session
            .library
            .insert_symbol(key.clone(), sym_clone.clone());
        let base = file_name_from_path(&key);
        if !base.is_empty() && base != key {
            self.edited_symbols
                .insert(base.to_owned(), sym_clone.clone());
            self.session
                .library
                .insert_symbol(base.to_owned(), sym_clone.clone());
        }
        for slot in &mut self.tabs {
            if let TabSlot::Inactive(tab) = slot {
                tab.session
                    .library
                    .insert_symbol(key.clone(), sym_clone.clone());
                if !base.is_empty() && base != key {
                    tab.session
                        .library
                        .insert_symbol(base.to_owned(), sym_clone.clone());
                }
                tab.cached_revision = None;
            }
        }
    }

    fn seed_edited_symbols(&self, session: &mut Session) {
        for (name, sym) in &self.edited_symbols {
            session.library.insert_symbol(name.clone(), sym.clone());
        }
    }

    fn open_symbol_value(&mut self, sym_ref: &str, sym: Symbol) -> Result<u64, String> {
        let export_fmt = if sym_ref.trim().to_ascii_lowercase().ends_with(".sym") {
            "xschem"
        } else {
            "native"
        };
        let mut temp = Session::new();
        temp.document = Document::Symbol(sym);
        let exported = temp
            .execute("doc.export", &json!({ "format": export_fmt }))
            .map_err(|e| {
                self.last_command_error = Some(e.to_string());
                e.to_string()
            })?;
        let text = exported
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "doc.export returned no `text` field".to_owned())?;
        let id = self.open_document_in_new_tab(sym_ref, text, None)?;
        self.sync_active_symbol_to_other_tabs();
        self.view = AppView::Workspace;
        self.ribbon_tab = RibbonTab::Edit;
        Ok(id)
    }

    fn find_open_symbol_tab_id(&self, norm_ref: &str, target_base: &str) -> Option<u64> {
        let matches_symbol = |doc: &Document, doc_name: Option<&str>| -> bool {
            if !matches!(doc, Document::Symbol(_)) {
                return false;
            }
            let Some(name) = doc_name else {
                return false;
            };
            let candidate = normalize_symbol_key(name);
            let candidate_base = file_name_from_path(&candidate);
            candidate == norm_ref || (!target_base.is_empty() && candidate_base == target_base)
        };
        for slot in &self.tabs {
            match slot {
                TabSlot::Active { id } => {
                    if matches_symbol(
                        &self.session.document,
                        self.session.document_name.as_deref(),
                    ) {
                        return Some(*id);
                    }
                }
                TabSlot::Inactive(tab) => {
                    if matches_symbol(&tab.session.document, tab.session.document_name.as_deref()) {
                        return Some(tab.id);
                    }
                }
            }
        }
        None
    }

    fn tab_id_at(&self, index: usize) -> Option<u64> {
        self.tabs.get(index).map(|slot| match slot {
            TabSlot::Active { id } => *id,
            TabSlot::Inactive(tab) => tab.id,
        })
    }

    pub(crate) fn find_tab_index_by_id(&self, tab_id: u64) -> Option<usize> {
        self.tabs.iter().position(|slot| match slot {
            TabSlot::Active { id } => *id == tab_id,
            TabSlot::Inactive(tab) => tab.id == tab_id,
        })
    }

    fn activate_fresh_session(&mut self, mut session: Session, source_path: Option<String>) -> u64 {
        if self.library_provider.is_some() {
            session.set_library_provider(self.library_provider.clone());
        }
        self.seed_edited_symbols(&mut session);
        let new_id = self.next_tab_id;
        self.next_tab_id = self.next_tab_id.saturating_add(1);
        let saved_cursor = session.history().cursor();
        let incoming = WorkspaceTab {
            id: new_id,
            session,
            source_path,
            saved_cursor,
            camera: Camera2d::default(),
            connectivity: None,
            selected_net: None,
            inspected_net: None,
            netlist_preview: NetlistPreviewState::default(),
            erc_panel: crate::checks::erc::ErcPanelState::default(),
            sim_ui: SimUiState::default(),
            waveform_ui: WaveformUiState::default(),
            cached_revision: None,
            pending_fit: true,
            refit_on_viewport_change: true,
            fitted_canvas_size: None,
        };

        let old_index = self.active_tab;
        self.change_panels(PanelLayout::show_documents);
        let parked = self.swap_active_tab(incoming);
        self.waveform_ui.apply_sidebar_default(self.waveform_mode());
        if let Some(old_slot) = self.tabs.get_mut(old_index) {
            *old_slot = TabSlot::Inactive(Box::new(parked));
        }
        self.tabs.push(TabSlot::Active { id: new_id });
        self.active_tab = self.tabs.len().saturating_sub(1);
        self.view = AppView::Workspace;
        self.reset_transient_state();
        self.inspector_draft_key = None;
        self.sync_from_revision();
        new_id
    }

    /// Swap `incoming` into the active fields of `self` and return the previously active tab.
    fn swap_active_tab(&mut self, incoming: WorkspaceTab) -> WorkspaceTab {
        let parked = WorkspaceTab {
            id: mem::replace(&mut self.active_tab_id, incoming.id),
            session: mem::replace(&mut self.session, incoming.session),
            source_path: mem::replace(&mut self.source_path, incoming.source_path),
            saved_cursor: mem::replace(&mut self.saved_cursor, incoming.saved_cursor),
            camera: mem::replace(&mut self.camera, incoming.camera),
            connectivity: mem::replace(&mut self.connectivity, incoming.connectivity),
            selected_net: mem::replace(&mut self.selected_net, incoming.selected_net),
            inspected_net: mem::replace(&mut self.inspected_net, incoming.inspected_net),
            netlist_preview: mem::replace(&mut self.netlist_preview, incoming.netlist_preview),
            erc_panel: mem::replace(&mut self.erc_panel, incoming.erc_panel),
            sim_ui: mem::replace(&mut self.sim_ui, incoming.sim_ui),
            waveform_ui: mem::replace(&mut self.waveform_ui, incoming.waveform_ui),
            cached_revision: mem::replace(&mut self.cached_revision, incoming.cached_revision),
            pending_fit: mem::replace(&mut self.pending_fit, incoming.pending_fit),
            refit_on_viewport_change: mem::replace(
                &mut self.refit_on_viewport_change,
                incoming.refit_on_viewport_change,
            ),
            fitted_canvas_size: mem::replace(
                &mut self.fitted_canvas_size,
                incoming.fitted_canvas_size,
            ),
        };
        self.sync_window_cover();
        parked
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_core::Point;

    use super::*;

    #[test]
    fn infers_export_format_and_netlist_filenames() {
        assert_eq!(infer_export_format("amp.sch"), "xschem");
        assert_eq!(infer_export_format("/tmp/RES.SYM"), "xschem");
        assert_eq!(infer_export_format("amp.fsch"), "native");
        assert_eq!(infer_export_format("res.fsym"), "native");
        assert_eq!(
            suggested_netlist_name(Some("dir/rc_lowpass.fsch"), NetlistExportFormat::Spice),
            "rc_lowpass.cir"
        );
        assert_eq!(
            suggested_netlist_name(Some("dir/rc_lowpass.fsch"), NetlistExportFormat::Verilog),
            "rc_lowpass.v"
        );
        assert_eq!(
            suggested_netlist_name(Some("dir/rc_lowpass.fsch"), NetlistExportFormat::Vhdl),
            "rc_lowpass.vhdl"
        );
        assert_eq!(
            suggested_netlist_name(None, NetlistExportFormat::Spice),
            "design.cir"
        );
        assert_eq!(file_name_from_path("/a/b/top.sch"), "top.sch");
    }

    #[test]
    fn tabs_preserve_independent_sessions_cameras_and_dirty_state() {
        let mut ui = FerroSchemUi::new();
        let tab1_id = ui.active_tab_id();
        assert_eq!(ui.tab_count(), 1);
        assert!(!ui.is_active_dirty());

        ui.camera.pan_by_screen(Point::new(42.0, -18.0));
        let tab1_offset = ui.camera.offset;
        ui.set_active_source_path(Some("/tmp/sample.fsch".to_owned()));

        let tab2_id = ui.open_new_tab();
        assert_ne!(tab1_id, tab2_id);
        assert_eq!(ui.tab_count(), 2);
        assert_eq!(ui.active_tab_index(), 1);
        assert!(!ui.is_active_dirty());

        // Edit tab 2 -> dirty becomes true; tab 1 stays clean.
        ui.commit_wire(
            Point::new(0.0, 0.0),
            Point::new(40.0, 0.0),
            crate::app::types::WireElbowMode::HorizontalFirst,
        );
        assert!(ui.is_active_dirty());
        let summaries = ui.tab_summaries();
        assert_eq!(summaries.len(), 2);
        assert!(!summaries[0].dirty);
        assert!(summaries[1].dirty);

        // Save As intent when source_path is None; SaveFile once saved with path.
        ui.request_save();
        assert!(matches!(
            ui.drain_platform_requests().as_slice(),
            [PlatformRequest::SaveFileAsDialog { tab_id, .. }] if *tab_id == tab2_id
        ));
        assert!(ui.mark_tab_saved(tab2_id, Some("/tmp/new_design.sch".to_owned())));
        assert!(!ui.is_active_dirty());
        assert_eq!(ui.session.document_name.as_deref(), Some("new_design.sch"));

        // Switch back to tab 1 -> camera and source_path restored verbatim.
        assert!(ui.switch_tab(0));
        assert_eq!(ui.active_tab_id(), tab1_id);
        assert!((ui.camera.offset.x - tab1_offset.x).abs() < 1e-6);
        assert_eq!(ui.source_path.as_deref(), Some("/tmp/sample.fsch"));

        // Request Save on tab 1 emits direct SaveFile with native format.
        ui.request_save();
        let reqs = ui.drain_platform_requests();
        assert!(matches!(
            reqs.as_slice(),
            [PlatformRequest::SaveFile { tab_id, path, format, text }]
                if *tab_id == tab1_id
                    && path == "/tmp/sample.fsch"
                    && format == "native"
                    && text.contains("ferroschem_sch")
        ));

        // Closing active tab switches cleanly to remaining tab; closing last tab resets to blank.
        assert!(ui.close_tab(0));
        assert_eq!(ui.tab_count(), 1);
        assert_eq!(ui.active_tab_id(), tab2_id);
        assert!(ui.close_tab(0));
        assert_eq!(ui.tab_count(), 1);
        assert_eq!(ui.session.document_name.as_deref(), Some("Untitled.fsch"));
    }
}
