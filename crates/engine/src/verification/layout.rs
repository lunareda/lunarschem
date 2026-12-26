// SPDX-License-Identifier: GPL-3.0-or-later
//! Layout commands (`layout.*`): load a chip layout next to the schematic, look into it, draw it.
//! Those that change it are in [`edit`].
//!
//! A layout is not part of the document: loading or changing one is no edit of the schematic.

pub(crate) mod edit;
pub(crate) mod given;

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use lunarlayout::{
    BBox, DisplayOptions, Hierarchy, LayerStyle, Layout, MarkerShape, RenderOptions, TechMap,
    build_display, parse_gds, parse_lyp, render_png, render_svg,
};
use lunarlayout_engine::Editor;
use lunarlayout_verify::{
    FileStamp, LayoutSource, Pdk, ToolHost, VerifyError, find_pdk, load_layout_with, open_layout,
};
use serde_json::{Value, json};

use crate::registry::CommandMeta;
use crate::{EngineError, Session, base64, parse_bool_param, parse_u32_param};

/// The file a layout was read from, kept when it came as data: checks on another computer need it.
#[derive(Clone)]
pub struct LayoutData {
    bytes: Arc<Vec<u8>>,
    is_gds: bool,
}

impl LayoutData {
    /// Its contents when it is GDSII, which is what the tools of another computer are sent.
    #[must_use]
    pub fn gds(&self) -> Option<&[u8]> {
        self.is_gds.then_some(&self.bytes)
    }
}

impl std::fmt::Debug for LayoutData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LayoutData({} bytes)", self.bytes.len())
    }
}

/// The layout open next to the schematic. A clone shares the shapes, so an app can keep several
/// open and hand each session the one it works on.
#[derive(Debug, Clone)]
pub struct LoadedLayout {
    /// The layout with its selection and undo history.
    pub editor: Editor,
    /// Shared, so that a copy of the layout is seen to look the same.
    pub styles: Arc<Vec<LayerStyle>>,
    /// Its file; `None` for a new one and one handed over as data.
    pub path: Option<String>,
    /// Its contents, when they were handed over as data.
    pub data: Option<LayoutData>,
    /// The cell commands use when none is named.
    pub top: String,
    /// Results of the last DRC run, in database units of `top`.
    pub markers: Vec<MarkerShape>,
    /// For each of `markers`, the violation it belongs to, counted as the DRC result lists them.
    pub marker_rows: Vec<usize>,
    /// What was last saved to `path`, to tell whether another program changed the file since.
    saved: Option<edit::FileMark>,
    /// `path` as it was when it was read, or written here.
    on_disk: Option<FileStamp>,
}

impl LoadedLayout {
    #[must_use]
    pub const fn layout(&self) -> &Arc<Layout> {
        self.editor.layout()
    }

    #[must_use]
    pub const fn hierarchy(&self) -> &Arc<Hierarchy> {
        self.editor.hierarchy()
    }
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
    let mut all = vec![
        meta(
            "layout.load",
            "Load Layout",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "A .gds, .mag, .def or .lef file" },
                    "data_base64": { "type": "string", "description": "The file's contents instead of a path; GDSII unless `name` says .mag, .def or .lef" },
                    "name": { "type": "string", "description": "File name for data_base64" },
                    "files": { "type": "object", "description": "For data_base64: the text of the cell files and LEF files that a .mag or .def needs, by file name" },
                    "cell": cell,
                    "pdk": { "type": "string", "description": "PDK for layer names and library cells" },
                    "pdk_root": { "type": "string" },
                    "layer_properties": { "type": "string", "description": "A KLayout .lyp file" },
                    "discard": { "type": "boolean", "description": "Read the open file again although it has unsaved changes" }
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
            json!({
                "type": "object",
                "properties": { "discard": { "type": "boolean", "description": "Also when it has unsaved changes" } }
            }),
        ),
    ];
    all.extend(edit::catalog());
    all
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

/// The `files` of `layout.load`.
fn given_files(params: &Value) -> Result<BTreeMap<String, Vec<u8>>, EngineError> {
    let files = match params.get("files") {
        None | Some(Value::Null) => return Ok(BTreeMap::new()),
        Some(files) => files
            .as_object()
            .ok_or_else(|| invalid("`files` must be an object"))?,
    };
    files
        .iter()
        .map(|(name, text)| {
            let text = text
                .as_str()
                .ok_or_else(|| invalid(format!("`files`: `{name}` must be text")))?;
            Ok((name.clone(), text.as_bytes().to_vec()))
        })
        .collect()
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

    /// Work on `layout` from now on, as handed over by an app that keeps several open.
    pub fn show_layout(&mut self, layout: Option<LoadedLayout>) {
        self.layout = layout;
        self.layout_changed = false;
    }

    /// Whether a command loaded, closed or checked a layout since this was last asked, or since
    /// [`Self::show_layout`].
    pub fn take_layout_change(&mut self) -> bool {
        std::mem::take(&mut self.layout_changed)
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
                self.keep_unsaved_layout(params)?;
                self.layout = None;
                self.layout_changed = true;
                self.bump_revision();
                Ok(json!({ "ok": true }))
            }
            "layout.new" => self.cmd_layout_new(params),
            "layout.export" => self.cmd_layout_export(params),
            other => self.edit_layout(other, params),
        }
    }

    fn cmd_layout_load(&mut self, params: &Value) -> Result<Value, EngineError> {
        let path = optional_str(params, "path")?;
        let data = optional_str(params, "data_base64")?;
        self.keep_unsaved_layout(params)?;
        let mut kept = None;
        let mut on_disk = None;
        let (layout, path, pdk): (Layout, Option<String>, Option<Pdk>) = match (path, data) {
            (Some(path), None) => {
                let host = self.require_tool_host()?;
                // The PDK is only a help for names and library cells here: a layout of another
                // one still opens, and none at all is fine.
                let choice = self.pdk_choice(params)?;
                // Before reading, so that a change made meanwhile is noticed when saving.
                on_disk = LayoutSource::find(host.as_ref(), path)
                    .ok()
                    .and_then(|source| host.stamp(&source.path));
                let opened = match choice.name {
                    Some(name) => Err(Some(find_pdk(host.as_ref(), Some(name), choice.root)?)),
                    None => open_layout(host.as_ref(), path, choice).map_err(|_| None),
                };
                match opened {
                    Ok(o) => (o.layout, Some(o.source.path), Some(o.pdk)),
                    Err(pdk) => {
                        let source = LayoutSource::find(host.as_ref(), path)?;
                        let layout = load_layout_with(host.as_ref(), &source, choice)?;
                        (layout, Some(source.path), pdk)
                    }
                }
            }
            (None, Some(data)) => {
                let bytes = base64::decode(data).map_err(invalid)?;
                let name = optional_str(params, "name")?;
                let text_layout = name.filter(|name| given::is_text_layout(name));
                let mut layout = match text_layout {
                    Some(name) => given::load(name, bytes.clone(), given_files(params)?)?,
                    None => parse_gds(&bytes).map_err(VerifyError::from)?,
                };
                if let Some(name) = name {
                    name.clone_into(&mut layout.name);
                }
                kept = Some(LayoutData {
                    bytes: Arc::new(bytes),
                    is_gds: text_layout.is_none(),
                });
                (layout, None, None)
            }
            _ => return Err(invalid("pass either `path` or `data_base64`")),
        };
        let pdk_name = pdk.as_ref().map(|p| p.name.clone());
        // The workspace PDK's layer properties only when the layout is from that PDK: an IHP
        // layout opened in a sky130 workspace must not get sky130 names and colours.
        let styles = match optional_str(params, "layer_properties")? {
            Some(file) => Some(file.to_owned()),
            None => pdk
                .filter(|p| TechMap::new(&layout, &[]).suits_pdk(&p.name))
                .and_then(|p| p.layer_properties),
        };
        let styles = self.read_styles(styles.as_deref())?;
        self.install_layout(
            layout,
            styles,
            (path, on_disk),
            optional_str(params, "cell")?,
        )?;
        if let Some(l) = self.layout.as_mut() {
            l.data = kept;
            // A layout with few layers does not tell what it is drawn for. The rules of a PDK that
            // LunarLayout does not know are missing, and it is drawn as before.
            if l.editor.tech().is_none()
                && let Some(name) = pdk_name
            {
                let _ = l.editor.execute("layout.tech.set", &json!({ "pdk": name }));
            }
        }
        self.cmd_layout_inspect(&Value::Null)
    }

    fn read_styles(&self, file: Option<&str>) -> Result<Vec<LayerStyle>, EngineError> {
        let Some(file) = file else {
            return Ok(Vec::new());
        };
        let bytes = self
            .require_tool_host()?
            .read_file(file, 16 * 1024 * 1024)?;
        Ok(parse_lyp(&String::from_utf8_lossy(&bytes)).map_err(VerifyError::from)?)
    }

    /// Show `layout`, read from the file `path` when that was as `on_disk`; `cell` or its largest top
    /// cell becomes the default cell.
    pub(crate) fn install_layout(
        &mut self,
        mut layout: Layout,
        styles: Vec<LayerStyle>,
        (path, on_disk): (Option<String>, Option<FileStamp>),
        cell: Option<&str>,
    ) -> Result<(), EngineError> {
        layout.apply_layer_names(&styles);
        let known = |l: &Layout| cell.is_none_or(|name| l.cell(name).is_some());
        if !known(&layout) {
            return Err(invalid(no_cell(&layout, cell.unwrap_or_default())));
        }
        if layout.cells.is_empty() {
            return Err(invalid("the layout has no cells"));
        }
        // The same file opened again (as a check does) keeps the last DRC's markers, which the
        // Layout Checks panel still lists, and its undo history, unless the file changed.
        let old = self
            .layout
            .take()
            .filter(|old| path.is_some() && old.path == path);
        let (editor, saved, top) = match &old {
            Some(old) if **old.layout() == layout => {
                let top = cell.unwrap_or(&old.top).to_owned();
                (old.editor.clone(), old.saved, top)
            }
            _ => {
                let editor = Editor::new(layout, cell)?;
                let top = editor.cell().to_owned();
                (editor, None, top)
            }
        };
        let (markers, marker_rows) = match old {
            Some(old) if old.top == top => (old.markers, old.marker_rows),
            _ => (Vec::new(), Vec::new()),
        };
        self.put_layout(LoadedLayout {
            editor,
            styles: Arc::new(styles),
            path,
            data: None,
            top,
            markers,
            marker_rows,
            saved,
            on_disk,
        });
        Ok(())
    }

    fn put_layout(&mut self, layout: LoadedLayout) {
        self.layout_changed = true;
        self.layout = Some(layout);
        self.bump_revision();
    }

    pub(crate) fn require_layout(&self) -> Result<&LoadedLayout, EngineError> {
        self.layout
            .as_ref()
            .ok_or_else(|| invalid("no layout is loaded (run `layout.load` first)"))
    }

    fn cmd_layout_inspect(&self, params: &Value) -> Result<Value, EngineError> {
        let l = self.require_layout()?;
        let cell = optional_str(params, "cell")?.unwrap_or(&l.top);
        let index = l
            .layout()
            .cell_position(cell)
            .ok_or_else(|| invalid(no_cell(l.layout(), cell)))?;
        let um = |b: Option<BBox>| b.map(|b| micrometres(&b, l.layout().dbu_um));
        let layers: Vec<Value> = l
            .hierarchy()
            .counts(index)
            .into_iter()
            .flatten()
            .filter_map(|(id, n)| {
                let layer = l.layout().layer(*id)?;
                Some(json!({
                    "name": layer.name,
                    "gds": layer.gds,
                    "shapes": n.own,
                    "shapes_flat": n.flat,
                }))
            })
            .collect();
        let uses = l.layout().cells.get(index).map_or(0, |c| c.refs.len());
        let mut out = json!({
            "name": l.layout().name,
            "path": l.path,
            "dbu_um": l.layout().dbu_um,
            "cell": cell,
            "bbox_um": um(l.hierarchy().bbox(index)),
            "layers": layers,
            "references": uses,
            "cell_count": l.layout().cells.len(),
            "top_cells": l.layout().top_cells(),
            "warnings": l.layout().warnings.iter().chain(&l.hierarchy().warnings).collect::<Vec<_>>(),
        });
        if parse_bool_param(params, "cells", false)?
            && let Some(obj) = out.as_object_mut()
        {
            let cells: Vec<Value> = l
                .layout()
                .cells
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let shapes = l.hierarchy().counts(i).map_or(0, |m| {
                        m.values().fold(0u64, |a, n| a.saturating_add(n.flat))
                    });
                    json!({
                        "name": c.name,
                        "bbox_um": um(l.hierarchy().bbox(i)),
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
            x0: b.x0 / l.layout().dbu_um,
            y0: b.y0 / l.layout().dbu_um,
            x1: b.x1 / l.layout().dbu_um,
            y1: b.y1 / l.layout().dbu_um,
        });
        let index = l
            .layout()
            .cell_position(cell)
            .ok_or_else(|| invalid(no_cell(l.layout(), cell)))?;
        let shown = view.or_else(|| l.hierarchy().bbox(index));
        // Cells below two pixels cannot be made out; one box for them keeps big chips fast.
        let per_pixel = shown.map_or(0.0, |b| {
            (b.width() / f64::from(width.max(1))).max(b.height() / f64::from(height.max(1)))
        });
        let options = DisplayOptions {
            region: view,
            min_size: per_pixel * 2.0,
            layers: layer_filter(params, l.layout())?,
            max_items: 0,
            ..DisplayOptions::default()
        };
        let list =
            build_display(l.layout(), l.hierarchy(), cell, &options).map_err(VerifyError::from)?;
        let markers = if parse_bool_param(params, "markers", false)? && cell == l.top {
            l.markers.clone()
        } else {
            Vec::new()
        };
        let options = RenderOptions {
            width,
            height,
            view,
            styles: l.styles.to_vec(),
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
                let png = render_png(l.layout(), &list, &options).map_err(VerifyError::from)?;
                ("png_base64", base64::encode(&png))
            }
            "svg" => (
                "svg",
                render_svg(l.layout(), &list, &options).map_err(VerifyError::from)?,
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
) -> Result<Option<HashSet<lunarlayout::LayerId>>, EngineError> {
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
mod tests;
