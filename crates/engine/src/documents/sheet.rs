// SPDX-License-Identifier: GPL-3.0-or-later
//! Document loading, symbol/schematic library registration, and hierarchy
//! navigation commands (`doc.*`, `lib.*`, `hier.*`).

use std::collections::{BTreeMap, BTreeSet};

use lunarschem_core::{Document, InstanceDrillKind, Schematic, Symbol, classify_instance_drill};
use lunarschem_render::{MAX_TRANSFORM_DEPTH, resolve_subcircuit_sheet};
use serde_json::{Value, json};

use crate::highlight::{propagate_highlights_on_ascend, propagate_highlights_on_descend};
use crate::history::{EntryId, History, HistoryEntry};
use crate::selection::SelectionSet;
use crate::{EngineError, Session, parse_bool_param};

#[derive(Debug, Clone)]
pub(crate) struct HierarchyEntry {
    pub(crate) document: Document,
    pub(crate) document_name: Option<String>,
    pub(crate) instance_index: usize,
    pub(crate) instance_name: String,
    pub(crate) selection: SelectionSet,
    pub(crate) history: History,
    pub(crate) highlighted_nets: BTreeMap<String, u8>,
    pub(crate) child_library_key: String,
    /// The entry at which this level's own sheet matched its file; `None`
    /// when it did not on arrival. Unused at the top level, whose mark the
    /// host keeps.
    pub(crate) sheet_saved: Option<EntryId>,
}

/// Where a simulation's results were made: the document, the hierarchy path, and the history
/// entry each open sheet stood on, from the top down (`Session::is_sim_stale`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimMark {
    generation: u64,
    path: String,
    /// The cell whose sheet it is; `None` for the top sheet.
    cell: Option<String>,
    levels: Vec<Option<EntryId>>,
    child_sheet_edits: u64,
}

impl Session {
    /// The mark for results made now.
    pub(crate) fn current_sim_mark(&self) -> SimMark {
        SimMark {
            generation: self.document_generation,
            path: self.hier_path(),
            cell: self.hierarchy_stack.last().map(|level| {
                let key = level.child_library_key.as_str();
                let file = key.rsplit(['/', '\\']).next().unwrap_or(key);
                file.rsplit_once('.')
                    .map_or(file, |(stem, _)| stem)
                    .to_owned()
            }),
            levels: self
                .open_sheet_histories()
                .map(History::current_id)
                .collect(),
            child_sheet_edits: self.child_sheet_edits,
        }
    }

    /// The path of the sheet that the results are of, and its cell unless it is the top sheet.
    pub(crate) fn simulated_sheet(&self) -> (String, Option<String>) {
        let mark = self.sim_mark.as_ref();
        mark.map(|m| (m.path.clone(), m.cell.clone()))
            .unwrap_or_default()
    }

    /// Whether the document still reads as it did at `mark`. The sheets that were open then
    /// must be open at the same entries, no child sheet may have been left with edits since,
    /// and any sheet opened below them since must be unedited.
    pub(crate) fn matches_sim_mark(&self, mark: &SimMark) -> bool {
        if mark.generation != self.document_generation
            || mark.child_sheet_edits != self.child_sheet_edits
            || !self.hier_path().starts_with(&mark.path)
        {
            return false;
        }
        let mut open = self.open_sheet_histories();
        let same_levels = mark
            .levels
            .iter()
            .all(|id| open.next().is_some_and(|h| h.current_id() == *id));
        same_levels && open.all(|h| h.current_id() == h.entries().front().map(|e| e.id))
    }

    /// The history of every open sheet, from the top sheet down to the one shown.
    fn open_sheet_histories(&self) -> impl Iterator<Item = &History> {
        self.hierarchy_stack
            .iter()
            .map(|level| &level.history)
            .chain(std::iter::once(&self.history))
    }

    /// Whether the whole document reads as it did when the root sheet's entry
    /// `id` was current: the root sheet stands on `id`, and every child sheet
    /// matches its own file (none was left by ascending with edits that are in
    /// no file, and no level below the top changed since it was saved).
    ///
    /// The saved mark is always a root entry: a tab's file holds the top
    /// sheet, and child sheets are saved to their own files (`sheet_files.rs`).
    #[must_use]
    pub fn matches_history_entry(&self, id: EntryId) -> bool {
        self.child_sheets_saved() && self.top_history_id() == Some(id)
    }

    /// The root sheet's current history entry: the mark to keep when the
    /// document is saved, whichever sheet is shown.
    #[must_use]
    pub fn top_history_id(&self) -> Option<EntryId> {
        self.hierarchy_stack
            .first()
            .map_or(&self.history, |root| &root.history)
            .current_id()
    }

    /// The name of the top sheet, as [`Self::top_document`] is its document.
    #[must_use]
    pub fn top_document_name(&self) -> Option<&str> {
        self.hierarchy_stack
            .first()
            .map_or(&self.document_name, |root| &root.document_name)
            .as_deref()
    }

    /// Rename the top sheet, the one a tab's file holds. Inside a subcircuit
    /// the sheet shown keeps its own name.
    pub fn set_top_document_name(&mut self, name: Option<String>) {
        match self.hierarchy_stack.first_mut() {
            Some(root) => {
                root.history.rename_document(name.as_deref());
                root.document_name = name;
            }
            None => {
                self.history.rename_document(name.as_deref());
                self.document_name = name;
            }
        }
    }

    /// The top sheet of the hierarchy, the one a tab's file holds. It is the
    /// document shown unless the session has descended into a subcircuit.
    #[must_use]
    pub fn top_document(&self) -> &Document {
        self.hierarchy_stack
            .first()
            .map_or(&self.document, |root| &root.document)
    }

    /// The library with the open sheets below the top one as they are now; they go into it only when
    /// they are left. `None` at the top sheet, where it is up to date.
    pub(crate) fn library_with_open_sheets(&self) -> Option<lunarschem_core::MemoryLibrary> {
        let below = self.hierarchy_stack.iter().skip(1).map(|e| &e.document);
        let sheets = below.chain(std::iter::once(&self.document));
        let mut library = (!self.hierarchy_stack.is_empty()).then(|| self.library.clone())?;
        for (level, sheet) in self.hierarchy_stack.iter().zip(sheets) {
            if let Some(sheet) = sheet.as_schematic() {
                library.insert_schematic(level.child_library_key.clone(), sheet.clone());
            }
        }
        Some(library)
    }

    /// The document was replaced: nothing that belonged to the old one survives.
    fn start_new_generation(&mut self) {
        self.document_generation = self.document_generation.saturating_add(1);
        self.unsaved_sheets.clear();
        self.sheet_saved = None;
        // Results belong to the document that was simulated.
        self.drop_sim_results();
    }

    pub(crate) fn cmd_doc_new(&mut self, params: &Value) -> Result<Value, EngineError> {
        let kind = match params.get("kind") {
            None | Some(Value::Null) => "schematic",
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`kind` must be a string".into()))?,
        };
        let doc = match kind {
            "schematic" => Document::Schematic(Schematic::default()),
            "symbol" => Document::Symbol(Symbol::default()),
            other => {
                return Err(EngineError::InvalidParams(format!(
                    "unsupported document kind `{other}` (expected schematic or symbol)"
                )));
            }
        };
        let name = match params.get("name") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| EngineError::InvalidParams("`name` must be a string".into()))?
                    .to_owned(),
            ),
        };

        let label = name
            .as_deref()
            .map_or_else(|| format!("New {kind}"), |n| format!("New {n}"));
        self.document = doc;
        self.document_name = name.clone();
        self.hierarchy_stack.clear();
        self.selection.clear();
        self.highlighted_nets.clear();
        self.proposals.clear();
        self.start_new_generation();
        self.history.reset(HistoryEntry {
            id: EntryId::fresh(),
            label,
            command_id: "doc.new".to_owned(),
            source: "system".to_owned(),
            diff_summary: "initial".to_owned(),
            bookmark: None,
            is_group: false,
            step_count: 1,
            document: self.document.clone(),
            document_name: self.document_name.clone(),
            selection: self.selection.clone(),
            library_deltas: BTreeMap::new(),
        });
        self.bump_document_revision();

        Ok(json!({
            "kind": kind,
            "name": name,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_doc_netlist_block_set(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let key = params
            .get("key")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing non-empty string parameter `key`".into())
            })?
            .to_owned();
        let value = params
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `value`".into()))?
            .to_owned();

        let blocks = match &mut self.document {
            Document::Schematic(sch) => &mut sch.netlist_blocks,
            Document::Symbol(sym) => &mut sym.netlist_blocks,
        };
        blocks.set(&key, &value);
        self.commit_edit(
            format!("Set netlist block {key}"),
            "doc.netlist_block.set",
            false,
            1,
        );

        Ok(json!({
            "key": key,
            "value": value,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_doc_netlist_block_remove(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let key = params
            .get("key")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                EngineError::InvalidParams("missing non-empty string parameter `key`".into())
            })?
            .to_owned();

        let blocks = match &mut self.document {
            Document::Schematic(sch) => &mut sch.netlist_blocks,
            Document::Symbol(sym) => &mut sym.netlist_blocks,
        };
        let previous = blocks.remove(&key).ok_or_else(|| {
            EngineError::InvalidParams(format!("netlist block `{key}` not found"))
        })?;
        self.commit_edit(
            format!("Remove netlist block {key}"),
            "doc.netlist_block.remove",
            false,
            1,
        );

        Ok(json!({
            "key": key,
            "previous": previous,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_doc_load(&mut self, params: &Value) -> Result<Value, EngineError> {
        let text = params
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `text`".into()))?;
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let doc = lunarschem_format::parse_document_file(name.as_deref().unwrap_or(""), text)?;
        let summary = match &doc {
            Document::Schematic(sch) => json!({
                "kind": "schematic",
                "wires": sch.wires.len(),
                "instances": sch.instances.len(),
                "pins": 0,
            }),
            Document::Symbol(sym) => json!({
                "kind": "symbol",
                "wires": 0,
                "instances": 0,
                "pins": sym.pins.len(),
            }),
        };
        let label_name = name.as_deref().unwrap_or("document").to_owned();
        let mut referenced = Vec::new();
        if let Document::Schematic(sch) = &doc {
            let mut seen = BTreeSet::new();
            for inst in &sch.instances {
                if !inst.symbol.is_empty() && seen.insert(inst.symbol.clone()) {
                    referenced.push(inst.symbol.clone());
                }
            }
        }
        self.document = doc;
        self.document_name = name;
        self.hierarchy_stack.clear();
        self.selection.clear();
        self.highlighted_nets.clear();
        self.proposals.clear();
        self.start_new_generation();
        for sym_ref in referenced {
            self.ensure_symbol_loaded(&sym_ref);
        }
        self.history.reset(HistoryEntry {
            id: EntryId::fresh(),
            label: format!("Load {label_name}"),
            command_id: "doc.load".to_owned(),
            source: "system".to_owned(),
            diff_summary: "initial".to_owned(),
            bookmark: None,
            is_group: false,
            step_count: 1,
            document: self.document.clone(),
            document_name: self.document_name.clone(),
            selection: self.selection.clone(),
            library_deltas: BTreeMap::new(),
        });
        self.bump_document_revision();
        Ok(summary)
    }

    pub(crate) fn cmd_doc_referenced_symbols(&self) -> Value {
        let Some(sch) = self.document.as_schematic() else {
            return Value::Array(Vec::new());
        };
        let mut seen = BTreeSet::new();
        let mut refs = Vec::new();
        for inst in &sch.instances {
            if !inst.symbol.is_empty() && seen.insert(inst.symbol.clone()) {
                refs.push(Value::String(inst.symbol.clone()));
            }
        }
        Value::Array(refs)
    }

    pub(crate) fn cmd_doc_instances(&mut self) -> Value {
        // Right after a file is opened, a PDK's parts are not read yet, and would have no pins.
        self.ensure_all_sheet_symbols_loaded();
        let Some(sch) = self.document.as_schematic() else {
            return Value::Array(Vec::new());
        };
        // Bounds as drawn (compact helper badges included), so callers see the canvas.
        let resolver = self.display_resolver();
        let list = sch
            .instances
            .iter()
            .enumerate()
            .map(|(index, inst)| {
                let mut entry = json!({
                    "index": index,
                    "name": inst.instance_name(),
                    "symbol": inst.symbol,
                    "schematic": lunarschem_core::instance_schematic_ref(&inst.symbol, &inst.props),
                });
                // Position, bounds and pin positions let a caller that cannot see the
                // drawing (an AI model, a script) place parts and wire pins exactly.
                if let (Some(obj), Value::Object(geometry)) = (
                    entry.as_object_mut(),
                    crate::editing::placement::instance_geometry(inst, &resolver),
                ) {
                    obj.extend(geometry);
                }
                entry
            })
            .collect();
        Value::Array(list)
    }

    pub(crate) fn cmd_lib_register_symbol(&mut self, params: &Value) -> Result<Value, EngineError> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `name`".into()))?;
        let text = params
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `text`".into()))?;
        let mut sym = lunarschem_format::parse_symbol_file(name, text)?;
        if lunarschem_core::is_sheet_ref(name)
            && let Some((stem, _)) = name.rsplit_once('.')
        {
            let sibling = format!("{stem}.sym");
            self.ensure_symbol_loaded(&sibling);
            if let Some(symbol) =
                lunarschem_core::SymbolResolver::resolve_symbol(&self.resolver(), &sibling)
            {
                lunarschem_core::order_pins_like(&mut sym.pins, &symbol.pins);
            }
        }
        let pin_count = sym.pins.len();
        self.library.insert_symbol(name, sym);
        // As for a sheet: a symbol made with a new subcircuit, not in a file yet.
        if parse_bool_param(params, "unsaved", false)? {
            self.unsaved_sheets.insert(name.to_owned());
        }
        self.bump_revision();
        Ok(json!({
            "registered": name,
            "pins": pin_count,
        }))
    }

    pub(crate) fn cmd_lib_register_schematic(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `name`".into()))?;
        let text = params
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `text`".into()))?;
        // `unsaved`: the sheet holds edits that are in no file yet, as a host
        // restoring a tab after a reload hands back what `doc.sheets.unsaved`
        // gave it. The sheet then counts as changed until a host writes it.
        let unsaved = params
            .get("unsaved")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let sch = lunarschem_format::parse_schematic(text)?;
        let wires = sch.wires.len();
        let instances = sch.instances.len();
        self.library.insert_schematic(name, sch);
        if unsaved {
            self.unsaved_sheets.insert(name.to_owned());
        }
        self.bump_revision();
        Ok(json!({
            "registered": name,
            "wires": wires,
            "instances": instances,
        }))
    }

    pub(crate) fn cmd_lib_register_generator(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let raw_name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `name`".into()))?;
        let text = params
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `text`".into()))?;
        let norm = raw_name.trim().replace('\\', "/");
        let clean = norm.strip_prefix("./").unwrap_or(&norm);
        if clean.is_empty() || clean.split('/').any(|seg| seg == "..") {
            return Err(EngineError::InvalidParams(format!(
                "invalid generator script name `{raw_name}`"
            )));
        }
        self.generator_scripts
            .insert(clean.to_owned(), text.to_owned());
        self.external_symbols = lunarschem_core::MemoryLibrary::new();
        self.bump_revision();
        Ok(json!({
            "registered": clean,
            "bytes": text.len(),
        }))
    }

    /// Classify how an instance at `inst_idx` behaves on drill-down, first trying lazy
    /// library loading for its symbol and any referenced subcircuit schematic.
    #[must_use]
    pub fn classify_instance_drill(&mut self, inst_idx: usize) -> InstanceDrillKind {
        let Some((inst_symbol, inst_props)) = self
            .document
            .as_schematic()
            .and_then(|sch| sch.instances.get(inst_idx))
            .map(|inst| (inst.symbol.clone(), inst.props.clone()))
        else {
            return InstanceDrillKind::Leaf;
        };
        let _ = self.ensure_symbol_loaded(&inst_symbol);
        let mut attempted_schs = BTreeSet::new();
        let _ =
            self.ensure_instance_subcircuit_loaded(&inst_symbol, &inst_props, &mut attempted_schs);
        let Some(inst) = self
            .document
            .as_schematic()
            .and_then(|sch| sch.instances.get(inst_idx))
        else {
            return InstanceDrillKind::Leaf;
        };
        let resolver = self.resolver();
        classify_instance_drill(inst, &resolver)
    }

    pub(crate) fn cmd_hier_descend(&mut self, params: &Value) -> Result<Value, EngineError> {
        if self.hierarchy_stack.len() >= MAX_TRANSFORM_DEPTH {
            return Err(EngineError::InvalidParams(format!(
                "maximum hierarchy depth ({MAX_TRANSFORM_DEPTH}) reached"
            )));
        }

        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("cannot descend into a standalone symbol".into())
        })?;

        let inst_idx = if let Some(target_name) = params.get("instance").and_then(Value::as_str) {
            sch.instances
                .iter()
                .position(|inst| inst.instance_name() == Some(target_name))
                .ok_or_else(|| {
                    EngineError::InvalidParams(format!("instance `{target_name}` not found"))
                })?
        } else if let Some(idx_u64) = params.get("index").and_then(Value::as_u64) {
            let idx = usize::try_from(idx_u64)
                .map_err(|_| EngineError::InvalidParams("instance index overflow".into()))?;
            if idx >= sch.instances.len() {
                return Err(EngineError::InvalidParams(format!(
                    "instance index {idx} out of bounds"
                )));
            }
            idx
        } else {
            return Err(EngineError::InvalidParams(
                "missing `instance` name or `index` parameter".into(),
            ));
        };

        let (inst_symbol, inst_props) = {
            let inst = sch
                .instances
                .get(inst_idx)
                .ok_or_else(|| EngineError::InvalidParams("instance index out of bounds".into()))?;
            (inst.symbol.clone(), inst.props.clone())
        };
        let _ = self.ensure_symbol_loaded(&inst_symbol);
        let mut attempted_schs = BTreeSet::new();
        let _ =
            self.ensure_instance_subcircuit_loaded(&inst_symbol, &inst_props, &mut attempted_schs);

        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("cannot descend into a standalone symbol".into())
        })?;
        let inst = sch
            .instances
            .get(inst_idx)
            .ok_or_else(|| EngineError::InvalidParams("instance index out of bounds".into()))?;
        let resolver = self.resolver();
        let target = resolve_subcircuit_sheet(inst, &resolver).ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "no registered subcircuit schematic found for `{}`",
                inst.symbol
            ))
        })?;

        let inst_label = inst
            .instance_name()
            .map_or_else(|| format!("inst{inst_idx}"), str::to_owned);
        let child_library_key = target.name.clone();
        let child_highlights = propagate_highlights_on_descend(
            sch,
            &resolver,
            &self.highlighted_nets,
            inst_idx,
            target.schematic,
        );
        let next_doc = Document::Schematic(target.schematic.clone());
        let next_name = target.name;
        let child_selection = SelectionSet::default();
        let child_entry = EntryId::fresh();
        let child_history = History::new(HistoryEntry {
            id: child_entry,
            label: format!("Descend {inst_label}"),
            command_id: "hier.descend".to_owned(),
            source: "system".to_owned(),
            diff_summary: "initial".to_owned(),
            bookmark: None,
            is_group: false,
            step_count: 1,
            document: next_doc.clone(),
            document_name: Some(next_name.clone()),
            selection: child_selection.clone(),
            library_deltas: BTreeMap::new(),
        });

        let prev_doc = std::mem::replace(&mut self.document, next_doc);
        let prev_name = self.document_name.replace(next_name);
        let prev_sel = std::mem::replace(&mut self.selection, child_selection);
        let prev_hist = std::mem::replace(&mut self.history, child_history);
        let prev_hl = std::mem::replace(&mut self.highlighted_nets, child_highlights);
        // A sheet left earlier with edits that are in no file does not match it.
        let child_saved =
            (!self.unsaved_sheets.contains(&child_library_key)).then_some(child_entry);
        let prev_saved = std::mem::replace(&mut self.sheet_saved, child_saved);
        self.hierarchy_stack.push(HierarchyEntry {
            document: prev_doc,
            document_name: prev_name,
            instance_index: inst_idx,
            instance_name: inst_label,
            selection: prev_sel,
            history: prev_hist,
            highlighted_nets: prev_hl,
            child_library_key,
            sheet_saved: prev_saved,
        });
        self.bump_document_revision();

        Ok(json!({
            "path": self.hier_path(),
            "document": self.document_name,
            "depth": self.hierarchy_stack.len(),
        }))
    }

    pub(crate) fn cmd_hier_ascend(&mut self) -> Result<Value, EngineError> {
        let mut parent = self
            .hierarchy_stack
            .pop()
            .ok_or_else(|| EngineError::InvalidParams("already at root schematic sheet".into()))?;
        // Results made before the child was opened no longer describe it.
        if self.history.current_id() != self.history.entries().front().map(|e| e.id) {
            self.child_sheet_edits = self.child_sheet_edits.saturating_add(1);
        }
        // The child goes back into the library; its edits stay listed until
        // a host writes its file.
        if self.history.current_id() == self.sheet_saved {
            self.unsaved_sheets.remove(&parent.child_library_key);
        } else {
            self.unsaved_sheets.insert(parent.child_library_key.clone());
        }
        let child_sch_opt = self.document.as_schematic().cloned();
        if let Some(child_sch) = &child_sch_opt {
            self.library
                .insert_schematic(parent.child_library_key.clone(), child_sch.clone());
        }
        let next_highlights = if let (Document::Schematic(parent_sch), Some(child_sch)) =
            (&parent.document, &child_sch_opt)
        {
            let resolver = self.resolver();
            propagate_highlights_on_ascend(
                parent_sch,
                &resolver,
                parent.instance_index,
                child_sch,
                &self.highlighted_nets,
                parent.highlighted_nets,
            )
        } else {
            parent.highlighted_nets
        };
        self.document = parent.document;
        self.document_name = parent.document_name;
        parent.selection.sanitize(&self.document);
        self.selection = parent.selection;
        self.history = parent.history;
        self.sheet_saved = parent.sheet_saved;
        self.highlighted_nets = next_highlights;
        self.bump_document_revision();
        Ok(json!({
            "path": self.hier_path(),
            "document": self.document_name,
            "depth": self.hierarchy_stack.len(),
        }))
    }

    pub(crate) fn cmd_hier_navigate(&mut self, params: &Value) -> Result<Value, EngineError> {
        let path_arr = params
            .get("path")
            .and_then(Value::as_array)
            .ok_or_else(|| EngineError::InvalidParams("missing array parameter `path`".into()))?;
        let mut steps = Vec::with_capacity(path_arr.len());
        for item in path_arr {
            let name = item.as_str().ok_or_else(|| {
                EngineError::InvalidParams("`path` elements must be strings".into())
            })?;
            steps.push(name.to_owned());
        }
        while !self.hierarchy_stack.is_empty() {
            self.cmd_hier_ascend()?;
        }
        for inst_name in steps {
            self.cmd_hier_descend(&json!({ "instance": inst_name }))?;
        }
        Ok(json!({
            "path": self.hier_path(),
            "document": self.document_name,
            "depth": self.hierarchy_stack.len(),
            "revision": self.revision(),
        }))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sheet_tests;

mod sheet_files;
