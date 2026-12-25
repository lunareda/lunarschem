// SPDX-License-Identifier: GPL-3.0-or-later
//! From a name in a source to the same thing in a waveform or a finished layout, and back (ADR 0042).
//!
//! `hdl.path.*` go through the modules: `tb.dut.count` is `count` of the module that `dut` is made of.
//! `hdl.layout.find` and `hdl.layout.at` read the names of a block's wires and cells from the DEF file
//! that the flow leaves beside its GDSII, in the same coordinates.

use ferrolayout::{Hierarchy, Layout, find_names, names_at};
use ferrolayout_verify::{FileStamp, LayoutSource, load_layout_with};
use ferroschem_hdl::Paths;
use serde_json::{Value, json};

use super::hdl::{invalid, optional_string, schema};
use super::hdl_names::{column_of, named, place, place_properties};
use crate::registry::CommandMeta;
use crate::{EngineError, Session};

/// A block whose names were read, kept until its file changes.
#[derive(Debug)]
pub(crate) struct NamedBlock {
    path: String,
    stamp: Option<FileStamp>,
    layout: Layout,
    hierarchy: Hierarchy,
}

fn required(params: &Value, key: &str) -> Result<String, EngineError> {
    optional_string(params, key)?
        .ok_or_else(|| invalid(format!("missing string parameter `{key}`")))
}

pub(super) fn metas(
    meta: impl Fn(&'static str, &'static str, Value) -> CommandMeta,
) -> Vec<CommandMeta> {
    let mut listed = place_properties();
    listed["top"] = json!({ "type": "string", "description": "The module the names start in; the one no other uses by default" });
    let layout = json!({ "type": "string", "description": "The block's .def file, or its .gds with the .def beside it" });
    vec![
        meta(
            "hdl.path.find",
            "Find Where a Signal Path Is Declared",
            schema(json!({
                "path": { "type": "string", "description": "As a waveform or layout has it, such as tb.dut.count[3]" },
                "top": { "type": "string", "description": "The module the path starts in; without it the path starts with a module" }
            })),
        ),
        meta(
            "hdl.path.list",
            "List What a Name Is Called in the Design",
            schema(listed),
        ),
        meta(
            "hdl.layout.find",
            "Find Nets and Cells of a Made Layout by Name",
            json!({
                "type": "object",
                "properties": {
                    "layout": layout.clone(),
                    "names": { "type": "array", "items": { "type": "string" }, "description": "Nets or instances; a bus stands for its bits" }
                },
                "required": ["layout", "names"]
            }),
        ),
        meta(
            "hdl.layout.at",
            "Name the Net and Cell at a Place of a Made Layout",
            json!({
                "type": "object",
                "properties": {
                    "layout": layout,
                    "at": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "In micrometres" },
                    "layer": { "type": "array", "items": { "type": "integer" }, "minItems": 2, "maxItems": 2, "description": "GDSII layer and datatype of the wire that is meant" }
                },
                "required": ["layout", "at"]
            }),
        ),
    ]
}

impl Session {
    pub(super) fn cmd_hdl_path_find(&self, params: &Value) -> Result<Value, EngineError> {
        let path = required(params, "path")?;
        let top = optional_string(params, "top")?;
        let sources = self.hdl_sources(params)?;
        let found = Paths::new(&named(&sources)).find(top.as_deref(), &path);
        Ok(match found {
            Some(place) => json!({
                "found": true,
                "path": place.path,
                "line": place.line,
                "column": column_of(&sources, &place),
                "kind": place.kind,
            }),
            None => json!({ "found": false }),
        })
    }

    pub(super) fn cmd_hdl_path_list(&self, params: &Value) -> Result<Value, EngineError> {
        let sources = self.hdl_sources(params)?;
        let (path, at) = place(&sources, params)?;
        let sources = named(&sources);
        let Some((module, name)) = ferroschem_hdl::name_at(&sources, &path, at) else {
            return Err(invalid("there is no name of a signal or an instance there"));
        };
        let paths = Paths::new(&sources);
        if let Some(signals) = params.get("signals").and_then(Value::as_array) {
            let signals: Vec<&str> = signals.iter().filter_map(Value::as_str).collect();
            let found = paths.signals(&module, &name, &signals);
            return Ok(json!({ "module": module, "name": name, "signals": found }));
        }
        let top = match optional_string(params, "top")? {
            Some(top) => top,
            None => match paths.tops().as_slice() {
                [top] => (*top).to_owned(),
                tops => {
                    return Err(invalid(format!(
                        "in which design? Give `top`: {}",
                        tops.join(", ")
                    )));
                }
            },
        };
        let names = paths.names(&top, &module, &name);
        Ok(json!({ "top": top, "module": module, "name": name, "names": names }))
    }

    /// The names of the block whose files `layout` is one of.
    fn named_block(&mut self, params: &Value) -> Result<&NamedBlock, EngineError> {
        let given = required(params, "layout")?;
        let stem = given.strip_suffix(".gz").unwrap_or(&given);
        let stem = stem.rsplit_once('.').map_or(stem, |(stem, _)| stem);
        let host = self.require_tool_host()?;
        let source = LayoutSource::find(host.as_ref(), &format!("{stem}.def")).map_err(|_| {
            invalid(format!(
                "`{given}` has no .def file beside it, which holds the names of its wires"
            ))
        })?;
        let stamp = host.stamp(&source.path);
        let known = self.hdl_block.as_ref();
        if known.is_none_or(|b| b.path != source.path || b.stamp != stamp) {
            let layout = load_layout_with(host.as_ref(), &source, self.pdk_choice(params)?)?;
            self.hdl_block = Some(NamedBlock {
                path: source.path,
                stamp,
                hierarchy: Hierarchy::new(&layout),
                layout,
            });
        }
        self.hdl_block
            .as_ref()
            .ok_or_else(|| invalid("the names of the layout were not read"))
    }

    pub(super) fn cmd_hdl_layout_find(&mut self, params: &Value) -> Result<Value, EngineError> {
        let names = params.get("names").and_then(Value::as_array);
        let names = names.ok_or_else(|| invalid("missing array parameter `names`"))?;
        let names: Vec<String> = names
            .iter()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect();
        let block = self.named_block(params)?;
        let (layout, dbu) = (&block.layout, block.layout.dbu_um);
        let found = find_names(layout, &block.hierarchy, &layout.name, &names);
        let outlines: Vec<Vec<[f64; 2]>> = found
            .into_iter()
            .map(|outline| {
                outline
                    .into_iter()
                    .map(|(x, y)| [x * dbu, y * dbu])
                    .collect()
            })
            .collect();
        Ok(json!({ "cell": layout.name, "outlines_um": outlines }))
    }

    pub(super) fn cmd_hdl_layout_at(&mut self, params: &Value) -> Result<Value, EngineError> {
        let pair = |key: &str| {
            let list = params.get(key)?.as_array()?;
            let [a, b] = list.as_slice() else {
                return None;
            };
            Some((a.as_f64()?, b.as_f64()?))
        };
        let (x, y) = pair("at").ok_or_else(|| invalid("`at` must be two numbers"))?;
        #[allow(clippy::cast_possible_truncation)] // a number that is no layer finds none
        let layer = pair("layer").map(|(l, d)| (l as i32, d as i32));
        let block = self.named_block(params)?;
        let (layout, dbu) = (&block.layout, block.layout.dbu_um);
        let at = names_at(
            layout,
            &block.hierarchy,
            &layout.name,
            (x / dbu, y / dbu),
            layer,
        );
        let (instance, cell) = at.instance.unzip();
        Ok(json!({ "top": layout.name, "net": at.net, "instance": instance, "cell": cell }))
    }
}
