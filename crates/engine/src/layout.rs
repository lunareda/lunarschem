// SPDX-License-Identifier: GPL-3.0-or-later
//! Layout commands (`layout.*`): load a chip layout next to the schematic, look into it, draw it.
//!
//! A layout is read-only and not part of the document: loading one is no edit and has no undo step.

use std::collections::HashSet;
use std::sync::Arc;

use ferroschem_layout_view::{
    BBox, DisplayOptions, Hierarchy, LayerStyle, Layout, MarkerShape, RenderOptions, build_display,
    parse_gds, parse_lyp, render_png, render_svg,
};
use ferroschem_verify::{LayoutSource, Pdk, ToolHost, VerifyError, find_pdk, load_layout};
use serde_json::{Value, json};

use crate::registry::CommandMeta;
use crate::{EngineError, Session, base64, parse_bool_param, parse_u32_param};

/// The layout shown next to the schematic.
#[derive(Debug)]
pub struct LoadedLayout {
    pub layout: Layout,
    pub hierarchy: Hierarchy,
    pub styles: Vec<LayerStyle>,
    /// The file it came from; `None` when it was handed over as data.
    pub path: Option<String>,
    /// The cell commands use when none is named.
    pub top: String,
    /// Results of the last DRC run, in database units of `top`.
    pub markers: Vec<MarkerShape>,
}

pub(crate) fn catalog() -> Vec<CommandMeta> {
    let cell = json!({ "type": "string", "description": "Cell name; the top cell by default" });
    let meta = |id, label, params_schema| CommandMeta {
        id,
        label,
        category: "layout",
        mutates_document: false,
        params_schema,
    };
    vec![
        meta(
            "layout.load",
            "Load Layout",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "A .gds or .mag file" },
                    "data_base64": { "type": "string", "description": "GDSII contents instead of a path" },
                    "name": { "type": "string", "description": "Name shown for data_base64" },
                    "cell": cell,
                    "pdk": { "type": "string", "description": "PDK for layer names and library cells" },
                    "pdk_root": { "type": "string" },
                    "layer_properties": { "type": "string", "description": "A KLayout .lyp file" }
                }
            }),
        ),
        meta(
            "layout.inspect",
            "Inspect Layout",
            json!({
                "type": "object",
                "properties": {
                    "cell": cell,
                    "cells": { "type": "boolean", "description": "List every cell with its box" }
                }
            }),
        ),
        meta(
            "layout.render",
            "Render Layout",
            json!({
                "type": "object",
                "properties": {
                    "cell": cell,
                    "format": { "type": "string", "enum": ["png", "svg"] },
                    "width": { "type": "integer", "minimum": 1 },
                    "height": { "type": "integer", "minimum": 1 },
                    "view": {
                        "type": "array",
                        "items": { "type": "number" },
                        "description": "Part to show: [x0, y0, x1, y1] in micrometres"
                    },
                    "layers": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Only these layers, as \"68/20\" or a name"
                    },
                    "markers": { "type": "boolean", "description": "Draw the last DRC results on top" }
                }
            }),
        ),
        meta(
            "layout.close",
            "Close Layout",
            json!({ "type": "object", "properties": {} }),
        ),
    ]
}

pub(crate) fn optional_str<'a>(
    params: &'a Value,
    key: &str,
) -> Result<Option<&'a str>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(Some)
            .ok_or_else(|| {
                EngineError::InvalidParams(format!("`{key}` must be a string that is not empty"))
            }),
    }
}

fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::InvalidParams(message.into())
}

impl Session {
    /// Attach or clear the access to files and layout tools used by `layout.*` and `verify.*`.
    pub fn set_tool_host(&mut self, host: Option<Arc<dyn ToolHost>>) {
        self.tool_host = host;
    }

    /// The layout loaded by `layout.load`.
    #[must_use]
    pub const fn loaded_layout(&self) -> Option<&LoadedLayout> {
        self.layout.as_ref()
    }

    pub(crate) fn require_tool_host(&self) -> Result<Arc<dyn ToolHost>, EngineError> {
        self.tool_host.clone().ok_or_else(|| {
            VerifyError::ToolMissing(
                "layout files and tools are not available in this program".to_owned(),
            )
            .into()
        })
    }

    pub(crate) fn execute_layout(
        &mut self,
        id: &str,
        params: &Value,
    ) -> Result<Value, EngineError> {
        match id {
            "layout.load" => self.cmd_layout_load(params),
            "layout.inspect" => self.cmd_layout_inspect(params),
            "layout.render" => self.cmd_layout_render(params),
            "layout.close" => {
                self.layout = None;
                self.bump_revision();
                Ok(json!({ "ok": true }))
            }
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }

    fn cmd_layout_load(&mut self, params: &Value) -> Result<Value, EngineError> {
        let path = optional_str(params, "path")?;
        let data = optional_str(params, "data_base64")?;
        let wants_pdk = optional_str(params, "pdk")?;
        let pdk_root = optional_str(params, "pdk_root")?;
        let (layout, path, pdk): (Layout, Option<String>, Option<Pdk>) = match (path, data) {
            (Some(path), None) => {
                let host = self.require_tool_host()?;
                let pdk = match wants_pdk {
                    Some(name) => Some(find_pdk(host.as_ref(), Some(name), pdk_root)?),
                    // Only a help for names and library cells here, so none is fine.
                    None => find_pdk(host.as_ref(), None, pdk_root).ok(),
                };
                let source = LayoutSource::find(host.as_ref(), path)?;
                let layout = load_layout(host.as_ref(), &source, pdk.as_ref())?;
                (layout, Some(source.path), pdk)
            }
            (None, Some(data)) => {
                let bytes = base64::decode(data).map_err(invalid)?;
                let mut layout = parse_gds(&bytes).map_err(VerifyError::from)?;
                if let Some(name) = optional_str(params, "name")? {
                    name.clone_into(&mut layout.name);
                }
                (layout, None, None)
            }
            _ => return Err(invalid("pass either `path` or `data_base64`")),
        };
        let styles = match optional_str(params, "layer_properties")? {
            Some(file) => Some(file.to_owned()),
            None => pdk.and_then(|p| p.layer_properties),
        };
        let styles = match styles {
            Some(file) => {
                let host = self.require_tool_host()?;
                let bytes = host.read_file(&file, 16 * 1024 * 1024)?;
                parse_lyp(&String::from_utf8_lossy(&bytes)).map_err(VerifyError::from)?
            }
            None => Vec::new(),
        };
        self.install_layout(layout, styles, path, optional_str(params, "cell")?)?;
        self.cmd_layout_inspect(&Value::Null)
    }

    /// Show `layout`; `cell` or its largest top cell becomes the default cell.
    pub(crate) fn install_layout(
        &mut self,
        mut layout: Layout,
        styles: Vec<LayerStyle>,
        path: Option<String>,
        cell: Option<&str>,
    ) -> Result<(), EngineError> {
        layout.apply_layer_names(&styles);
        let hierarchy = Hierarchy::new(&layout);
        let top = match cell {
            Some(name) if layout.cell(name).is_some() => name.to_owned(),
            Some(name) => return Err(invalid(no_cell(&layout, name))),
            None => default_top(&layout, &hierarchy)
                .ok_or_else(|| invalid("the layout has no cells"))?,
        };
        self.layout = Some(LoadedLayout {
            layout,
            hierarchy,
            styles,
            path,
            top,
            markers: Vec::new(),
        });
        self.bump_revision();
        Ok(())
    }

    fn require_layout(&self) -> Result<&LoadedLayout, EngineError> {
        self.layout
            .as_ref()
            .ok_or_else(|| invalid("no layout is loaded (run `layout.load` first)"))
    }

    fn cmd_layout_inspect(&self, params: &Value) -> Result<Value, EngineError> {
        let l = self.require_layout()?;
        let cell = optional_str(params, "cell")?.unwrap_or(&l.top);
        let index = l
            .layout
            .cell_position(cell)
            .ok_or_else(|| invalid(no_cell(&l.layout, cell)))?;
        let um = |b: Option<BBox>| b.map(|b| micrometres(&b, l.layout.dbu_um));
        let layers: Vec<Value> = l
            .hierarchy
            .counts(index)
            .into_iter()
            .flatten()
            .filter_map(|(id, n)| {
                let layer = l.layout.layer(*id)?;
                Some(json!({
                    "name": layer.name,
                    "gds": layer.gds,
                    "shapes": n.own,
                    "shapes_flat": n.flat,
                }))
            })
            .collect();
        let uses = l.layout.cells.get(index).map_or(0, |c| c.refs.len());
        let mut out = json!({
            "name": l.layout.name,
            "path": l.path,
            "dbu_um": l.layout.dbu_um,
            "cell": cell,
            "bbox_um": um(l.hierarchy.bbox(index)),
            "layers": layers,
            "references": uses,
            "cell_count": l.layout.cells.len(),
            "top_cells": l.layout.top_cells(),
            "warnings": l.layout.warnings.iter().chain(&l.hierarchy.warnings).collect::<Vec<_>>(),
        });
        if parse_bool_param(params, "cells", false)?
            && let Some(obj) = out.as_object_mut()
        {
            let cells: Vec<Value> = l
                .layout
                .cells
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let shapes = l.hierarchy.counts(i).map_or(0, |m| {
                        m.values().fold(0u64, |a, n| a.saturating_add(n.flat))
                    });
                    json!({
                        "name": c.name,
                        "bbox_um": um(l.hierarchy.bbox(i)),
                        "references": c.refs.len(),
                        "shapes_flat": shapes,
                    })
                })
                .collect();
            obj.insert("cells".to_owned(), Value::from(cells));
        }
        Ok(out)
    }

    fn cmd_layout_render(&self, params: &Value) -> Result<Value, EngineError> {
        let l = self.require_layout()?;
        let cell = optional_str(params, "cell")?.unwrap_or(&l.top);
        let format = optional_str(params, "format")?.unwrap_or("png");
        let width = parse_u32_param(params, "width", 1200)?;
        let height = parse_u32_param(params, "height", 900)?;
        let view = view_param(params)?.map(|b| BBox {
            x0: b.x0 / l.layout.dbu_um,
            y0: b.y0 / l.layout.dbu_um,
            x1: b.x1 / l.layout.dbu_um,
            y1: b.y1 / l.layout.dbu_um,
        });
        let index = l
            .layout
            .cell_position(cell)
            .ok_or_else(|| invalid(no_cell(&l.layout, cell)))?;
        let shown = view.or_else(|| l.hierarchy.bbox(index));
        // Cells below two pixels cannot be made out; one box for them keeps big chips fast.
        let per_pixel = shown.map_or(0.0, |b| {
            (b.width() / f64::from(width.max(1))).max(b.height() / f64::from(height.max(1)))
        });
        let options = DisplayOptions {
            region: view,
            min_size: per_pixel * 2.0,
            layers: layer_filter(params, &l.layout)?,
            max_items: 0,
        };
        let list =
            build_display(&l.layout, &l.hierarchy, cell, &options).map_err(VerifyError::from)?;
        let markers = if parse_bool_param(params, "markers", false)? && cell == l.top {
            l.markers.clone()
        } else {
            Vec::new()
        };
        let options = RenderOptions {
            width,
            height,
            view,
            styles: l.styles.clone(),
            markers,
        };
        let mut out = json!({
            "format": format,
            "cell": cell,
            "width": width,
            "height": height,
            "items": list.items.len(),
            "truncated": list.truncated,
        });
        let (key, picture) = match format {
            "png" => {
                let png = render_png(&l.layout, &list, &options).map_err(VerifyError::from)?;
                ("png_base64", base64::encode(&png))
            }
            "svg" => (
                "svg",
                render_svg(&l.layout, &list, &options).map_err(VerifyError::from)?,
            ),
            other => {
                return Err(invalid(format!(
                    "unsupported render format `{other}` (expected svg or png)"
                )));
            }
        };
        if let Some(obj) = out.as_object_mut() {
            obj.insert(key.to_owned(), Value::from(picture));
        }
        Ok(out)
    }
}

/// The top cell with the largest area. Files often carry small unused cells next to the chip.
fn default_top(layout: &Layout, hierarchy: &Hierarchy) -> Option<String> {
    let area = |name: &str| {
        layout
            .cell_position(name)
            .and_then(|i| hierarchy.bbox(i))
            .map_or(-1.0, |b| b.width() * b.height())
    };
    let mut best: Option<(&str, f64)> = None;
    for name in layout.top_cells() {
        let a = area(name);
        if best.is_none_or(|(_, b)| a > b) {
            best = Some((name, a));
        }
    }
    best.map(|(n, _)| n.to_owned())
        .or_else(|| layout.cells.first().map(|c| c.name.clone()))
}

fn no_cell(layout: &Layout, name: &str) -> String {
    let tops = layout.top_cells();
    let some: Vec<&str> = tops.iter().take(10).copied().collect();
    format!(
        "no cell `{name}` in the layout; top cells: {}",
        some.join(", ")
    )
}

fn micrometres(b: &BBox, dbu: f64) -> [f64; 4] {
    [b.x0, b.y0, b.x1, b.y1].map(|v| (v * dbu * 1e6).round() / 1e6)
}

fn view_param(params: &Value) -> Result<Option<BBox>, EngineError> {
    let Some(raw) = params.get("view").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let bad = || invalid("`view` must be [x0, y0, x1, y1] in micrometres, with some area");
    let v: Vec<f64> = raw
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .filter_map(Value::as_f64)
        .filter(|n| n.is_finite())
        .collect();
    let &[a, b, c, d] = v.as_slice() else {
        return Err(bad());
    };
    let view = BBox {
        x0: a.min(c),
        y0: b.min(d),
        x1: a.max(c),
        y1: b.max(d),
    };
    if view.width() <= 0.0 || view.height() <= 0.0 {
        return Err(bad());
    }
    Ok(Some(view))
}

fn layer_filter(
    params: &Value,
    layout: &Layout,
) -> Result<Option<HashSet<ferroschem_layout_view::LayerId>>, EngineError> {
    let Some(raw) = params.get("layers").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let wanted = raw
        .as_array()
        .ok_or_else(|| invalid("`layers` must be an array of names"))?;
    let mut out = HashSet::new();
    for w in wanted {
        let w = w
            .as_str()
            .ok_or_else(|| invalid("`layers` must be an array of names"))?;
        let found = layout.layer_ids(w);
        if found.is_empty() {
            return Err(invalid(format!("the layout has no layer `{w}`")));
        }
        out.extend(found);
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `.mag` design served from memory.
    #[derive(Debug)]
    struct MemoryHost;

    impl ToolHost for MemoryHost {
        fn read_file(&self, path: &str, _max: usize) -> Result<Vec<u8>, VerifyError> {
            match path {
                "/d/top.mag" => Ok(b"magic\ntech sky130A\n<< metal1 >>\nrect 0 0 100 200\n\
                    use sub  sub_0\ntransform 1 0 100 0 1 0\nbox 0 0 10 10\n<< end >>\n"
                    .to_vec()),
                "/d/sub.mag" => {
                    Ok(b"magic\ntech sky130A\n<< poly >>\nrect 0 0 10 10\n<< end >>\n".to_vec())
                }
                _ => Err(VerifyError::File {
                    path: path.to_owned(),
                    reason: "no such file".to_owned(),
                }),
            }
        }
        fn resolve(&self, path: &str) -> Option<String> {
            path.starts_with("/d/").then(|| path.to_owned())
        }
        fn list_dir(&self, _path: &str) -> Vec<String> {
            Vec::new()
        }
        fn var(&self, _name: &str) -> Option<String> {
            None
        }
        fn run(
            &self,
            _request: &ferroschem_verify::ToolRequest,
        ) -> Result<ferroschem_verify::ToolOutput, VerifyError> {
            Err(VerifyError::ToolMissing("no tools here".to_owned()))
        }
    }

    #[test]
    fn a_layout_loads_next_to_the_document_and_draws() -> Result<(), EngineError> {
        let mut s = Session::new();
        assert!(!s.is_enabled("layout.inspect"));
        // Without a host there is an error to show, not a crash.
        assert!(
            s.execute("layout.load", &json!({ "path": "/d/top.mag" }))
                .is_err()
        );

        s.set_tool_host(Some(Arc::new(MemoryHost)));
        let history = s.history().len();
        let info = s.execute("layout.load", &json!({ "path": "/d/top.mag" }))?;
        assert_eq!(info.get("bbox_um"), Some(&json!([0.0, 0.0, 1.1, 2.0])));
        assert_eq!(info.get("cell_count"), Some(&json!(2)));
        assert_eq!(s.history().len(), history, "loading a layout is no edit");

        let svg = s.execute(
            "layout.render",
            &json!({ "format": "svg", "layers": ["poly"] }),
        )?;
        assert_eq!(svg.get("items"), Some(&json!(1)));
        for bad in [
            json!({ "view": [0, 0, 0, 0] }),
            json!({ "width": 0 }),
            json!({ "width": 4_000_000_000u32 }),
            json!({ "cell": "nope" }),
        ] {
            assert!(s.execute("layout.render", &bad).is_err(), "{bad}");
        }
        s.execute("layout.close", &Value::Null)?;
        assert!(s.execute("layout.render", &Value::Null).is_err());
        Ok(())
    }
}
