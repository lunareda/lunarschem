// SPDX-License-Identifier: GPL-3.0-or-later
//! What the sources declare (`hdl.outline`), where a name comes from (`hdl.definition`) and the same
//! sources with a name changed (`hdl.rename`). None of them writes a file: a rename returns the new
//! texts, and whoever asked decides about them, as does `hdl.format`.

use std::collections::BTreeMap;

use lunarschem_hdl::{
    HdlSyntax, NamedSource, Place, definition, is_python, outline, rename, word_at,
};
use serde_json::{Value, json};

use super::hdl::{Sources, invalid, optional_string};
use crate::{EngineError, Session};

/// The parameters that point at a name in a source.
pub(super) fn place_properties() -> Value {
    json!({
        "path": { "type": "string", "description": "The source, as `files` or the project names it" },
        "line": { "type": "integer", "minimum": 1, "description": "The line of the name, from 1" },
        "column": { "type": "integer", "minimum": 1, "description": "A character of the name in its line, from 1" }
    })
}

pub(super) fn rename_properties() -> Value {
    let mut properties = place_properties();
    properties["name"] = json!({ "type": "string", "description": "The new name" });
    properties
}

/// The byte where `line` and `column` (characters, both from 1) are in `text`.
fn byte_at(text: &str, line: u64, column: u64) -> Option<usize> {
    let before = usize::try_from(line.checked_sub(1)?).ok()?;
    let mut lines = text.split_inclusive('\n');
    let start: usize = lines.by_ref().take(before).map(str::len).sum();
    let line = text.get(start..)?.lines().next().unwrap_or_default();
    let characters = usize::try_from(column.checked_sub(1)?).ok()?;
    let mut places = line.char_indices().map(|(at, _)| at).chain([line.len()]);
    Some(start.saturating_add(places.nth(characters)?))
}

/// The files with Verilog and VHDL names: a Python test has names of its own.
pub(super) fn named(sources: &Sources) -> Vec<NamedSource<'_>> {
    let files = sources.files.iter().filter(|file| !is_python(&file.path));
    files
        .map(|file| NamedSource {
            path: &file.path,
            text: &file.text,
        })
        .collect()
}

/// The source and the byte in it that the parameters point at.
pub(super) fn place(sources: &Sources, params: &Value) -> Result<(String, usize), EngineError> {
    let path = optional_string(params, "path")?
        .ok_or_else(|| invalid("missing string parameter `path`"))?;
    let text = sources
        .text(&path)
        .ok_or_else(|| invalid(format!("{path} is not among the sources")))?;
    let number = |key: &str| params.get(key).and_then(Value::as_u64);
    let at = number("line")
        .zip(number("column"))
        .and_then(|(line, column)| byte_at(text, line, column))
        .ok_or_else(|| invalid("`line` and `column` must be a place in the source"))?;
    Ok((path, at))
}

/// The character of its line, from 1, where `place` is.
pub(super) fn column_of(sources: &Sources, place: &Place) -> Option<usize> {
    let before = sources.text(&place.path)?.get(..place.start)?;
    let line = before.rsplit('\n').next()?;
    Some(line.chars().count().saturating_add(1))
}

/// The text laid out by Verible. Nothing is written.
pub(super) fn format(params: &Value) -> Result<Value, EngineError> {
    let path = optional_string(params, "path")?
        .ok_or_else(|| invalid("missing string parameter `path`"))?;
    let text = params.get("text").and_then(Value::as_str);
    let text = text.ok_or_else(|| invalid("missing string parameter `text`"))?;
    let new = format_source(&path, text)?;
    Ok(json!({ "changed": new != text, "text": new }))
}

#[cfg(not(target_arch = "wasm32"))]
fn format_source(path: &str, text: &str) -> Result<String, EngineError> {
    Ok(lunarschem_hdl::native::format_source(path, text)?)
}

#[cfg(target_arch = "wasm32")]
fn format_source(_path: &str, _text: &str) -> Result<String, EngineError> {
    Err(invalid("not supported yet: formatting in a browser"))
}

impl Session {
    pub(super) fn cmd_hdl_outline(&self, params: &Value) -> Result<Value, EngineError> {
        let sources = self.hdl_sources(params)?;
        let listed: Vec<Value> = named(&sources)
            .iter()
            .map(|source| {
                let read = outline(HdlSyntax::for_path(source.path), source.text);
                json!({ "path": source.path, "symbols": read.symbols })
            })
            .collect();
        Ok(json!({ "sources": listed }))
    }

    pub(super) fn cmd_hdl_definition(&self, params: &Value) -> Result<Value, EngineError> {
        let sources = self.hdl_sources(params)?;
        let (path, at) = place(&sources, params)?;
        let found = definition(&named(&sources), &path, at);
        let column = found.as_ref().and_then(|found| column_of(&sources, found));
        Ok(match found {
            Some(found) => json!({
                "found": true,
                "path": found.path,
                "line": found.line,
                "column": column,
                "kind": found.kind,
            }),
            None => json!({ "found": false }),
        })
    }

    pub(super) fn cmd_hdl_rename(&self, params: &Value) -> Result<Value, EngineError> {
        let sources = self.hdl_sources(params)?;
        let (path, at) = place(&sources, params)?;
        let new = optional_string(params, "name")?
            .ok_or_else(|| invalid("missing string parameter `name`"))?;
        let edits = rename(&named(&sources), &path, at, &new)?;
        let old = sources
            .text(&path)
            .and_then(|text| word_at(text, at))
            .map_or(0, |word| word.text.len());
        let mut texts: BTreeMap<&str, (String, usize)> = BTreeMap::new();
        // From the end, so that the places before an edit stay right.
        for edit in edits.iter().rev() {
            let entry = texts.entry(edit.path.as_str()).or_insert_with(|| {
                let text = sources.text(&edit.path).unwrap_or_default();
                (text.to_owned(), 0)
            });
            let range = edit.start..edit.start.saturating_add(old);
            if entry.0.get(range.clone()).is_some() {
                entry.0.replace_range(range, &new);
                entry.1 = entry.1.saturating_add(1);
            }
        }
        let files: Vec<Value> = texts
            .into_iter()
            .map(|(path, (text, count))| json!({ "path": path, "text": text, "changes": count }))
            .collect();
        Ok(json!({ "changes": edits.len(), "files": files }))
    }
}
