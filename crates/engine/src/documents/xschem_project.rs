// SPDX-License-Identifier: GPL-3.0-or-later
//! `doc.export_xschem`: a design as a folder of files that xschem opens by itself.
//!
//! `doc.export` writes the one sheet it is asked for, and that sheet still names our symbols, which
//! xschem does not have. This command follows the design from its top sheet, writes every sheet and
//! symbol it uses in xschem's format into one folder, and points the references (`./name.sym`) at
//! that folder. Parts of a PDK keep their names: xschem finds them in the PDK's own xschem library.
//!
//! Two things mean something else in xschem and are translated: a name written on a wire only is a
//! remark there, so the wire gets a label, and a sheet is found by the name of its symbol.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use lunarschem_core::{
    Document, Instance, Schematic, Symbol, SymbolResolver, Wire, instance_schematic_ref,
    is_generator_ref, is_sheet_ref, resolve_instance_symbol, resolve_subcircuit_sheet,
};
use lunarschem_format::xschem::write_document;
use serde_json::{Value, json};

use crate::{EngineError, Session};

/// Most files and most text of one export.
const MAX_FILES: usize = 5000;
const MAX_TEXT: usize = 256 * 1024 * 1024;
/// Above this many wires every named wire gets a label of its own, as finding the wires that
/// touch takes time with the square of their number.
const MAX_JOINED_WIRES: usize = 5000;

const LABEL: &str = "devices/lab_wire.sym";

/// A sheet that still has to be written.
struct PendingSheet {
    file: String,
    sheet: Schematic,
}

#[derive(Default)]
struct Export {
    files: Vec<(String, String)>,
    text_bytes: usize,
    pending: VecDeque<PendingSheet>,
    /// The name in the folder, without extension, of each symbol and sheet by its own reference.
    names: BTreeMap<String, String>,
    /// Names given away, in lower case: some computers do not tell `A.sym` from `a.sym`.
    taken: BTreeSet<String>,
    written: BTreeSet<String>,
    /// References that stay as they are.
    kept: BTreeSet<String>,
    missing: BTreeSet<String>,
    /// Blocks without a sheet or model text of their own.
    hollow: BTreeSet<String>,
}

impl Export {
    /// The name of the file for `reference`, the same one each time.
    fn name_for(&mut self, reference: &str) -> String {
        let key = reference.trim().trim_start_matches("./").to_owned();
        if let Some(name) = self.names.get(&key) {
            return name.clone();
        }
        let name = self.free_name(&key);
        self.names.insert(key, name.clone());
        name
    }

    fn free_name(&mut self, reference: &str) -> String {
        let stem = stem(reference);
        let mut name = stem.clone();
        let mut n = 2;
        while !self.taken.insert(name.to_ascii_lowercase()) {
            name = format!("{stem}_{n}");
            n += 1;
        }
        name
    }

    fn add(&mut self, file: String, document: &Document) -> Result<(), EngineError> {
        let text = write_document(document);
        self.text_bytes = self.text_bytes.saturating_add(text.len());
        if self.files.len() >= MAX_FILES || self.text_bytes > MAX_TEXT {
            return Err(EngineError::InvalidParams(
                "the design is too large to export".to_owned(),
            ));
        }
        self.files.push((file, text));
        Ok(())
    }

    /// Write a sheet later, once. `name` has no extension.
    fn sheet(&mut self, name: &str, sheet: Schematic) {
        let file = format!("{name}.sch");
        if self.written.insert(file.clone()) {
            self.pending.push_back(PendingSheet { file, sheet });
        }
    }
}

/// The file name of a reference without folder and extension, in characters every system takes.
fn stem(reference: &str) -> String {
    let file = reference.rsplit(['/', '\\']).next().unwrap_or(reference);
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    let clean: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '+') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.trim_matches('.').is_empty() {
        "design".to_owned()
    } else {
        clean
    }
}

impl Session {
    pub(crate) fn cmd_doc_export_xschem(&mut self) -> Result<Value, EngineError> {
        let top_name = self
            .top_document_name()
            .or(self.document_name.as_deref())
            .unwrap_or("design")
            .to_owned();
        let mut export = Export::default();
        let top = export.free_name(&top_name);
        let mut sheet = match self.top_document() {
            Document::Schematic(sheet) => {
                export.written.insert(format!("{top}.sch"));
                Some(PendingSheet {
                    file: format!("{top}.sch"),
                    sheet: sheet.clone(),
                })
            }
            symbol @ Document::Symbol(_) => {
                export.add(format!("{top}.sym"), symbol)?;
                None
            }
        };
        while let Some(PendingSheet { file, sheet: from }) = sheet {
            let to = self.sheet_for_xschem(from, &mut export)?;
            export.add(file, &Document::Schematic(to))?;
            sheet = export.pending.pop_front();
        }

        let mut notes = Vec::new();
        let libraries: BTreeSet<&str> = export
            .kept
            .iter()
            .map(|r| r.rsplit_once('/').map_or(r.as_str(), |(folder, _)| folder))
            .collect();
        if !libraries.is_empty() {
            let list: Vec<&str> = libraries.into_iter().collect();
            notes.push(format!(
                "xschem needs these libraries in its XSCHEM_LIBRARY_PATH, as the PDK's own xschemrc \
                 sets it: {}",
                list.join(", ")
            ));
        }
        for reference in &export.missing {
            notes.push(format!(
                "symbol `{reference}` was not found and is not in the export"
            ));
        }
        // The sheet to open comes first; its symbols were written before it.
        for reference in &export.hollow {
            notes.push(format!(
                "no sheet was found for the block `{reference}`: xschem writes a call to it and no \
                 contents"
            ));
        }
        let top_file = [format!("{top}.sch"), format!("{top}.sym")]
            .into_iter()
            .find(|f| export.files.iter().any(|(name, _)| name == f));
        export
            .files
            .sort_by_key(|(name, _)| Some(name) != top_file.as_ref());
        let files: Vec<Value> = export
            .files
            .into_iter()
            .map(|(name, text)| json!({ "name": name, "text": text }))
            .collect();
        Ok(json!({ "name": top, "top": top_file, "files": files, "notes": notes }))
    }

    /// `sheet` with references into the folder; what it uses is written or noted for later.
    fn sheet_for_xschem(
        &mut self,
        mut sheet: Schematic,
        export: &mut Export,
    ) -> Result<Schematic, EngineError> {
        for inst in &mut sheet.instances {
            self.instance_for_xschem(inst, export)?;
        }
        self.name_wires(&mut sheet, export)?;
        Ok(sheet)
    }

    fn instance_for_xschem(
        &mut self,
        inst: &mut Instance,
        export: &mut Export,
    ) -> Result<(), EngineError> {
        let reference = inst.symbol.clone();
        if reference.trim().is_empty() {
            return Ok(());
        }
        let _ = self.ensure_symbol_loaded(&reference);
        let mut tried = BTreeSet::new();
        let _ = self.ensure_instance_subcircuit_loaded(&reference, &inst.props, &mut tried);

        // Its own sheet, and whether it is named on the instance, on the symbol or by the symbol's name.
        let on_instance = instance_schematic_ref(&reference, &inst.props);
        let resolver = self.resolver();
        let symbol = resolve_instance_symbol(inst, &resolver).cloned();
        let target = resolve_subcircuit_sheet(inst, &resolver)
            .map(|t| (t.name, t.schematic.clone()))
            .map(|(name, sheet)| self.with_open_edits(name, sheet));

        if is_sheet_ref(&reference) {
            let Some((name, sheet)) = target else {
                export.missing.insert(reference);
                return Ok(());
            };
            let name = export.name_for(&name);
            inst.symbol = format!("./{name}.sch");
            export.sheet(&name, sheet);
            return Ok(());
        }
        let Some(mut symbol) = symbol else {
            export.missing.insert(reference);
            return Ok(());
        };
        if self.stays_in_its_library(&reference) || is_generator_ref(&reference) {
            export.kept.insert(reference);
            return Ok(());
        }
        let name = export.name_for(&reference);
        if let Some((sheet_ref, sheet)) = target {
            let by_instance = on_instance.is_some();
            let by_symbol = symbol
                .props
                .get("schematic")
                .is_some_and(|s| !s.trim().is_empty());
            if by_instance || by_symbol {
                let sheet_name = export.name_for(&sheet_ref);
                let file = format!("./{sheet_name}.sch");
                if by_instance {
                    inst.props.set("schematic", file);
                } else {
                    symbol.props.set("schematic", file);
                }
                export.sheet(&sheet_name, sheet);
            } else {
                export.sheet(&name, sheet);
            }
        } else if is_hollow(&symbol) {
            export.hollow.insert(reference);
        }
        if inst.embedded_symbol.is_none() {
            inst.symbol = format!("./{name}.sym");
            self.write_symbol(&name, symbol, export)?;
        }
        Ok(())
    }

    #[allow(clippy::unused_self)] // reads as the counterpart of the sheets
    fn write_symbol(
        &self,
        name: &str,
        mut symbol: Symbol,
        export: &mut Export,
    ) -> Result<(), EngineError> {
        // xschem reads a closing bracket right after a net name as part of the name.
        for key in ["format", "lvs_format"] {
            if let Some(format) = symbol.props.get(key).filter(|f| f.contains(":net_name]")) {
                let format = format.replace(":net_name]", ":net_name ]");
                symbol.props.set(key, format);
            }
        }
        let file = format!("{name}.sym");
        if export.written.insert(file.clone()) {
            export.add(file, &Document::Symbol(symbol))?;
        }
        Ok(())
    }

    /// The sheet as it is open now, when it is one of the sheets above the one shown, or that one.
    fn with_open_edits(&self, name: String, sheet: Schematic) -> (String, Schematic) {
        let below = self.hierarchy_stack.iter().skip(1).map(|e| &e.document);
        let open = self
            .hierarchy_stack
            .iter()
            .zip(below.chain(std::iter::once(&self.document)))
            .filter(|(entry, _)| entry.child_library_key == name)
            .filter_map(|(_, document)| document.as_schematic())
            .last();
        match open {
            Some(open) => (name, open.clone()),
            None => (name, sheet),
        }
    }

    /// Whether xschem has this symbol already: one of a library on this computer that was read from
    /// xschem's own format, as the PDKs' are, and not one of the design or of LunarSchem.
    fn stays_in_its_library(&self, reference: &str) -> bool {
        reference.contains('/')
            && !reference.ends_with(".lsym")
            && !reference.ends_with(".fsym")
            && !crate::is_builtin_path(reference)
            && !self.library.contains_symbol(reference)
            && self.external_symbols.contains_symbol(reference)
    }

    /// Give each net that is named only on its wires a label, which is what names a net in xschem.
    fn name_wires(&self, sheet: &mut Schematic, export: &mut Export) -> Result<(), EngineError> {
        let groups = wire_groups(&sheet.wires);
        let mut labelled: BTreeSet<(usize, String)> = BTreeSet::new();
        for inst in &sheet.instances {
            // Labels and ports have their one pin at their origin.
            if let Some(lab) = inst.props.get("lab") {
                for (wire, group) in sheet.wires.iter().zip(&groups) {
                    if touches(wire, inst.pos) {
                        labelled.insert((*group, lab.to_owned()));
                    }
                }
            }
        }
        let mut labels = Vec::new();
        for (wire, group) in sheet.wires.iter().zip(&groups) {
            let Some(lab) = sheet.wire_net_label(wire).filter(|l| !l.trim().is_empty()) else {
                continue;
            };
            if labelled.insert((*group, lab.to_owned())) {
                labels.push((wire.a, lab.to_owned()));
            }
        }
        if labels.is_empty() {
            return Ok(());
        }
        let Some(symbol) = self.resolver().resolve_symbol(LABEL).cloned() else {
            return Ok(());
        };
        let name = export.name_for(LABEL);
        self.write_symbol(&name, symbol, export)?;
        let used: BTreeSet<String> = sheet
            .instances
            .iter()
            .filter_map(|i| i.instance_name().map(str::to_owned))
            .collect();
        let mut free = (1..)
            .map(|n| format!("net{n}_label"))
            .filter(|n| !used.contains(n));
        for (pos, lab) in labels {
            let mut inst = Instance {
                symbol: format!("./{name}.sym"),
                pos,
                rot: Default::default(),
                flip: false,
                props: Default::default(),
                raw_text: None,
                embedded_symbol: None,
                label_offsets: BTreeMap::new(),
                hidden_labels: BTreeSet::new(),
            };
            inst.props.set("name", free.next().unwrap_or_default());
            inst.props.set("lab", lab);
            sheet.instances.push(inst);
        }
        Ok(())
    }
}

/// Whether a netlist has only a call to this block, with nothing that says what is in it.
fn is_hollow(symbol: &Symbol) -> bool {
    let says = |key: &str| symbol.props.get(key).is_some_and(|v| !v.trim().is_empty());
    symbol.props.get("type") == Some("subcircuit")
        && !says("device_model")
        && !says("spice_sym_def")
}

/// Whether `p` lies on the wire, ends included.
fn touches(wire: &Wire, p: lunarschem_core::Point) -> bool {
    const NEAR: f64 = 1e-6;
    let (a, b) = (wire.a, wire.b);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx.hypot(dy);
    if length < NEAR {
        return (p.x - a.x).hypot(p.y - a.y) < NEAR;
    }
    let off = ((p.x - a.x) * dy - (p.y - a.y) * dx).abs() / length;
    let along = ((p.x - a.x) * dx + (p.y - a.y) * dy) / length;
    off < NEAR && (-NEAR..=length + NEAR).contains(&along)
}

/// A number for each wire, the same for wires that touch each other.
fn wire_groups(wires: &[Wire]) -> Vec<usize> {
    let mut groups: Vec<usize> = (0..wires.len()).collect();
    if wires.len() > MAX_JOINED_WIRES {
        return groups;
    }
    for (i, w) in wires.iter().enumerate() {
        for (j, other) in wires.iter().enumerate().skip(i + 1) {
            let joined = touches(w, other.a)
                || touches(w, other.b)
                || touches(other, w.a)
                || touches(other, w.b);
            let pair = groups.get(i).copied().zip(groups.get(j).copied());
            if let Some((a, b)) = pair.filter(|(a, b)| joined && a != b) {
                for g in &mut groups {
                    if *g == b {
                        *g = a;
                    }
                }
            }
        }
    }
    groups
}

#[cfg(test)]
mod tests;
