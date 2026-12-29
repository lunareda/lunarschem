// SPDX-License-Identifier: GPL-3.0-or-later
//! Engine (layer L2): the single command surface used by the UI, CLI, MCP
//! server, scripts and the built-in assistant.
//!
//! Command ids are our own dotted lower-case names: `<area>.<thing>[.<variant>]`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

// The folders are private; every module keeps its path through these re-exports.
pub mod app_update;
pub mod base64;
mod changes;
mod commands;
mod documents;
mod editing;
pub mod library;
mod select;
mod simulation;
mod verification;

use changes::{assistant, history};
pub use changes::{diff, review};
use commands::{host, long_run, registry};
use documents::{project, sheet, workspace};
use editing::{
    edit, edit_clipboard, edit_gfx, edit_instance, edit_sym, edit_transform, make_symbol,
    wire_route,
};
use select::{highlight, search, selection};
use simulation::sim;
use verification::{check_run, cross_probe, layout, lvs, pex, remote, verify};

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use lunarschem_core::{Document, Point, Properties, Schematic};
use lunarschem_render::MemoryLibrary;
pub use lunarschem_sim::MAX_EXTRA_FILE_BYTES;
use lunarschem_sim::{AnalysisConfig, CornerSpec, SimBackend};
use lunarwave::WaveformDataset;
use serde_json::Value;

pub use assistant::{assistant_param_refusal, command_edits, is_assistant_allowed_command};
pub use check_run::{STEPPED_CHECKS, VerifyDone, VerifyRun};
pub use cross_probe::CrossProbe;
pub use diff::{
    DocumentDiff, GraphicMod, GraphicSummary, InstanceMod, InstanceSummary, PinMod, PinSummary,
    PropChange, WireMod, WireSummary, compute_document_diff,
};
pub use edit_clipboard::{MAX_CLIPBOARD_BYTES, document_snippet_anchor, parse_clipboard_snippet};
pub use edit_transform::{
    RubberbandMode, compose_group_transform, default_selection_pivot, preview_rubberband_wires,
};
pub use highlight::HIGHLIGHT_PALETTE_LEN;
pub use history::{
    ArchivedBranch, DEFAULT_SAVED_BYTES, DEFAULT_SAVED_ENTRIES, EntryId, History, HistoryEntry,
    MAX_HISTORY_ENTRIES, MAX_HISTORY_OBJECTS, text_fingerprint,
};
pub use host::HostRequest;
pub use layout::given::{is_text_layout, placed_magic_cells};
pub use layout::{
    LoadedLayout,
    edit::{LayoutCopy, LayoutMatch, LayoutProposal, SavedLayout},
};
pub use library::{
    CatalogEntry, LibraryInfo, LibraryKind, LibraryProvider, PdkEnvironment, PdkPackSpec,
    PdkPackStatus, STARTER_LIBRARY_NAME, SessionResolver, UnpackedPdkPack, builtin_fundamentals,
    builtin_pdk_packs, find_pdk_pack, is_builtin_path, starter_model_text, starter_symbol_id,
    unpack_pdk_pack_zip,
};
#[cfg(not(target_arch = "wasm32"))]
pub use library::{NativeLibraryProvider, downloaded_pdk_packs};
pub use long_run::{LongDone, LongRun};
pub use lunarlayout_verify::FileStamp;
pub use lunarschem_core::{
    expand_generator_ref, is_generator_ref, parse_generator_ref, static_symbol_ref,
};
pub use lunarschem_format::text_to_write;
pub use lunarschem_netlist::{
    ConnectivityDiagnostic, ErcIssue, ErcReport, ErcSeverity, expand_label,
};
pub use make_symbol::{
    GeneratedSymbolResult, MakeSymbolOptions, PinLayoutMode, generate_symbol_from_schematic,
};
pub use registry::{CommandMeta, command_catalog, needs_sheets_below};
pub use remote::{MAX_REMOTE_LAYOUT_BYTES, RemoteRun, answer_remote_check};
pub use review::{BatchStep, MAX_STAGED_PROPOSALS, StagedProposal};
pub use search::FindMatch;
pub use selection::{SelectionMode, SelectionSet};
pub use sim::{
    LEFT_OUT, NET_SHORT, PDK_NOT_FOUND, STAND_IN, describe_connectivity, outside_include_warnings,
    parts_left_out,
};
pub use simulation::corner_part::{NO_MODELS, place_corner_part};
pub use simulation::cosim::{
    build_cosim_deck, finish_cosim_deck, logic_family, merge_digital_waveform,
};
pub use simulation::hdl_drawing::DRAWN_FROM;
pub use simulation::hdl_schematic::HdlBlock;
pub use simulation::hdl_sources::SourceChange;
pub use simulation::one_way::{
    MAX_ONE_WAY_POINTS, MAX_ONE_WAY_SOURCES, OneWayReport, one_way_deck,
};
pub use simulation::sheet_signals::SheetSignals;
pub use simulation::sim_run::SimulatedAt;
pub use simulation::wave_load::{MAX_WAVE_FILE_BYTES, WaveFormat, is_empty_dump};
pub use simulation::with_layouts::{Circuit, LayoutCell, SimulatedCircuit, UsedLayout};
pub use verification::cells::{
    answer_remote_cells, remote_cells_request, take_remote_cell, take_remote_libraries,
};
#[cfg(not(target_arch = "wasm32"))]
pub use verification::native_tools::{find_layout_tool, native_tool_host};
pub use wire_route::{Obstacles, WireElbowMode};
pub use workspace::{WorkspaceState, tools_status};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("unknown command: {0}")]
    UnknownCommand(String),
    #[error("invalid parameters: {0}")]
    InvalidParams(String),
    #[error("format error: {0}")]
    Format(#[from] lunarschem_format::FormatError),
    #[error("netlist error: {0}")]
    Netlist(#[from] lunarschem_netlist::NetlistError),
    #[error("render error: {0}")]
    Render(#[from] lunarschem_render::RenderError),
    #[error("script error: {0}")]
    Script(#[from] lunarschem_script::ScriptError),
    #[error("simulation error: {0}")]
    Sim(#[from] lunarschem_sim::SimError),
    #[error("layout error: {0}")]
    Verify(#[from] lunarlayout_verify::VerifyError),
    #[error("layout error: {0}")]
    LayoutEdit(#[from] lunarlayout_engine::EditError),
    #[error("waveform error: {0}")]
    Waveform(#[from] lunarwave::WaveformError),
    #[error("HDL: {0}")]
    Hdl(#[from] lunarschem_hdl::HdlError),
    #[error("cannot read the waveform file: {0}")]
    WaveFile(String),
    #[error("model file: {0}")]
    Model(#[from] lunarschem_sim::extmodel::ModelError),
    #[error("workspace: {0}")]
    Workspace(#[from] lunarschem_script::WorkspaceError),
}

/// An open design, its symbol/subcircuit library, canonical selection, undo history,
/// active hierarchy stack, review-before-apply proposal queue, and simulation state.
#[derive(Debug)]
pub struct Session {
    pub document: Document,
    pub document_name: Option<String>,
    /// The file each subcircuit sheet was loaded from, by the name the
    /// hierarchy uses for it. Kept by the host that read the files, which saves
    /// an edited sheet back to the same file; no command reads or sets it.
    pub sheet_sources: BTreeMap<String, String>,
    /// What the files of this design looked like when they were last read or written, by path, so
    /// that a save does not replace what another program wrote since. Kept by the host, as above.
    pub known_files: BTreeMap<String, FileStamp>,
    pub library: MemoryLibrary,
    external_symbols: MemoryLibrary,
    /// Symbols in the project's folders that may not be loaded (`library/folder_symbols.rs`).
    folder_symbols: BTreeMap<String, lunarschem_core::Symbol>,
    generator_scripts: BTreeMap<String, String>,
    library_provider: Option<Arc<dyn LibraryProvider>>,
    pub selection: SelectionSet,
    pub grid_spacing: f64,
    pub snap_to_grid: bool,
    /// Draw helper blocks such as PDK corner selectors as compact badges (ADR 0033);
    /// `None` until `view.compact_helpers` sets it, so a host can give a new session its default.
    compact_helpers: Option<bool>,
    clipboard: Option<String>,
    highlighted_nets: BTreeMap<String, u8>,
    next_highlight_color: u8,
    history: History,
    hierarchy_stack: Vec<sheet::HierarchyEntry>,
    /// Library keys of child sheets left by ascending with edits that are in
    /// no file yet (`sheet/sheet_files.rs`).
    unsaved_sheets: BTreeSet<String>,
    /// The entry at which the shown child sheet matched its file.
    sheet_saved: Option<history::EntryId>,
    /// How many times a child sheet was left with edits, for [`Session::is_sim_stale`].
    child_sheet_edits: u64,
    revision: u64,
    document_revision: u64,
    document_generation: u64,
    in_batch: bool,
    in_script: bool,
    ai_review_before_apply: bool,
    proposals: VecDeque<StagedProposal>,
    next_proposal_id: u64,
    sim_config: AnalysisConfig,
    sim_corners: Vec<CornerSpec>,
    /// Shared, so that drawing it does not copy every sample.
    sim_dataset: Option<std::sync::Arc<WaveformDataset>>,
    sim_last_deck: Option<String>,
    /// What the SPICE netlister did for the HDL blocks of the last prepared deck.
    sim_cosim: lunarschem_netlist::CosimReport,
    /// The parts of the last prepared deck that are not on the chip, by cell.
    sim_off_chip: BTreeMap<String, Vec<String>>,
    /// The circuit of the loaded results, and of the decks an app was last given to run.
    sim_circuit: SimulatedCircuit,
    prepared_circuit: SimulatedCircuit,
    /// Layouts that the app has open, and what was extracted (`simulation/with_layouts.rs`).
    lent_layouts: Vec<LoadedLayout>,
    extractions: Vec<simulation::with_layouts::Extraction>,
    sim_last_log: Option<String>,
    sim_last_raw_bytes: Option<Vec<u8>>,
    sim_document_revision: Option<u64>,
    /// Where the loaded results were made, so that moving through the hierarchy keeps them.
    sim_mark: Option<sheet::SimMark>,
    /// The loaded results are still arriving (`sim_live.rs`).
    sim_live: bool,
    sim_backend: Option<Arc<dyn SimBackend>>,
    script_runtime: lunarschem_script::ScriptRuntime,
    /// The open workspace (`documents/workspace.rs`).
    workspace: Option<workspace::WorkspaceState>,
    /// Files and tools for `layout.*` and `verify.*`.
    tool_host: Option<Arc<dyn lunarlayout_verify::ToolHost>>,
    /// Cells of other files for the layout editor (`verification/cells.rs`).
    cell_source: verification::cells::CellSource,
    layout: Option<LoadedLayout>,
    layout_changed: bool,
    verify_log: Option<String>,
    layout_netlist: Option<String>,
    /// The last extraction, for `verify.pex.decks`.
    last_pex: Option<lunarlayout_verify::PexReport>,
    /// The Verilog and VHDL sources that the app has open (`simulation/hdl_sources.rs`).
    lent_sources: simulation::hdl_sources::LentSources,
    /// Work left for the host, such as a layout reset (`host.rs`).
    host_requests: Vec<HostRequest>,
    /// Model downloads waiting on the user or the host (`library/fetch.rs`).
    model_fetch: library::fetch::ModelFetchState,
    /// The app's update state, shared by every tab (`app_update.rs`).
    app_updates: app_update::AppUpdates,
    /// The digital simulators `hdl.*` runs (`simulation/hdl_run.rs`).
    hdl_backends: Vec<Arc<dyn lunarschem_hdl::HdlBackend>>,
    hdl_last_run: Option<Value>,
    /// The waveform of the last testbench run, which a one-way analog run replays.
    hdl_last_wave: Option<WaveformDataset>,
    hdl_last_log: Option<String>,
    /// The waveform file of the last run that was asked to keep it.
    hdl_last_dump: Option<Vec<u8>>,
    /// The block of the last `hdl.layout.find` or `hdl.layout.at`.
    hdl_block: Option<simulation::hdl_links::NamedBlock>,
    /// Third-party models imported with `model.import`, by symbol id.
    imported_models: BTreeMap<String, simulation::ext_models::ImportRecord>,
}

impl Default for Session {
    fn default() -> Self {
        let document = Document::Schematic(Schematic::default());
        let selection = SelectionSet::default();
        let initial_entry = HistoryEntry {
            id: EntryId::fresh(),
            label: "Empty".to_owned(),
            command_id: "session.init".to_owned(),
            source: "system".to_owned(),
            diff_summary: "initial".to_owned(),
            bookmark: None,
            is_group: false,
            step_count: 1,
            document: document.clone(),
            document_name: None,
            selection: selection.clone(),
            library_deltas: BTreeMap::new(),
        };
        Self {
            document,
            document_name: None,
            sheet_sources: BTreeMap::new(),
            known_files: BTreeMap::new(),
            library: MemoryLibrary::new(),
            external_symbols: MemoryLibrary::new(),
            folder_symbols: BTreeMap::new(),
            generator_scripts: BTreeMap::new(),
            library_provider: None,
            selection,
            grid_spacing: 10.0,
            snap_to_grid: true,
            compact_helpers: None,
            clipboard: None,
            highlighted_nets: BTreeMap::new(),
            next_highlight_color: 0,
            history: History::new(initial_entry),
            hierarchy_stack: Vec::new(),
            unsaved_sheets: BTreeSet::new(),
            child_sheet_edits: 0,
            sheet_saved: None,
            revision: 0,
            document_revision: 0,
            document_generation: 0,
            in_batch: false,
            in_script: false,
            ai_review_before_apply: true,
            proposals: VecDeque::new(),
            next_proposal_id: 1,
            sim_config: AnalysisConfig::default(),
            sim_corners: Vec::new(),
            sim_dataset: None,
            sim_last_deck: None,
            sim_cosim: lunarschem_netlist::CosimReport::default(),
            sim_off_chip: BTreeMap::new(),
            sim_circuit: SimulatedCircuit::default(),
            prepared_circuit: SimulatedCircuit::default(),
            lent_layouts: Vec::new(),
            extractions: Vec::new(),
            sim_last_log: None,
            sim_last_raw_bytes: None,
            sim_document_revision: None,
            sim_mark: None,
            sim_live: false,
            sim_backend: None,
            script_runtime: lunarschem_script::ScriptRuntime::new(),
            workspace: None,
            tool_host: None,
            cell_source: verification::cells::CellSource::default(),
            layout: None,
            layout_changed: false,
            lent_sources: Default::default(),
            verify_log: None,
            layout_netlist: None,
            last_pex: None,
            host_requests: Vec::new(),
            model_fetch: library::fetch::ModelFetchState::default(),
            app_updates: app_update::AppUpdates::default(),
            hdl_backends: Vec::new(),
            hdl_last_run: None,
            hdl_last_wave: None,
            hdl_last_log: None,
            hdl_last_dump: None,
            hdl_block: None,
            imported_models: BTreeMap::new(),
        }
    }
}

impl Session {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Monotonic counter incremented whenever document, history, library, selection,
    /// proposal queue, or hierarchy changes.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Counts the documents this session has held: bumped by `doc.load` and
    /// `doc.new`, not by edits or by moving through the hierarchy. Work started
    /// on an earlier generation belongs to a document that is gone.
    #[must_use]
    pub const fn document_generation(&self) -> u64 {
        self.document_generation
    }

    /// Monotonic counter incremented only when `document` or active hierarchy changes
    /// (used to detect whether a staged AI proposal has gone stale).
    #[must_use]
    pub const fn document_revision(&self) -> u64 {
        self.document_revision
    }

    /// Whether agent/AI batches are staged for review before applying.
    #[must_use]
    pub const fn ai_review_before_apply(&self) -> bool {
        self.ai_review_before_apply
    }

    /// Pending staged AI edit proposals awaiting approval or rejection.
    #[must_use]
    pub const fn proposals(&self) -> &VecDeque<StagedProposal> {
        &self.proposals
    }

    /// Attach or clear the synchronous simulation backend used by `sim.run`.
    pub fn set_sim_backend(&mut self, backend: Option<Box<dyn SimBackend>>) {
        self.sim_backend = backend.map(Arc::from);
    }

    /// Attach or clear an external component library provider (native PDKs or imported bundles).
    pub fn set_library_provider(&mut self, provider: Option<Arc<dyn LibraryProvider>>) {
        // What the provider before it named, such as a pack that was removed, is no longer there.
        let before = self.pdk_environment().vars;
        self.library_provider = provider;
        self.use_pdk_of_config(&before);
        self.external_symbols = MemoryLibrary::new();
        self.bump_revision();
    }

    /// Set the folders, first to last, where a file that an included cell names
    /// without a full path is looked for.
    pub fn set_include_dirs(&mut self, dirs: Vec<std::path::PathBuf>) {
        self.script_runtime.include_dirs = dirs;
    }

    /// Read-only view of the active canonical [`lunarschem_script::ProjectConfig`].
    #[must_use]
    pub const fn project_config(&self) -> &lunarschem_script::ProjectConfig {
        &self.script_runtime.config
    }

    /// Source file paths loaded into the active [`lunarschem_script::ProjectConfig`].
    #[must_use]
    pub fn project_loaded_sources(&self) -> &[String] {
        &self.script_runtime.loaded_sources
    }

    /// Layered [`lunarschem_core::SymbolResolver`] checking `Project > External (PDK/User) > Built-in Fundamentals`.
    #[must_use]
    pub fn resolver(&self) -> SessionResolver<'_> {
        SessionResolver {
            project: &self.library,
            external: &self.external_symbols,
            builtins: &builtin_fundamentals().memory,
        }
    }

    /// The resolver for drawing, hit tests and selection: it shows helper blocks as compact
    /// badges when `view.compact_helpers` is on (ADR 0033). Netlists and files use
    /// [`Self::resolver`].
    #[must_use]
    pub fn display_resolver(&self) -> lunarschem_core::DisplayResolver<SessionResolver<'_>> {
        lunarschem_core::DisplayResolver {
            inner: self.resolver(),
            compact: self.compact_helpers(),
        }
    }

    /// Whether helper blocks are drawn as compact badges.
    #[must_use]
    pub fn compact_helpers(&self) -> bool {
        self.compact_helpers.unwrap_or(false)
    }

    /// The compact badge setting if `view.compact_helpers` has set it on this session.
    #[must_use]
    pub const fn compact_helpers_setting(&self) -> Option<bool> {
        self.compact_helpers
    }

    /// Merge PDK environment variables into the active `ScriptRuntime` (e.g. from `sim-bridge`
    /// `/health` or host configuration) and bump revision so netlists re-evaluate.
    pub fn sync_pdk_vars(&mut self, vars: &BTreeMap<String, String>, override_existing: bool) {
        if vars.is_empty() {
            return;
        }
        self.script_runtime.sync_pdk_vars(vars, override_existing);
        self.bump_revision();
    }

    /// Materialize a lazy external symbol from the attached [`LibraryProvider`] into
    /// `external_symbols` if not already resolved by project, cache, or built-ins.
    pub fn ensure_symbol_loaded(&mut self, sym_ref: &str) -> bool {
        // A PDK file that only shares a built-in's file name does not stand in for it.
        let named = is_builtin_path(sym_ref);
        let held = |layer: &lunarschem_core::MemoryLibrary| {
            if named {
                layer.contains_symbol_path(sym_ref)
            } else {
                layer.contains_symbol(sym_ref)
            }
        };
        if held(&self.library) || held(&self.external_symbols) {
            return true;
        }
        if self.load_folder_symbol(sym_ref) {
            return true;
        }
        if let Some(provider) = &self.library_provider
            && let Ok(Some((canonical_key, sym))) = provider.load_symbol(sym_ref)
            && (!named || lunarschem_core::same_ref_path(&canonical_key, sym_ref))
        {
            self.external_symbols.insert_symbol(canonical_key, sym);
            return true;
        }
        library::builtin_answers(&builtin_fundamentals().memory, sym_ref)
    }

    /// Materialize a lazy external subcircuit schematic from the attached [`LibraryProvider`]
    /// into `external_symbols` if not already loaded in `project` or `external_symbols`.
    pub fn ensure_schematic_loaded(&mut self, schematic_ref: &str) -> bool {
        if schematic_ref.trim().is_empty() {
            return false;
        }
        let named = is_builtin_path(schematic_ref);
        let held = |layer: &lunarschem_core::MemoryLibrary| {
            if named {
                layer.contains_schematic_path(schematic_ref)
            } else {
                layer.contains_schematic(schematic_ref)
            }
        };
        if held(&self.library) || held(&self.external_symbols) {
            return true;
        }
        if let Some(provider) = &self.library_provider
            && let Ok(Some((canonical_key, sch))) = provider.load_schematic(schematic_ref)
            && (!named || lunarschem_core::same_ref_path(&canonical_key, schematic_ref))
        {
            self.external_symbols.insert_schematic(canonical_key, sch);
            return true;
        }
        false
    }

    /// Materialize the symbol and any matching subcircuit schematic for one placed instance.
    pub(crate) fn ensure_instance_subcircuit_loaded(
        &mut self,
        inst_symbol: &str,
        inst_props: &lunarschem_core::Properties,
        attempted_schs: &mut BTreeSet<String>,
    ) -> bool {
        let mut loaded_any = false;
        for candidate in self.subcircuit_candidates(inst_symbol, inst_props) {
            if attempted_schs.insert(candidate.clone()) && self.ensure_schematic_loaded(&candidate)
            {
                loaded_any = true;
            }
        }
        loaded_any
    }

    /// Ensure all symbols and subcircuit schematics referenced by the active schematic and any
    /// loaded subcircuit sheets are materialized from the attached [`LibraryProvider`], and
    /// evaluate any `*.tcl(@param)` generator symbols.
    pub(crate) fn ensure_all_sheet_symbols_loaded(&mut self) {
        const MAX_LAZY_SHEET_SYMBOLS: usize = 4_096;
        const MAX_HIERARCHY_PASSES: usize = 16;
        if self.library_provider.is_some() {
            let mut attempted_syms = BTreeSet::new();
            let mut attempted_schs = BTreeSet::new();
            for _pass in 0..MAX_HIERARCHY_PASSES {
                let mut pending_insts: Vec<(String, lunarschem_core::Properties)> = Vec::new();
                if let Some(sch) = self.document.as_schematic() {
                    for inst in &sch.instances {
                        if pending_insts.len() >= MAX_LAZY_SHEET_SYMBOLS {
                            break;
                        }
                        if inst.embedded_symbol.is_none()
                            && !lunarschem_core::is_generator_ref(&inst.symbol)
                        {
                            pending_insts.push((inst.symbol.clone(), inst.props.clone()));
                        }
                    }
                }
                for (_, sub_sch) in self.library.schematics() {
                    for inst in &sub_sch.instances {
                        if pending_insts.len() >= MAX_LAZY_SHEET_SYMBOLS {
                            break;
                        }
                        if inst.embedded_symbol.is_none()
                            && !lunarschem_core::is_generator_ref(&inst.symbol)
                        {
                            pending_insts.push((inst.symbol.clone(), inst.props.clone()));
                        }
                    }
                }
                for (_, sub_sch) in self.external_symbols.schematics() {
                    for inst in &sub_sch.instances {
                        if pending_insts.len() >= MAX_LAZY_SHEET_SYMBOLS {
                            break;
                        }
                        if inst.embedded_symbol.is_none()
                            && !lunarschem_core::is_generator_ref(&inst.symbol)
                        {
                            pending_insts.push((inst.symbol.clone(), inst.props.clone()));
                        }
                    }
                }

                let mut loaded_this_pass = false;
                for (sym_ref, props) in pending_insts {
                    if attempted_syms.insert(sym_ref.clone()) && self.ensure_symbol_loaded(&sym_ref)
                    {
                        loaded_this_pass = true;
                    }
                    if self.ensure_instance_subcircuit_loaded(&sym_ref, &props, &mut attempted_schs)
                    {
                        loaded_this_pass = true;
                    }
                }
                if !loaded_this_pass {
                    break;
                }
            }
        }
        self.materialize_generator_symbols();
    }

    pub(crate) fn materialize_generator_symbols(&mut self) {
        const MAX_GENERATOR_INVOCATIONS: usize = 512;
        let mut pending: Vec<(String, lunarschem_core::Properties)> = Vec::new();
        if let Some(sch) = self.document.as_schematic() {
            for inst in &sch.instances {
                if inst.embedded_symbol.is_none() && lunarschem_core::is_generator_ref(&inst.symbol)
                {
                    pending.push((inst.symbol.clone(), inst.props.clone()));
                }
            }
        }
        for (_, sub_sch) in self.library.schematics() {
            for inst in &sub_sch.instances {
                if inst.embedded_symbol.is_none() && lunarschem_core::is_generator_ref(&inst.symbol)
                {
                    pending.push((inst.symbol.clone(), inst.props.clone()));
                }
            }
        }
        for (_, sub_sch) in self.external_symbols.schematics() {
            for inst in &sub_sch.instances {
                if inst.embedded_symbol.is_none() && lunarschem_core::is_generator_ref(&inst.symbol)
                {
                    pending.push((inst.symbol.clone(), inst.props.clone()));
                }
            }
        }
        if pending.is_empty() {
            return;
        }

        let mut invocations = 0usize;
        let hier_path = self.hier_path();
        for (sym_ref, props) in pending {
            if invocations >= MAX_GENERATOR_INVOCATIONS {
                break;
            }
            let Some(expanded_ref) = lunarschem_core::expand_generator_ref(&sym_ref, &props) else {
                continue;
            };
            if self.library.contains_symbol(&expanded_ref)
                || self.external_symbols.contains_symbol(&expanded_ref)
            {
                continue;
            }
            let Some((script_path, args)) = lunarschem_core::parse_generator_ref(&expanded_ref)
            else {
                continue;
            };
            if script_path.split('/').any(|seg| seg == "..") {
                continue;
            }
            let Some(script_source) = self.resolve_generator_script(&script_path) else {
                continue;
            };
            invocations += 1;
            let vfs = self.sheet_vfs();
            let mut host = crate::project::SessionScriptHost::new(
                hier_path.clone(),
                self.sim_dataset.as_deref(),
            );
            let stdout = {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let fb = lunarschem_script::NativeTclFallbackHost::default();
                    self.script_runtime.eval_generator_script_with_fallback(
                        &script_path,
                        &script_source,
                        &args,
                        &vfs,
                        &mut host,
                        Some(&fb),
                    )
                }
                #[cfg(target_arch = "wasm32")]
                {
                    self.script_runtime.eval_generator_script(
                        &script_path,
                        &script_source,
                        &args,
                        &vfs,
                        &mut host,
                    )
                }
            };
            let Ok(sym_text) = stdout else {
                continue;
            };
            if let Ok(sym) = lunarschem_format::parse_symbol(&sym_text) {
                self.external_symbols.insert_symbol(expanded_ref, sym);
            }
        }
    }

    fn resolve_generator_script(&self, script_ref: &str) -> Option<String> {
        let norm = script_ref.trim().replace('\\', "/");
        let clean = norm.strip_prefix("./").unwrap_or(&norm);
        if let Some(src) = self.generator_scripts.get(clean) {
            return Some(src.clone());
        }
        let target_base = clean.rsplit('/').next().unwrap_or(clean);
        for (k, v) in &self.generator_scripts {
            let key_base = k.rsplit('/').next().unwrap_or(k);
            if key_base == target_base {
                return Some(v.clone());
            }
        }
        if let Some(provider) = &self.library_provider
            && let Ok(Some((_, src))) = provider.load_script(clean)
        {
            return Some(src);
        }
        None
    }

    /// Active PDK environment variables and SPICE model directories from the attached provider.
    #[must_use]
    pub fn pdk_environment(&self) -> PdkEnvironment {
        let found = self
            .library_provider
            .as_deref()
            .map_or_else(PdkEnvironment::default, LibraryProvider::pdk_environment);
        match self.script_runtime.config.pdk.name.as_deref() {
            Some(name) if !name.trim().is_empty() => found.for_pdk(name),
            _ => found,
        }
    }

    /// Take the variables of the PDK that the project config names, now that it has changed.
    /// `before` are those from before the change; one that the project set itself stays.
    pub(crate) fn use_pdk_of_config(&mut self, before: &BTreeMap<String, String>) {
        self.script_runtime.forget_pdk_vars(before);
        let now = self.pdk_environment().vars;
        self.script_runtime.sync_pdk_vars(&now, false);
    }

    /// Read-only view of the active simulation analysis configuration.
    #[must_use]
    pub const fn sim_config(&self) -> &AnalysisConfig {
        &self.sim_config
    }

    /// Read-only view of the configured PVT / sweep corners.
    #[must_use]
    pub fn sim_corners(&self) -> &[CornerSpec] {
        &self.sim_corners
    }

    /// Read-only view of the latest loaded simulation [`WaveformDataset`].
    #[must_use]
    pub fn sim_dataset(&self) -> Option<&WaveformDataset> {
        self.sim_dataset.as_deref()
    }

    /// The results of [`Session::sim_dataset`] to keep without copying them.
    #[must_use]
    pub fn sim_dataset_shared(&self) -> Option<std::sync::Arc<WaveformDataset>> {
        self.sim_dataset.clone()
    }

    /// Read-only view of the simulator stdout/stderr log from the latest run or `.raw` load.
    #[must_use]
    pub fn sim_last_log(&self) -> Option<&str> {
        self.sim_last_log.as_deref()
    }

    /// Keep the output of a run that failed, so the log view shows why.
    pub fn record_failed_run_log(&mut self, log: String) {
        self.sim_last_log = Some(log);
    }

    /// Read-only view of the SPICE deck prepared/executed by the latest simulation run.
    #[must_use]
    pub fn sim_last_deck(&self) -> Option<&str> {
        self.sim_last_deck.as_deref()
    }

    /// Read-only view of the raw `.raw` bytes produced or loaded in the latest simulation.
    #[must_use]
    pub fn sim_last_raw_bytes(&self) -> Option<&[u8]> {
        self.sim_last_raw_bytes.as_deref()
    }

    /// Return `true` when a simulation dataset is loaded and the document was edited afterwards.
    /// Moving down into a subcircuit and back up is not an edit: the results stay fresh while
    /// every sheet open for the run still stands where it stood and every sheet opened since
    /// is unedited.
    #[must_use]
    pub fn is_sim_stale(&self) -> bool {
        if self.sim_dataset.is_none() {
            return false;
        }
        if self.sim_document_revision == Some(self.document_revision) {
            return false;
        }
        self.sim_mark
            .as_ref()
            .is_none_or(|mark| !self.matches_sim_mark(mark))
    }

    pub(crate) fn mark_sim_fresh(&mut self) {
        self.sim_document_revision = Some(self.document_revision());
        self.sim_mark = Some(self.current_sim_mark());
    }

    pub(crate) const fn bump_revision(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }

    pub(crate) const fn bump_document_revision(&mut self) {
        self.document_revision = self.document_revision.saturating_add(1);
        self.revision = self.revision.saturating_add(1);
    }

    pub(crate) fn commit_edit(
        &mut self,
        label: impl Into<String>,
        command_id: impl Into<String>,
        is_group: bool,
        step_count: usize,
    ) {
        if !self.in_batch {
            self.record_history(label, command_id, is_group, step_count);
        }
    }

    pub(crate) fn snap_point(&self, pt: Point, snap: bool) -> Result<Point, EngineError> {
        if !pt.is_finite() {
            return Err(EngineError::InvalidParams(
                "point coordinates must be finite".into(),
            ));
        }
        if snap {
            pt.snap_to_grid(self.grid_spacing).ok_or_else(|| {
                EngineError::InvalidParams("failed to snap point to grid spacing".into())
            })
        } else {
            Ok(Point::new(
                if pt.x == 0.0 { 0.0 } else { pt.x },
                if pt.y == 0.0 { 0.0 } else { pt.y },
            ))
        }
    }

    /// Read-only view of the active sheet's bounded undo/history timeline.
    #[must_use]
    pub const fn history(&self) -> &History {
        &self.history
    }

    /// Return the active hierarchy path (e.g. `""` at root, `"x1."` inside `x1`).
    #[must_use]
    pub fn hier_path(&self) -> String {
        let mut out = String::new();
        for entry in &self.hierarchy_stack {
            out.push_str(&entry.instance_name);
            out.push('.');
        }
        out
    }

    /// Run a command by id with JSON parameters. Never opens a dialog.
    pub fn execute(&mut self, id: &str, params: &Value) -> Result<Value, EngineError> {
        match id {
            "cmd.list" => Ok(self.cmd_list()),
            "sch.wire.count" => {
                let count = self
                    .document
                    .as_schematic()
                    .map_or(0, |sch| sch.wires.len());
                Ok(Value::from(count))
            }
            "sch.wire.add" => self.cmd_sch_wire_add(params),
            "sch.wire.move" => self.cmd_sch_wire_move(params),
            "sch.wire.delete" => self.cmd_sch_wire_delete(params),
            "sch.wire.label" => self.cmd_sch_wire_label(params),
            "sch.instance.place" => self.cmd_sch_instance_place(params),
            "sch.instance.move" => self.cmd_sch_instance_move(params),
            "sch.instance.rotate" => self.cmd_sch_instance_rotate(params),
            "sch.instance.flip" => self.cmd_sch_instance_flip(params),
            "sch.instance.delete" => self.cmd_sch_instance_delete(params),
            "sch.subcircuit.make" => self.cmd_sch_subcircuit_make(params),
            "sch.subcircuit.dissolve" => self.cmd_sch_subcircuit_dissolve(params),
            "sch.instance.move_label" => self.cmd_sch_instance_move_label(params),
            "sch.instance.reset_labels" => self.cmd_sch_instance_reset_labels(params),
            "sch.instance.set_label_visibility" => {
                self.cmd_sch_instance_set_label_visibility(params)
            }
            "sch.prop.set" => self.cmd_sch_prop_set(params),
            "sch.prop.remove" => self.cmd_sch_prop_remove(params),
            "gfx.line.add" => self.cmd_gfx_line_add(params),
            "gfx.line.update" => self.cmd_gfx_line_update(params),
            "gfx.line.delete" => self.cmd_gfx_line_delete(params),
            "gfx.rect.add" => self.cmd_gfx_rect_add(params),
            "gfx.rect.update" => self.cmd_gfx_rect_update(params),
            "gfx.rect.delete" => self.cmd_gfx_rect_delete(params),
            "gfx.arc.add" => self.cmd_gfx_arc_add(params),
            "gfx.arc.update" => self.cmd_gfx_arc_update(params),
            "gfx.arc.delete" => self.cmd_gfx_arc_delete(params),
            "gfx.polygon.add" => self.cmd_gfx_polygon_add(params),
            "gfx.polygon.update" => self.cmd_gfx_polygon_update(params),
            "gfx.polygon.delete" => self.cmd_gfx_polygon_delete(params),
            "gfx.text.add" => self.cmd_gfx_text_add(params),
            "gfx.text.update" => self.cmd_gfx_text_update(params),
            "gfx.text.delete" => self.cmd_gfx_text_delete(params),
            "sym.pin.add" => self.cmd_sym_pin_add(params),
            "sym.pin.update" => self.cmd_sym_pin_update(params),
            "sym.pin.move" => self.cmd_sym_pin_move(params),
            "sym.pin.delete" => self.cmd_sym_pin_delete(params),
            "sym.pin.reorder" => self.cmd_sym_pin_reorder(params),
            "sym.generate_from_schematic" => self.cmd_sym_generate_from_schematic(params),
            "doc.new" => self.cmd_doc_new(params),
            "doc.load" => self.cmd_doc_load(params),
            "doc.netlist_block.set" => self.cmd_doc_netlist_block_set(params),
            "doc.netlist_block.remove" => self.cmd_doc_netlist_block_remove(params),
            "doc.export" => self.cmd_doc_export(params),
            "doc.export_xschem" => self.cmd_doc_export_xschem(),
            "doc.grid.set" => self.cmd_doc_grid_set(params),
            "doc.find" => self.cmd_doc_find(params),
            "doc.replace" => self.cmd_doc_replace(params),
            "doc.referenced_symbols" => Ok(self.cmd_doc_referenced_symbols()),
            "doc.instances" => Ok(self.cmd_doc_instances()),
            "doc.sheets.unsaved" => Ok(self.cmd_doc_sheets_unsaved()),
            "doc.sheets.mark_saved" => self.cmd_doc_sheets_mark_saved(params),
            "doc.subcircuit_refs" => Ok(self.cmd_doc_subcircuit_refs()),
            "lib.register_symbol" => self.cmd_lib_register_symbol(params),
            "lib.register_schematic" => self.cmd_lib_register_schematic(params),
            "lib.register_generator" => self.cmd_lib_register_generator(params),
            "lib.list" => self.cmd_lib_list(params),
            "lib.search" => self.cmd_lib_search(params),
            "lib.inspect" => self.cmd_lib_inspect(params),
            "hier.descend" => self.cmd_hier_descend(params),
            "hier.ascend" => self.cmd_hier_ascend(),
            "hier.navigate" => self.cmd_hier_navigate(params),
            "net.list" => self.cmd_net_list(),
            "net.inspect" => self.cmd_net_inspect(params),
            "net.highlight.add" => self.cmd_net_highlight_add(params),
            "net.highlight.remove" => self.cmd_net_highlight_remove(params),
            "net.highlight.clear" => Ok(self.cmd_net_highlight_clear()),
            "net.highlight.list" => Ok(self.cmd_net_highlight_list()),
            "net.highlight.boundary" => self.cmd_net_highlight_boundary(),
            "netlist.spice" => self.cmd_netlist_spice_for_export(params),
            "netlist.verilog" => self.cmd_netlist_verilog(params),
            "netlist.vhdl" => self.cmd_netlist_vhdl(params),
            "erc.run" => self.cmd_erc_run(params),
            "view.render" => self.cmd_view_render(params),
            "view.compact_helpers" => self.cmd_view_compact_helpers(params),
            "ui.layout.reset" => Ok(self.cmd_ui_layout_reset()),
            "sel.get" => Ok(self.cmd_sel_get()),
            "sel.set" => self.cmd_sel_set(params),
            "sel.clear" => Ok(self.cmd_sel_clear()),
            "sel.all" => Ok(self.cmd_sel_all()),
            "sel.box" => self.cmd_sel_box(params),
            "edit.copy" => self.cmd_edit_copy(),
            "edit.cut" => self.cmd_edit_cut(),
            "edit.paste" => self.cmd_edit_paste(params),
            "edit.duplicate" => self.cmd_edit_duplicate(params),
            "edit.rotate" => self.cmd_edit_rotate(params),
            "edit.flip" => self.cmd_edit_flip(params),
            "edit.delete" => self.cmd_edit_delete(),
            "edit.move" => self.cmd_edit_move(params),
            "edit.batch" => self.cmd_edit_batch(params),
            "edit.undo" => self.cmd_edit_undo(),
            "edit.redo" => self.cmd_edit_redo(),
            "edit.history.list" => Ok(self.cmd_edit_history_list()),
            "edit.history.goto" => self.cmd_edit_history_goto(params),
            "edit.history.diff" => self.cmd_edit_history_diff(params),
            "edit.history.bookmark" => self.cmd_edit_history_bookmark(params),
            "edit.history.restore" => self.cmd_edit_history_restore(params),
            "edit.history.restore_branch" => self.cmd_edit_history_restore_branch(),
            "edit.history.export" => self.cmd_edit_history_export(params),
            "edit.history.import" => self.cmd_edit_history_import(params),
            "edit.history.clear" => Ok(self.cmd_edit_history_clear()),
            "ai.config.get" => Ok(self.cmd_ai_config_get()),
            "ai.config.set" => self.cmd_ai_config_set(params),
            "ai.proposal.stage" => self.cmd_ai_proposal_stage(params),
            "ai.proposal.list" => Ok(self.cmd_ai_proposal_list()),
            "ai.proposal.approve" => self.cmd_ai_proposal_approve(params),
            "ai.proposal.reject" => self.cmd_ai_proposal_reject(params),
            "sim.config.get" => self.cmd_sim_config_get(),
            "sim.config.set" => self.cmd_sim_config_set(params),
            "sim.prepare" => self.cmd_sim_prepare(params),
            "sim.run" => self.run_long(id, params),
            "sim.load_raw" => self.cmd_sim_load_raw(params),
            "wave.load" => self.cmd_wave_load(params),
            "sim.clear" => Ok(self.cmd_sim_clear()),
            "sim.layouts.list" => self.cmd_sim_layouts_list(params),
            "sim.corners.list" => self.cmd_sim_corners_list(),
            "sim.corners.set" => self.cmd_sim_corners_set(params),
            "sim.corners.prepare" => self.cmd_sim_corners_prepare(params),
            "sim.corners.run" => self.run_long(id, params),
            "sim.signals" => self.cmd_sim_signals(),
            "sim.sample" => self.cmd_sim_sample(params),
            "sim.measure" => self.cmd_sim_measure(params),
            "sim.plot.render" => self.cmd_sim_plot_render(params),
            "sim.op.summary" => self.cmd_sim_op_summary(params),
            "sim.behavioral.presets" => self.cmd_sim_behavioral_presets(params),
            "sim.behavioral.validate" => self.cmd_sim_behavioral_validate(params),
            "sim.behavioral.place" => self.cmd_sim_behavioral_place(params),
            "sim.veriloga.inspect" => self.cmd_sim_veriloga_inspect(params),
            "model.inspect" | "model.convert" | "model.validate" | "model.import"
                if params.get("download").is_some() =>
            {
                self.execute_on_model_download(id, params)
            }
            "model.inspect" => self.cmd_model_inspect(params),
            "model.convert" => self.cmd_model_convert(params),
            "model.validate" => self.cmd_model_validate(params),
            "model.validate.judge" => self.cmd_model_validate_judge(params),
            "model.import" => self.cmd_model_import(params),
            "model.list" => Ok(self.cmd_model_list()),
            "model.remove" => self.cmd_model_remove(params),
            "sim.veriloga.compile" => self.cmd_sim_veriloga_compile(params),
            "sim.xspice.compile" => self.cmd_sim_xspice_compile(params),
            "project.config.get" => self.cmd_project_config_get(),
            "project.config.load_toml" => self.cmd_project_config_load_toml(params),
            "project.config.load_xschemrc" => self.cmd_project_config_load_xschemrc(params),
            "project.migrate_xschemrc" => self.cmd_project_migrate_xschemrc(params),
            "script.eval" => self.cmd_script_eval(params),
            id if id.starts_with("layout.") => self.execute_layout(id, params),
            id if id.starts_with("verify.") => self.execute_verify(id, params),
            id if id.starts_with("hdl.") => self.execute_hdl(id, params),
            id if id.starts_with("model.fetch.") || id.starts_with("model.sources.") => {
                self.execute_model_fetch(id, params)
            }
            id if id.starts_with("workspace.") || id.starts_with("tools.") => {
                self.execute_workspace(id, params)
            }
            id if id.starts_with("app.update.") => self.execute_app_update(id, params),
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }
}

pub(crate) fn parse_u32_param(params: &Value, key: &str, default: u32) -> Result<u32, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a positive u32"))),
    }
}

pub(crate) fn parse_f64_param(params: &Value, key: &str, default: f64) -> Result<f64, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a finite number"))),
    }
}

pub(crate) fn parse_required_f64_param(params: &Value, key: &str) -> Result<f64, EngineError> {
    params
        .get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a finite number")))
}

pub(crate) fn parse_bool_param(
    params: &Value,
    key: &str,
    default: bool,
) -> Result<bool, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a boolean"))),
    }
}

pub(crate) fn parse_point_param(params: &Value, key: &str) -> Result<Point, EngineError> {
    let raw = params
        .get(key)
        .ok_or_else(|| EngineError::InvalidParams(format!("missing point parameter `{key}`")))?;
    let (x, y) =
        if let Some(arr) = raw.as_array() {
            if arr.len() != 2 {
                return Err(EngineError::InvalidParams(format!(
                    "`{key}` array must have exactly 2 elements [x, y]"
                )));
            }
            let x = arr.first().and_then(Value::as_f64).ok_or_else(|| {
                EngineError::InvalidParams(format!("`{key}[0]` must be a number"))
            })?;
            let y = arr.get(1).and_then(Value::as_f64).ok_or_else(|| {
                EngineError::InvalidParams(format!("`{key}[1]` must be a number"))
            })?;
            (x, y)
        } else if let Some(obj) = raw.as_object() {
            let x = obj
                .get("x")
                .and_then(Value::as_f64)
                .ok_or_else(|| EngineError::InvalidParams(format!("`{key}.x` must be a number")))?;
            let y = obj
                .get("y")
                .and_then(Value::as_f64)
                .ok_or_else(|| EngineError::InvalidParams(format!("`{key}.y` must be a number")))?;
            (x, y)
        } else {
            return Err(EngineError::InvalidParams(format!(
                "`{key}` must be [x, y] or {{ x, y }}"
            )));
        };
    let pt = Point::new(x, y);
    if !pt.is_finite() {
        return Err(EngineError::InvalidParams(format!(
            "`{key}` coordinates must be finite"
        )));
    }
    Ok(pt)
}

/// A property that no file could hold would be lost, or change others, when the sheet is saved.
pub(crate) fn check_prop_key(key: &str) -> Result<(), EngineError> {
    if Properties::is_key(key) {
        return Ok(());
    }
    Err(EngineError::InvalidParams(format!(
        "`{key}` cannot be the name of a property: use one word without `=`, `;`, quotes, braces or backslashes"
    )))
}

pub(crate) fn parse_props_object(
    params: &Value,
    key: &str,
) -> Result<Option<Properties>, EngineError> {
    let Some(raw) = params.get(key) else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let obj = raw
        .as_object()
        .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a JSON object")))?;
    let mut props = Properties::new();
    for (prop_key, val) in obj {
        check_prop_key(prop_key)?;
        let s = val.as_str().ok_or_else(|| {
            EngineError::InvalidParams(format!("`{key}.{prop_key}` must be a string"))
        })?;
        props.set(prop_key, s);
    }
    Ok(Some(props))
}

pub(crate) fn resolve_target_indices(
    params: &Value,
    key: &str,
    fallback: &BTreeSet<usize>,
    len: usize,
    kind: &str,
) -> Result<BTreeSet<usize>, EngineError> {
    let set = if let Some(raw) = params.get(key).filter(|v| !v.is_null()) {
        let arr = raw
            .as_array()
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be an array")))?;
        let mut parsed = BTreeSet::new();
        for item in arr {
            let idx_u64 = item.as_u64().ok_or_else(|| {
                EngineError::InvalidParams(format!("`{key}` entries must be non-negative integers"))
            })?;
            let idx = usize::try_from(idx_u64)
                .map_err(|_| EngineError::InvalidParams(format!("{kind} index overflow")))?;
            parsed.insert(idx);
        }
        if parsed.is_empty() {
            return Err(EngineError::InvalidParams(format!("no {kind}s specified")));
        }
        parsed
    } else {
        if fallback.is_empty() {
            return Err(EngineError::InvalidParams(format!(
                "no {kind}s specified or selected"
            )));
        }
        fallback.clone()
    };

    for &idx in &set {
        if idx >= len {
            return Err(EngineError::InvalidParams(format!(
                "{kind} index {idx} out of bounds (len {len})"
            )));
        }
    }
    Ok(set)
}

#[cfg(test)]
mod tests;
