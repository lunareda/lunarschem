// SPDX-License-Identifier: GPL-3.0-or-later
//! Document loading, symbol/schematic library registration, and hierarchy
//! navigation commands (`doc.*`, `lib.*`, `hier.*`).

use std::collections::{BTreeMap, BTreeSet};

use ferroschem_core::{Document, Schematic, Symbol};
use ferroschem_render::{MAX_TRANSFORM_DEPTH, resolve_subcircuit_sheet};
use serde_json::{Value, json};

use crate::highlight::{propagate_highlights_on_ascend, propagate_highlights_on_descend};
use crate::history::{EntryId, History, HistoryEntry};
use crate::selection::SelectionSet;
use crate::{EngineError, Session};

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

impl Session {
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
            Some(root) => root.document_name = name,
            None => self.document_name = name,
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
        let doc = ferroschem_format::parse_document(text)?;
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

    pub(crate) fn cmd_doc_instances(&self) -> Value {
        let Some(sch) = self.document.as_schematic() else {
            return Value::Array(Vec::new());
        };
        let list = sch
            .instances
            .iter()
            .enumerate()
            .map(|(index, inst)| {
                json!({
                    "index": index,
                    "name": inst.instance_name(),
                    "symbol": inst.symbol,
                    "schematic": ferroschem_core::instance_schematic_ref(&inst.symbol, &inst.props),
                })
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
        let mut sym = ferroschem_format::parse_symbol_file(name, text)?;
        if ferroschem_core::is_sheet_ref(name)
            && let Some((stem, _)) = name.rsplit_once('.')
        {
            let sibling = format!("{stem}.sym");
            self.ensure_symbol_loaded(&sibling);
            if let Some(symbol) =
                ferroschem_core::SymbolResolver::resolve_symbol(&self.resolver(), &sibling)
            {
                ferroschem_core::order_pins_like(&mut sym.pins, &symbol.pins);
            }
        }
        let pin_count = sym.pins.len();
        self.library.insert_symbol(name, sym);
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
        let sch = ferroschem_format::parse_schematic(text)?;
        let wires = sch.wires.len();
        let instances = sch.instances.len();
        self.library.insert_schematic(name, sch);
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
        self.external_symbols = ferroschem_core::MemoryLibrary::new();
        self.bump_revision();
        Ok(json!({
            "registered": clean,
            "bytes": text.len(),
        }))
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
mod tests {
    use ferroschem_core::{Point, Properties, Wire};

    use super::*;

    #[test]
    fn a_sheet_placed_as_a_symbol_has_its_ports_as_pins() -> Result<(), EngineError> {
        // `amp` is placed as a sheet and as a symbol. Both calls must fit the one definition.
        let sheet = "v {xschem version=3.4.8 file_version=1.2}\n\
            C {opin.sym} 100 0 0 0 {name=p1 lab=Y}\nC {ipin.sym} -100 0 0 0 {name=p2 lab=A}\n";
        let symbol = "v {xschem version=3.4.8 file_version=1.2}\n\
            K {type=subcircuit format=\"@name @pinlist @symname\"}\n\
            B 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in name=p2}\n\
            B 5 17.5 -2.5 22.5 2.5 {name=Y dir=out}\n";
        let no_pins = "v {xschem version=3.4.8 file_version=1.2}\n\
            K {type=subcircuit format=\"@name @pinlist @symname\"}\n";
        let top = "v {xschem version=3.4.8 file_version=1.2}\n\
            C {amp.sch} 0 0 0 0 {name=x1}\n\
            C {tcleval([file join $here amp.sym])} 20 300 0 0 {name=x2}\n\
            C {bare.sym} 0 600 0 0 {name=x3}\n\
            N -150 0 -100 0 {lab=IN}\nN 100 0 150 0 {lab=OUT}\n\
            N -50 300 0 300 {lab=IN}\nN 40 300 90 300 {lab=OUT}\n";
        let mut s = Session::new();
        s.execute("doc.load", &json!({ "name": "top.sch", "text": top }))?;
        for (cmd, name, text) in [
            ("lib.register_symbol", "amp.sym", symbol),
            ("lib.register_symbol", "amp.sch", sheet),
            ("lib.register_schematic", "amp.sch", sheet),
            ("lib.register_symbol", "bare.sym", no_pins),
            ("lib.register_schematic", "bare.sch", sheet),
        ] {
            s.execute(cmd, &json!({ "name": name, "text": text }))?;
        }
        let out = s.execute("netlist.spice", &json!({}))?;
        let text = out.get("spice").and_then(Value::as_str).unwrap_or_default();
        for line in [
            "x1 IN OUT amp\n",
            "x2 IN OUT amp\n",
            ".subckt amp A Y\n",
            ".subckt bare\n",
        ] {
            assert!(text.contains(line), "{line}{text}");
        }
        Ok(())
    }

    #[test]
    fn counts_wires_through_a_command() -> Result<(), EngineError> {
        let mut s = Session::new();
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, Value::from(0));

        let sch_text = "v {xschem version=3.4.8}\nN 0 0 100 0 {lab=VDD}\n";
        let loaded = s.execute("doc.load", &json!({ "text": sch_text }))?;
        assert_eq!(
            loaded.get("kind").and_then(Value::as_str),
            Some("schematic")
        );
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, Value::from(1));
        Ok(())
    }

    #[test]
    fn resolves_library_symbols_expands_templates_and_navigates_hierarchy()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();

        let res_sym = "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k\"}\nL 4 0 -20 0 20 {}\nT {@name} 10 -10 0 0 0.2 0.2 {}\nT {@value} 10 10 0 0 0.2 0.2 {}\n";
        s.execute(
            "lib.register_symbol",
            &json!({ "name": "devices/res.sym", "text": res_sym }),
        )?;

        let sub_sch = "v {xschem version=3.4.8}\nN 0 0 80 0 {lab=SUB}\nC {res.sym} 40 0 0 0 {name=Rsub value=4.7k}\n";
        s.execute(
            "lib.register_schematic",
            &json!({ "name": "subcell.sch", "text": sub_sch }),
        )?;

        let top_sch = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
        s.execute("doc.load", &json!({ "text": top_sch, "name": "top.sch" }))?;

        let refs = s.execute("doc.referenced_symbols", &Value::Null)?;
        assert_eq!(refs, json!(["subcell.sym"]));

        let desc = s.execute("hier.descend", &json!({ "instance": "x1" }))?;
        assert_eq!(desc.get("path").and_then(Value::as_str), Some("x1."));
        assert_eq!(desc.get("depth").and_then(Value::as_u64), Some(1));

        let svg_res = s.execute("view.render", &json!({ "format": "svg" }))?;
        let svg = svg_res
            .get("svg")
            .and_then(Value::as_str)
            .ok_or("missing svg")?;
        assert!(svg.contains("Rsub"));
        assert!(svg.contains("4.7k"));

        let asc = s.execute("hier.ascend", &Value::Null)?;
        assert_eq!(asc.get("depth").and_then(Value::as_u64), Some(0));
        assert!(s.execute("hier.ascend", &Value::Null).is_err());
        Ok(())
    }

    #[test]
    fn isolates_per_sheet_history_and_writes_back_subcircuit_on_ascend()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        let sub_sch = "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=SUB}\n";
        s.execute(
            "lib.register_schematic",
            &json!({ "name": "subcell.sch", "text": sub_sch }),
        )?;
        let top_sch = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
        s.execute("doc.load", &json!({ "text": top_sch, "name": "top.sch" }))?;
        s.execute("sel.set", &json!({ "instances": [0] }))?;
        let rev_before_descend = s.revision();

        s.execute("hier.descend", &json!({ "instance": "x1" }))?;
        assert!(s.revision() > rev_before_descend);
        assert!(s.selection.is_empty());
        assert!(!s.is_enabled("edit.undo"));

        // Mutate child sheet and record one child history step.
        if let Some(sch) = s.document.as_schematic_mut() {
            sch.wires.push(Wire {
                a: Point::new(0.0, 20.0),
                b: Point::new(40.0, 20.0),
                props: Properties::default(),
            });
        }
        s.record_history("Add child wire", "sch.wire.add", false, 1);
        assert!(s.is_enabled("edit.undo"));
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(1 + 1));

        // Ascend restores parent selection & parent undo state, and writes child back to library.
        s.execute("hier.ascend", &Value::Null)?;
        assert_eq!(s.selection.instances, [0].into_iter().collect());
        assert!(!s.is_enabled("edit.undo"));

        // Re-descending sees the updated subcircuit stored in library.
        s.execute("hier.descend", &json!({ "instance": "x1" }))?;
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, json!(2));
        Ok(())
    }

    #[test]
    fn loading_or_creating_a_document_drops_results_but_hierarchy_keeps_them()
    -> Result<(), Box<dyn std::error::Error>> {
        let raw = b"Title: t\nDate: d\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tv(a)\tvoltage\nValues:\n0\t0.0\n\t0.0\n1\t1.0e-3\n\t5.0\n";
        let load_raw = json!({ "raw_base64": crate::base64::encode(raw), "log": "ok" });
        let top = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";

        for (command, params) in [
            ("doc.load", json!({ "text": "v {xschem version=3.4.8}\n" })),
            ("doc.new", json!({})),
        ] {
            let mut s = Session::new();
            s.execute(
                "lib.register_schematic",
                &json!({ "name": "subcell.sch", "text": "v {xschem version=3.4.8}\n" }),
            )?;
            s.execute("doc.load", &json!({ "text": top, "name": "top.sch" }))?;
            s.execute("sim.load_raw", &load_raw)?;

            s.execute("hier.descend", &json!({ "instance": "x1" }))?;
            s.execute("hier.ascend", &Value::Null)?;
            assert!(s.sim_dataset().is_some(), "hierarchy keeps results");

            s.execute(command, &params)?;
            assert!(s.sim_dataset().is_none(), "{command}");
            assert!(s.sim_last_log().is_none(), "{command}");
            assert!(s.sim_last_deck().is_none(), "{command}");
            assert!(s.sim_last_raw_bytes().is_none(), "{command}");
            assert!(!s.is_sim_stale(), "{command}");
        }

        // A load that fails leaves the old document and its results alone.
        let mut s = Session::new();
        s.execute("sim.load_raw", &load_raw)?;
        assert!(s.execute("doc.load", &json!({ "text": "(" })).is_err());
        assert!(s.sim_dataset().is_some());
        Ok(())
    }
}

#[cfg(test)]
mod sheet_tests;

mod sheet_files;
