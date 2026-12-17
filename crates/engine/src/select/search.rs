// SPDX-License-Identifier: GPL-3.0-or-later
//! Literal and regex Find & Replace across the active sheet or full hierarchy
//! (`doc.find`, `doc.replace`) with single-undo cross-sheet rollback.

use std::collections::{BTreeMap, BTreeSet};

use ferroschem_core::{
    Document, Graphics, Point, Properties, Schematic, SymbolResolver, resolve_subcircuit_sheet,
};
use ferroschem_render::MAX_TRANSFORM_DEPTH;
use regex_lite::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{EngineError, Session, parse_bool_param, parse_u32_param};

/// Maximum search query / regex pattern length in bytes.
pub const MAX_QUERY_LEN: usize = 512;
/// Hard cap on returned find matches.
pub const MAX_FIND_RESULTS: usize = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchScope {
    Sheet,
    Hierarchy,
}

impl SearchScope {
    fn parse(raw: Option<&str>) -> Result<Self, EngineError> {
        match raw {
            None | Some("sheet") => Ok(Self::Sheet),
            Some("hierarchy") => Ok(Self::Hierarchy),
            Some(other) => Err(EngineError::InvalidParams(format!(
                "unknown scope `{other}` (expected \"sheet\" or \"hierarchy\")"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SearchTargets {
    instance_prop: bool,
    symbol: bool,
    wire_prop: bool,
    text: bool,
    pin: bool,
}

impl Default for SearchTargets {
    fn default() -> Self {
        Self {
            instance_prop: true,
            symbol: true,
            wire_prop: true,
            text: true,
            pin: true,
        }
    }
}

impl SearchTargets {
    fn parse(raw: Option<&Value>) -> Result<Self, EngineError> {
        let Some(v) = raw.filter(|v| !v.is_null()) else {
            return Ok(Self::default());
        };
        let arr = v
            .as_array()
            .ok_or_else(|| EngineError::InvalidParams("`targets` must be an array".into()))?;
        if arr.is_empty() {
            return Err(EngineError::InvalidParams(
                "`targets` array must not be empty".into(),
            ));
        }
        let mut out = Self {
            instance_prop: false,
            symbol: false,
            wire_prop: false,
            text: false,
            pin: false,
        };
        for item in arr {
            let s = item.as_str().ok_or_else(|| {
                EngineError::InvalidParams("`targets` entries must be strings".into())
            })?;
            match s {
                "instance_prop" => out.instance_prop = true,
                "symbol" => out.symbol = true,
                "wire_prop" => out.wire_prop = true,
                "text" => out.text = true,
                "pin" => out.pin = true,
                other => {
                    return Err(EngineError::InvalidParams(format!(
                        "unknown search target `{other}`"
                    )));
                }
            }
        }
        Ok(out)
    }
}

#[derive(Debug, Clone)]
struct CompiledMatcher {
    regex: Regex,
}

impl CompiledMatcher {
    fn compile(
        query: &str,
        use_regex: bool,
        case_sensitive: bool,
        whole_word: bool,
    ) -> Result<Self, EngineError> {
        if query.is_empty() {
            return Err(EngineError::InvalidParams(
                "`query` must be non-empty".into(),
            ));
        }
        if query.len() > MAX_QUERY_LEN {
            return Err(EngineError::InvalidParams(format!(
                "`query` exceeds maximum length of {MAX_QUERY_LEN} bytes"
            )));
        }
        let core = if use_regex {
            query.to_owned()
        } else {
            regex_lite::escape(query)
        };
        let pattern = if whole_word {
            format!(r"\b(?:{core})\b")
        } else {
            core
        };
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!case_sensitive)
            .size_limit(1 << 20)
            .build()
            .map_err(|e| EngineError::InvalidParams(format!("invalid search pattern: {e}")))?;
        Ok(Self { regex })
    }

    fn is_match(&self, haystack: &str) -> bool {
        self.regex.is_match(haystack)
    }

    fn replace_all(&self, haystack: &str, replacement: &str, literal_replacement: bool) -> String {
        if literal_replacement {
            self.regex
                .replace_all(haystack, regex_lite::NoExpand(replacement))
                .into_owned()
        } else {
            self.regex.replace_all(haystack, replacement).into_owned()
        }
    }
}

/// One structured search match returned by `doc.find` / `doc.replace`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindMatch {
    pub sheet: String,
    pub hier_path: Vec<String>,
    pub target_kind: String,
    pub index: usize,
    pub field: String,
    pub matched_text: String,
    pub pos: [f64; 2],
}

fn wire_midpoint(a: Point, b: Point) -> [f64; 2] {
    [0.5 * (a.x + b.x), 0.5 * (a.y + b.y)]
}

#[allow(clippy::too_many_arguments)]
fn search_props(
    props: &Properties,
    prop_key_filter: Option<&str>,
    matcher: &CompiledMatcher,
    sheet: &str,
    hier_path: &[String],
    target_kind: &str,
    index: usize,
    pos: [f64; 2],
    max_results: usize,
    out: &mut Vec<FindMatch>,
) {
    for (k, v) in props.iter() {
        if out.len() >= max_results {
            return;
        }
        if prop_key_filter.is_some_and(|fk| fk != k) {
            continue;
        }
        if matcher.is_match(v) {
            out.push(FindMatch {
                sheet: sheet.to_owned(),
                hier_path: hier_path.to_vec(),
                target_kind: target_kind.to_owned(),
                index,
                field: format!("prop:{k}"),
                matched_text: v.to_owned(),
                pos,
            });
        }
    }
}

fn search_graphics(
    g: &Graphics,
    targets: SearchTargets,
    matcher: &CompiledMatcher,
    sheet: &str,
    hier_path: &[String],
    max_results: usize,
    out: &mut Vec<FindMatch>,
) {
    if !targets.text {
        return;
    }
    for (idx, txt) in g.texts.iter().enumerate() {
        if out.len() >= max_results {
            return;
        }
        if matcher.is_match(&txt.text) {
            out.push(FindMatch {
                sheet: sheet.to_owned(),
                hier_path: hier_path.to_vec(),
                target_kind: "text".to_owned(),
                index: idx,
                field: "text".to_owned(),
                matched_text: txt.text.clone(),
                pos: [txt.pos.x, txt.pos.y],
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn find_in_schematic(
    sch: &Schematic,
    sheet: &str,
    hier_path: &[String],
    matcher: &CompiledMatcher,
    prop_key_filter: Option<&str>,
    targets: SearchTargets,
    max_results: usize,
    out: &mut Vec<FindMatch>,
) {
    for (idx, inst) in sch.instances.iter().enumerate() {
        if out.len() >= max_results {
            return;
        }
        let pos = [inst.pos.x, inst.pos.y];
        if targets.symbol && prop_key_filter.is_none() && matcher.is_match(&inst.symbol) {
            out.push(FindMatch {
                sheet: sheet.to_owned(),
                hier_path: hier_path.to_vec(),
                target_kind: "instance".to_owned(),
                index: idx,
                field: "symbol".to_owned(),
                matched_text: inst.symbol.clone(),
                pos,
            });
        }
        if targets.instance_prop {
            search_props(
                &inst.props,
                prop_key_filter,
                matcher,
                sheet,
                hier_path,
                "instance",
                idx,
                pos,
                max_results,
                out,
            );
        }
    }

    if targets.wire_prop {
        for (idx, wire) in sch.wires.iter().enumerate() {
            if out.len() >= max_results {
                return;
            }
            search_props(
                &wire.props,
                prop_key_filter,
                matcher,
                sheet,
                hier_path,
                "wire",
                idx,
                wire_midpoint(wire.a, wire.b),
                max_results,
                out,
            );
        }
    }

    search_graphics(
        &sch.graphics,
        targets,
        matcher,
        sheet,
        hier_path,
        max_results,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
fn find_in_document_tree(
    doc: &Document,
    resolver: &dyn SymbolResolver,
    sheet: &str,
    hier_path: &[String],
    scope: SearchScope,
    matcher: &CompiledMatcher,
    prop_key_filter: Option<&str>,
    targets: SearchTargets,
    max_results: usize,
    visited: &mut BTreeSet<String>,
    depth: usize,
    out: &mut Vec<FindMatch>,
) {
    if out.len() >= max_results || depth > MAX_TRANSFORM_DEPTH {
        return;
    }
    match doc {
        Document::Schematic(sch) => {
            find_in_schematic(
                sch,
                sheet,
                hier_path,
                matcher,
                prop_key_filter,
                targets,
                max_results,
                out,
            );
            if scope == SearchScope::Hierarchy {
                for (idx, inst) in sch.instances.iter().enumerate() {
                    if out.len() >= max_results {
                        return;
                    }
                    if let Some(sub) = resolve_subcircuit_sheet(inst, resolver)
                        && visited.insert(sub.name.clone())
                    {
                        let mut child_path = hier_path.to_vec();
                        let label = inst
                            .instance_name()
                            .map_or_else(|| format!("inst{idx}"), str::to_owned);
                        child_path.push(label);
                        find_in_schematic(
                            sub.schematic,
                            &sub.name,
                            &child_path,
                            matcher,
                            prop_key_filter,
                            targets,
                            max_results,
                            out,
                        );
                        // Recurse deeper for nested subcircuits.
                        for (ci, cinst) in sub.schematic.instances.iter().enumerate() {
                            if let Some(grand) = resolve_subcircuit_sheet(cinst, resolver)
                                && visited.insert(grand.name.clone())
                            {
                                let mut grand_path = child_path.clone();
                                let clabel = cinst
                                    .instance_name()
                                    .map_or_else(|| format!("inst{ci}"), str::to_owned);
                                grand_path.push(clabel);
                                let grand_doc = Document::Schematic(grand.schematic.clone());
                                find_in_document_tree(
                                    &grand_doc,
                                    resolver,
                                    &grand.name,
                                    &grand_path,
                                    scope,
                                    matcher,
                                    prop_key_filter,
                                    targets,
                                    max_results,
                                    visited,
                                    depth + 1,
                                    out,
                                );
                            }
                        }
                    }
                }
            }
        }
        Document::Symbol(sym) => {
            if targets.pin && prop_key_filter.is_none() {
                for (idx, pin) in sym.pins.iter().enumerate() {
                    if out.len() >= max_results {
                        return;
                    }
                    if matcher.is_match(&pin.name) {
                        out.push(FindMatch {
                            sheet: sheet.to_owned(),
                            hier_path: hier_path.to_vec(),
                            target_kind: "pin".to_owned(),
                            index: idx,
                            field: "pin_name".to_owned(),
                            matched_text: pin.name.clone(),
                            pos: [pin.pos.x, pin.pos.y],
                        });
                    }
                }
            }
            search_graphics(
                &sym.graphics,
                targets,
                matcher,
                sheet,
                hier_path,
                max_results,
                out,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn replace_in_props(
    props: &mut Properties,
    prop_key_filter: Option<&str>,
    matcher: &CompiledMatcher,
    replacement: &str,
    literal_replacement: bool,
    sheet: &str,
    hier_path: &[String],
    target_kind: &str,
    index: usize,
    pos: [f64; 2],
    matches: &mut Vec<FindMatch>,
) -> usize {
    let keys_and_vals: Vec<(String, String)> = props
        .iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let mut count = 0usize;
    for (k, v) in keys_and_vals {
        if prop_key_filter.is_some_and(|fk| fk != k) {
            continue;
        }
        if matcher.is_match(&v) {
            let next = matcher.replace_all(&v, replacement, literal_replacement);
            if next != v {
                props.set(&k, &next);
                count += 1;
                matches.push(FindMatch {
                    sheet: sheet.to_owned(),
                    hier_path: hier_path.to_vec(),
                    target_kind: target_kind.to_owned(),
                    index,
                    field: format!("prop:{k}"),
                    matched_text: next,
                    pos,
                });
            }
        }
    }
    count
}

#[allow(clippy::too_many_arguments)]
fn replace_in_schematic(
    sch: &mut Schematic,
    sheet: &str,
    hier_path: &[String],
    matcher: &CompiledMatcher,
    replacement: &str,
    literal_replacement: bool,
    prop_key_filter: Option<&str>,
    targets: SearchTargets,
    matches: &mut Vec<FindMatch>,
) -> usize {
    let mut count = 0usize;
    for (idx, inst) in sch.instances.iter_mut().enumerate() {
        let pos = [inst.pos.x, inst.pos.y];
        if targets.symbol && prop_key_filter.is_none() && matcher.is_match(&inst.symbol) {
            let next = matcher.replace_all(&inst.symbol, replacement, literal_replacement);
            if next != inst.symbol {
                inst.symbol = next.clone();
                count += 1;
                matches.push(FindMatch {
                    sheet: sheet.to_owned(),
                    hier_path: hier_path.to_vec(),
                    target_kind: "instance".to_owned(),
                    index: idx,
                    field: "symbol".to_owned(),
                    matched_text: next,
                    pos,
                });
            }
        }
        if targets.instance_prop {
            count += replace_in_props(
                &mut inst.props,
                prop_key_filter,
                matcher,
                replacement,
                literal_replacement,
                sheet,
                hier_path,
                "instance",
                idx,
                pos,
                matches,
            );
        }
    }
    if targets.wire_prop {
        for (idx, wire) in sch.wires.iter_mut().enumerate() {
            count += replace_in_props(
                &mut wire.props,
                prop_key_filter,
                matcher,
                replacement,
                literal_replacement,
                sheet,
                hier_path,
                "wire",
                idx,
                wire_midpoint(wire.a, wire.b),
                matches,
            );
        }
    }
    if targets.text {
        for (idx, txt) in sch.graphics.texts.iter_mut().enumerate() {
            if matcher.is_match(&txt.text) {
                let next = matcher.replace_all(&txt.text, replacement, literal_replacement);
                if next != txt.text {
                    txt.text = next.clone();
                    count += 1;
                    matches.push(FindMatch {
                        sheet: sheet.to_owned(),
                        hier_path: hier_path.to_vec(),
                        target_kind: "text".to_owned(),
                        index: idx,
                        field: "text".to_owned(),
                        matched_text: next,
                        pos: [txt.pos.x, txt.pos.y],
                    });
                }
            }
        }
    }
    count
}

fn collect_reachable_subcircuits(
    root: &Schematic,
    resolver: &dyn SymbolResolver,
    visited: &mut BTreeSet<String>,
    out: &mut Vec<(String, Vec<String>, Schematic)>,
    hier_path: &[String],
    depth: usize,
) {
    if depth >= MAX_TRANSFORM_DEPTH {
        return;
    }
    for (idx, inst) in root.instances.iter().enumerate() {
        if let Some(target) = resolve_subcircuit_sheet(inst, resolver)
            && visited.insert(target.name.clone())
        {
            let mut next_path = hier_path.to_vec();
            let label = inst
                .instance_name()
                .map_or_else(|| format!("inst{idx}"), str::to_owned);
            next_path.push(label);
            let cloned = target.schematic.clone();
            collect_reachable_subcircuits(
                target.schematic,
                resolver,
                visited,
                out,
                &next_path,
                depth + 1,
            );
            out.push((target.name, next_path, cloned));
        }
    }
}

struct SearchParams<'a> {
    matcher: CompiledMatcher,
    scope: SearchScope,
    prop_key: Option<String>,
    targets: SearchTargets,
    use_regex: bool,
    _marker: std::marker::PhantomData<&'a ()>,
}

fn parse_search_params(params: &Value) -> Result<SearchParams<'_>, EngineError> {
    let query = params
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| EngineError::InvalidParams("missing string parameter `query`".into()))?;
    let scope = SearchScope::parse(params.get("scope").and_then(Value::as_str))?;
    let use_regex = parse_bool_param(params, "regex", false)?;
    let case_sensitive = parse_bool_param(params, "case_sensitive", false)?;
    let whole_word = parse_bool_param(params, "whole_word", false)?;
    let prop_key = match params.get("prop_key") {
        None | Some(Value::Null) => None,
        Some(v) => v
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    };
    let targets = SearchTargets::parse(params.get("targets"))?;
    let matcher = CompiledMatcher::compile(query, use_regex, case_sensitive, whole_word)?;
    Ok(SearchParams {
        matcher,
        scope,
        prop_key,
        targets,
        use_regex,
        _marker: std::marker::PhantomData,
    })
}

impl Session {
    pub(crate) fn cmd_doc_find(&self, params: &Value) -> Result<Value, EngineError> {
        let sp = parse_search_params(params)?;
        let max_results = usize::try_from(parse_u32_param(params, "max_results", 500)?)
            .unwrap_or(500)
            .clamp(1, MAX_FIND_RESULTS);

        let root_name = self
            .document_name
            .clone()
            .unwrap_or_else(|| "top".to_owned());
        let mut visited = BTreeSet::new();
        visited.insert(root_name.clone());
        let mut matches = Vec::new();
        let resolver = self.resolver();
        find_in_document_tree(
            &self.document,
            &resolver,
            &root_name,
            &[],
            sp.scope,
            &sp.matcher,
            sp.prop_key.as_deref(),
            sp.targets,
            max_results,
            &mut visited,
            0,
            &mut matches,
        );

        let truncated = matches.len() >= max_results;
        Ok(json!({
            "count": matches.len(),
            "truncated": truncated,
            "matches": matches,
        }))
    }

    pub(crate) fn cmd_doc_replace(&mut self, params: &Value) -> Result<Value, EngineError> {
        let sp = parse_search_params(params)?;
        let replacement = params
            .get("replacement")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                EngineError::InvalidParams("missing string parameter `replacement`".into())
            })?;
        let dry_run = parse_bool_param(params, "dry_run", false)?;
        let literal_replacement = !sp.use_regex;

        if self.in_batch && sp.scope == SearchScope::Hierarchy {
            return Err(EngineError::InvalidParams(
                "`doc.replace` with `scope: \"hierarchy\"` is not allowed inside a batch or AI proposal"
                    .into(),
            ));
        }

        let root_name = self
            .document_name
            .clone()
            .unwrap_or_else(|| "top".to_owned());

        if dry_run {
            let mut visited = BTreeSet::new();
            visited.insert(root_name.clone());
            let mut matches = Vec::new();
            let resolver = self.resolver();
            find_in_document_tree(
                &self.document,
                &resolver,
                &root_name,
                &[],
                sp.scope,
                &sp.matcher,
                sp.prop_key.as_deref(),
                sp.targets,
                MAX_FIND_RESULTS,
                &mut visited,
                0,
                &mut matches,
            );
            return Ok(json!({
                "dry_run": true,
                "replaced_count": matches.len(),
                "matches": matches,
                "revision": self.revision(),
            }));
        }

        let mut matches = Vec::new();
        let mut replaced_count = 0usize;
        let mut sheets_modified = Vec::new();
        let mut library_deltas: BTreeMap<String, (Schematic, Schematic)> = BTreeMap::new();
        let mut library_unsaved_before: BTreeMap<String, bool> = BTreeMap::new();

        // Snapshot subcircuits first if hierarchy scope is active.
        let subcircuits = if sp.scope == SearchScope::Hierarchy {
            if let Document::Schematic(sch) = &self.document {
                let resolver = self.resolver();
                let mut visited = BTreeSet::new();
                visited.insert(root_name.clone());
                let mut subs = Vec::new();
                collect_reachable_subcircuits(sch, &resolver, &mut visited, &mut subs, &[], 0);
                subs
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        // 1. Replace in active document.
        let active_replaced = match &mut self.document {
            Document::Schematic(sch) => replace_in_schematic(
                sch,
                &root_name,
                &[],
                &sp.matcher,
                replacement,
                literal_replacement,
                sp.prop_key.as_deref(),
                sp.targets,
                &mut matches,
            ),
            Document::Symbol(sym) => {
                let mut cnt = 0usize;
                if sp.targets.pin && sp.prop_key.is_none() {
                    for (idx, pin) in sym.pins.iter_mut().enumerate() {
                        if sp.matcher.is_match(&pin.name) {
                            let next =
                                sp.matcher
                                    .replace_all(&pin.name, replacement, literal_replacement);
                            if next != pin.name {
                                pin.name = next.clone();
                                cnt += 1;
                                matches.push(FindMatch {
                                    sheet: root_name.clone(),
                                    hier_path: Vec::new(),
                                    target_kind: "pin".to_owned(),
                                    index: idx,
                                    field: "pin_name".to_owned(),
                                    matched_text: next,
                                    pos: [pin.pos.x, pin.pos.y],
                                });
                            }
                        }
                    }
                }
                if sp.targets.text {
                    for (idx, txt) in sym.graphics.texts.iter_mut().enumerate() {
                        if sp.matcher.is_match(&txt.text) {
                            let next =
                                sp.matcher
                                    .replace_all(&txt.text, replacement, literal_replacement);
                            if next != txt.text {
                                txt.text = next.clone();
                                cnt += 1;
                                matches.push(FindMatch {
                                    sheet: root_name.clone(),
                                    hier_path: Vec::new(),
                                    target_kind: "text".to_owned(),
                                    index: idx,
                                    field: "text".to_owned(),
                                    matched_text: next,
                                    pos: [txt.pos.x, txt.pos.y],
                                });
                            }
                        }
                    }
                }
                cnt
            }
        };
        if active_replaced > 0 {
            replaced_count += active_replaced;
            sheets_modified.push(root_name);
        }

        // 2. Replace in reachable library subcircuits when `scope == Hierarchy`.
        for (sub_name, sub_path, mut sub_after) in subcircuits {
            let sub_before = sub_after.clone();
            let sub_replaced = replace_in_schematic(
                &mut sub_after,
                &sub_name,
                &sub_path,
                &sp.matcher,
                replacement,
                literal_replacement,
                sp.prop_key.as_deref(),
                sp.targets,
                &mut matches,
            );
            if sub_replaced > 0 {
                replaced_count += sub_replaced;
                sheets_modified.push(sub_name.clone());
                let was_unsaved = self.unsaved_sheets.contains(&sub_name);
                library_unsaved_before.insert(sub_name.clone(), was_unsaved);
                self.unsaved_sheets.insert(sub_name.clone());
                self.library
                    .insert_schematic(sub_name.clone(), sub_after.clone());
                library_deltas.insert(sub_name, (sub_before, sub_after));
            }
        }

        if replaced_count > 0 && !self.in_batch {
            let label = if library_deltas.is_empty() {
                "Replace"
            } else {
                "Replace in hierarchy"
            };
            self.record_history_with_library_deltas(
                label,
                "doc.replace",
                false,
                1,
                library_deltas,
                library_unsaved_before,
            );
        }

        Ok(json!({
            "dry_run": false,
            "replaced_count": replaced_count,
            "sheets_modified": sheets_modified,
            "matches": matches,
            "revision": self.revision(),
        }))
    }
}
