// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared 2D graphic primitive editing commands (`gfx.*`) operating uniformly on
//! both [`Document::Symbol`] and [`Document::Schematic`].

use std::collections::BTreeSet;

use ferroschem_core::{
    Arc, Document, Graphics, LayerRole, Line, Point, Polygon, Rect, Rotation, Text,
};
use serde_json::{Value, json};

use crate::{
    EngineError, Session, parse_bool_param, parse_f64_param, parse_point_param, parse_props_object,
    resolve_target_indices,
};

/// Upper bound on vertices in a single polygon graphic.
pub const MAX_POLYGON_POINTS: usize = 1_024;
/// Upper bound on UTF-8 byte length of a single graphic text string.
pub const MAX_TEXT_LEN: usize = 16_384;

pub(crate) fn graphics_of(doc: &Document) -> &Graphics {
    match doc {
        Document::Schematic(sch) => &sch.graphics,
        Document::Symbol(sym) => &sym.graphics,
    }
}

pub(crate) fn graphics_of_mut(doc: &mut Document) -> &mut Graphics {
    match doc {
        Document::Schematic(sch) => &mut sch.graphics,
        Document::Symbol(sym) => &mut sym.graphics,
    }
}

/// Format a [`LayerRole`] as a stable string identifier for command JSON responses.
#[must_use]
pub fn layer_role_label(layer: LayerRole) -> String {
    match layer {
        LayerRole::Wire => "wire".to_owned(),
        LayerRole::Text => "text".to_owned(),
        LayerRole::SymbolBody => "symbol_body".to_owned(),
        LayerRole::Pin => "pin".to_owned(),
        LayerRole::PinAnnotation => "pin_annotation".to_owned(),
        LayerRole::NetAnnotation => "net_annotation".to_owned(),
        LayerRole::SimAnnotation => "sim_annotation".to_owned(),
        LayerRole::Custom(n) => format!("custom:{n}"),
    }
}

/// Parse a [`LayerRole`] parameter (`"wire"`, `"text"`, `"symbol_body"`, `"pin"`,
/// `"pin_annotation"`, `"net_annotation"`, `"sim_annotation"`, `"custom:<N>"`, or integer `u32`).
pub(crate) fn parse_layer_param(
    params: &Value,
    key: &str,
    default: LayerRole,
) -> Result<LayerRole, EngineError> {
    let Some(raw) = params.get(key) else {
        return Ok(default);
    };
    if raw.is_null() {
        return Ok(default);
    }
    if let Some(n) = raw.as_u64() {
        let num = u32::try_from(n).map_err(|_| {
            EngineError::InvalidParams(format!("`{key}` custom layer index out of range"))
        })?;
        return Ok(LayerRole::Custom(num));
    }
    let s = raw.as_str().ok_or_else(|| {
        EngineError::InvalidParams(format!("`{key}` must be a string or integer"))
    })?;
    match s {
        "wire" => Ok(LayerRole::Wire),
        "text" => Ok(LayerRole::Text),
        "symbol_body" => Ok(LayerRole::SymbolBody),
        "pin" => Ok(LayerRole::Pin),
        "pin_annotation" => Ok(LayerRole::PinAnnotation),
        "net_annotation" => Ok(LayerRole::NetAnnotation),
        "sim_annotation" => Ok(LayerRole::SimAnnotation),
        other => {
            if let Some(rest) = other.strip_prefix("custom:")
                && let Ok(n) = rest.parse::<u32>()
            {
                return Ok(LayerRole::Custom(n));
            }
            Err(EngineError::InvalidParams(format!(
                "unknown layer `{other}` (expected symbol_body, text, wire, pin, custom:<N>, or integer)"
            )))
        }
    }
}

/// Parse a rotation in degrees (`0`, `90`, `180`, `270`).
pub(crate) fn parse_rotation_param(
    params: &Value,
    key: &str,
    default: Rotation,
) -> Result<Rotation, EngineError> {
    let Some(raw) = params.get(key) else {
        return Ok(default);
    };
    if raw.is_null() {
        return Ok(default);
    }
    let deg = raw
        .as_u64()
        .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be 0, 90, 180, or 270")))?;
    match deg {
        0 => Ok(Rotation::Deg0),
        90 => Ok(Rotation::Deg90),
        180 => Ok(Rotation::Deg180),
        270 => Ok(Rotation::Deg270),
        _ => Err(EngineError::InvalidParams(format!(
            "`{key}` must be 0, 90, 180, or 270"
        ))),
    }
}

fn parse_index_param(params: &Value, len: usize, kind: &str) -> Result<usize, EngineError> {
    let idx_u64 = params
        .get("index")
        .and_then(Value::as_u64)
        .ok_or_else(|| EngineError::InvalidParams("missing non-negative integer `index`".into()))?;
    let idx = usize::try_from(idx_u64)
        .map_err(|_| EngineError::InvalidParams(format!("{kind} index overflow")))?;
    if idx >= len {
        return Err(EngineError::InvalidParams(format!(
            "{kind} index {idx} out of bounds (len {len})"
        )));
    }
    Ok(idx)
}

pub(crate) fn resolve_single_or_multi_indices(
    params: &Value,
    fallback: &BTreeSet<usize>,
    len: usize,
    kind: &str,
) -> Result<BTreeSet<usize>, EngineError> {
    if params.get("index").is_some_and(|v| !v.is_null()) {
        let idx = parse_index_param(params, len, kind)?;
        let mut set = BTreeSet::new();
        set.insert(idx);
        return Ok(set);
    }
    resolve_target_indices(params, "indices", fallback, len, kind)
}

fn parse_point_value(raw: &Value, label: &str) -> Result<Point, EngineError> {
    let (x, y) =
        if let Some(arr) = raw.as_array() {
            if arr.len() != 2 {
                return Err(EngineError::InvalidParams(format!(
                    "`{label}` must have 2 elements [x, y]"
                )));
            }
            let x = arr.first().and_then(Value::as_f64).ok_or_else(|| {
                EngineError::InvalidParams(format!("`{label}[0]` must be a number"))
            })?;
            let y = arr.get(1).and_then(Value::as_f64).ok_or_else(|| {
                EngineError::InvalidParams(format!("`{label}[1]` must be a number"))
            })?;
            (x, y)
        } else if let Some(obj) = raw.as_object() {
            let x = obj.get("x").and_then(Value::as_f64).ok_or_else(|| {
                EngineError::InvalidParams(format!("`{label}.x` must be a number"))
            })?;
            let y = obj.get("y").and_then(Value::as_f64).ok_or_else(|| {
                EngineError::InvalidParams(format!("`{label}.y` must be a number"))
            })?;
            (x, y)
        } else {
            return Err(EngineError::InvalidParams(format!(
                "`{label}` must be [x, y] or {{ x, y }}"
            )));
        };
    let pt = Point::new(x, y);
    if !pt.is_finite() {
        return Err(EngineError::InvalidParams(format!(
            "`{label}` coordinates must be finite"
        )));
    }
    Ok(pt)
}

fn parse_polygon_points(
    session: &Session,
    raw: &Value,
    snap: bool,
    closed: bool,
) -> Result<Vec<Point>, EngineError> {
    let arr = raw
        .as_array()
        .ok_or_else(|| EngineError::InvalidParams("`points` must be an array of points".into()))?;
    if arr.len() < 2 {
        return Err(EngineError::InvalidParams(
            "`points` must contain at least 2 points".into(),
        ));
    }
    if arr.len() > MAX_POLYGON_POINTS {
        return Err(EngineError::InvalidParams(format!(
            "`points` length exceeds limit ({MAX_POLYGON_POINTS})"
        )));
    }
    let mut pts = Vec::with_capacity(arr.len() + usize::from(closed));
    for (idx, item) in arr.iter().enumerate() {
        let pt = parse_point_value(item, &format!("points[{idx}]"))?;
        pts.push(session.snap_point(pt, snap)?);
    }
    if closed
        && let (Some(&first), Some(&last)) = (pts.first(), pts.last())
        && ((first.x - last.x).abs() > 1e-6 || (first.y - last.y).abs() > 1e-6)
    {
        if pts.len() >= MAX_POLYGON_POINTS {
            return Err(EngineError::InvalidParams(format!(
                "`points` length exceeds limit ({MAX_POLYGON_POINTS})"
            )));
        }
        pts.push(first);
    }
    Ok(pts)
}

fn parse_positive_f64(params: &Value, key: &str, default: Option<f64>) -> Result<f64, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => default.ok_or_else(|| {
            EngineError::InvalidParams(format!("missing positive number parameter `{key}`"))
        }),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite() && *n > 0.0)
            .ok_or_else(|| {
                EngineError::InvalidParams(format!("`{key}` must be a positive finite number"))
            }),
    }
}

fn validate_text_content(params: &Value, key: &str) -> Result<String, EngineError> {
    let s = params
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| EngineError::InvalidParams(format!("missing string parameter `{key}`")))?;
    if s.len() > MAX_TEXT_LEN {
        return Err(EngineError::InvalidParams(format!(
            "`{key}` length exceeds limit ({MAX_TEXT_LEN} bytes)"
        )));
    }
    Ok(s.to_owned())
}

impl Session {
    pub(crate) fn cmd_gfx_line_add(&mut self, params: &Value) -> Result<Value, EngineError> {
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let a = self.snap_point(parse_point_param(params, "a")?, snap)?;
        let b = self.snap_point(parse_point_param(params, "b")?, snap)?;
        let layer = parse_layer_param(params, "layer", LayerRole::SymbolBody)?;
        let props = parse_props_object(params, "props")?.unwrap_or_default();

        let graphics = graphics_of_mut(&mut self.document);
        let index = graphics.lines.len();
        graphics.lines.push(Line { layer, a, b, props });

        self.selection.clear();
        self.selection.lines.insert(index);
        self.commit_edit("Add line", "gfx.line.add", false, 1);

        Ok(json!({
            "index": index,
            "layer": layer_role_label(layer),
            "a": [a.x, a.y],
            "b": [b.x, b.y],
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_gfx_line_update(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = graphics_of(&self.document).lines.len();
        let idx = parse_index_param(params, len, "line")?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;

        let existing = graphics_of(&self.document)
            .lines
            .get(idx)
            .ok_or_else(|| EngineError::InvalidParams("line index out of bounds".into()))?
            .clone();

        let a = if params.get("a").is_some_and(|v| !v.is_null()) {
            self.snap_point(parse_point_param(params, "a")?, snap)?
        } else {
            existing.a
        };
        let b = if params.get("b").is_some_and(|v| !v.is_null()) {
            self.snap_point(parse_point_param(params, "b")?, snap)?
        } else {
            existing.b
        };
        let layer = parse_layer_param(params, "layer", existing.layer)?;
        let props = parse_props_object(params, "props")?.unwrap_or(existing.props);

        if let Some(line) = graphics_of_mut(&mut self.document).lines.get_mut(idx) {
            line.a = a;
            line.b = b;
            line.layer = layer;
            line.props = props;
        }
        self.commit_edit("Update line", "gfx.line.update", false, 1);

        Ok(json!({
            "index": idx,
            "layer": layer_role_label(layer),
            "a": [a.x, a.y],
            "b": [b.x, b.y],
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_gfx_line_delete(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = graphics_of(&self.document).lines.len();
        let targets = resolve_single_or_multi_indices(params, &self.selection.lines, len, "line")?;
        let graphics = graphics_of_mut(&mut self.document);
        for &idx in targets.iter().rev() {
            graphics.lines.remove(idx);
        }
        let count = graphics.lines.len();
        self.selection.lines.clear();
        self.selection.sanitize(&self.document);
        self.commit_edit("Delete lines", "gfx.line.delete", false, 1);
        Ok(json!({ "deleted": targets.len(), "count": count, "revision": self.revision() }))
    }

    pub(crate) fn cmd_gfx_rect_add(&mut self, params: &Value) -> Result<Value, EngineError> {
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let a = self.snap_point(parse_point_param(params, "a")?, snap)?;
        let b = self.snap_point(parse_point_param(params, "b")?, snap)?;
        let layer = parse_layer_param(params, "layer", LayerRole::SymbolBody)?;
        let props = parse_props_object(params, "props")?.unwrap_or_default();

        let graphics = graphics_of_mut(&mut self.document);
        let index = graphics.rects.len();
        graphics.rects.push(Rect { layer, a, b, props });

        self.selection.clear();
        self.selection.rects.insert(index);
        self.commit_edit("Add rect", "gfx.rect.add", false, 1);

        Ok(json!({
            "index": index,
            "layer": layer_role_label(layer),
            "a": [a.x, a.y],
            "b": [b.x, b.y],
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_gfx_rect_update(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = graphics_of(&self.document).rects.len();
        let idx = parse_index_param(params, len, "rect")?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;

        let existing = graphics_of(&self.document)
            .rects
            .get(idx)
            .ok_or_else(|| EngineError::InvalidParams("rect index out of bounds".into()))?
            .clone();

        let a = if params.get("a").is_some_and(|v| !v.is_null()) {
            self.snap_point(parse_point_param(params, "a")?, snap)?
        } else {
            existing.a
        };
        let b = if params.get("b").is_some_and(|v| !v.is_null()) {
            self.snap_point(parse_point_param(params, "b")?, snap)?
        } else {
            existing.b
        };
        let layer = parse_layer_param(params, "layer", existing.layer)?;
        let props = parse_props_object(params, "props")?.unwrap_or(existing.props);

        if let Some(rect) = graphics_of_mut(&mut self.document).rects.get_mut(idx) {
            rect.a = a;
            rect.b = b;
            rect.layer = layer;
            rect.props = props;
        }
        self.commit_edit("Update rect", "gfx.rect.update", false, 1);

        Ok(json!({
            "index": idx,
            "layer": layer_role_label(layer),
            "a": [a.x, a.y],
            "b": [b.x, b.y],
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_gfx_rect_delete(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = graphics_of(&self.document).rects.len();
        let targets = resolve_single_or_multi_indices(params, &self.selection.rects, len, "rect")?;
        let graphics = graphics_of_mut(&mut self.document);
        for &idx in targets.iter().rev() {
            graphics.rects.remove(idx);
        }
        let count = graphics.rects.len();
        self.selection.rects.clear();
        self.selection.sanitize(&self.document);
        self.commit_edit("Delete rects", "gfx.rect.delete", false, 1);
        Ok(json!({ "deleted": targets.len(), "count": count, "revision": self.revision() }))
    }

    pub(crate) fn cmd_gfx_arc_add(&mut self, params: &Value) -> Result<Value, EngineError> {
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let center = self.snap_point(parse_point_param(params, "center")?, snap)?;
        let radius = parse_positive_f64(params, "radius", None)?;
        let start_angle = parse_f64_param(params, "start_angle", 0.0)?;
        let arc_angle = parse_f64_param(params, "arc_angle", 360.0)?;
        let layer = parse_layer_param(params, "layer", LayerRole::SymbolBody)?;
        let props = parse_props_object(params, "props")?.unwrap_or_default();

        let graphics = graphics_of_mut(&mut self.document);
        let index = graphics.arcs.len();
        graphics.arcs.push(Arc {
            layer,
            center,
            radius,
            start_angle,
            arc_angle,
            props,
        });

        self.selection.clear();
        self.selection.arcs.insert(index);
        self.commit_edit("Add arc", "gfx.arc.add", false, 1);

        Ok(json!({
            "index": index,
            "layer": layer_role_label(layer),
            "center": [center.x, center.y],
            "radius": radius,
            "start_angle": start_angle,
            "arc_angle": arc_angle,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_gfx_arc_update(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = graphics_of(&self.document).arcs.len();
        let idx = parse_index_param(params, len, "arc")?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;

        let existing = graphics_of(&self.document)
            .arcs
            .get(idx)
            .ok_or_else(|| EngineError::InvalidParams("arc index out of bounds".into()))?
            .clone();

        let center = if params.get("center").is_some_and(|v| !v.is_null()) {
            self.snap_point(parse_point_param(params, "center")?, snap)?
        } else {
            existing.center
        };
        let radius = parse_positive_f64(params, "radius", Some(existing.radius))?;
        let start_angle = parse_f64_param(params, "start_angle", existing.start_angle)?;
        let arc_angle = parse_f64_param(params, "arc_angle", existing.arc_angle)?;
        let layer = parse_layer_param(params, "layer", existing.layer)?;
        let props = parse_props_object(params, "props")?.unwrap_or(existing.props);

        if let Some(arc) = graphics_of_mut(&mut self.document).arcs.get_mut(idx) {
            arc.center = center;
            arc.radius = radius;
            arc.start_angle = start_angle;
            arc.arc_angle = arc_angle;
            arc.layer = layer;
            arc.props = props;
        }
        self.commit_edit("Update arc", "gfx.arc.update", false, 1);

        Ok(json!({
            "index": idx,
            "layer": layer_role_label(layer),
            "center": [center.x, center.y],
            "radius": radius,
            "start_angle": start_angle,
            "arc_angle": arc_angle,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_gfx_arc_delete(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = graphics_of(&self.document).arcs.len();
        let targets = resolve_single_or_multi_indices(params, &self.selection.arcs, len, "arc")?;
        let graphics = graphics_of_mut(&mut self.document);
        for &idx in targets.iter().rev() {
            graphics.arcs.remove(idx);
        }
        let count = graphics.arcs.len();
        self.selection.arcs.clear();
        self.selection.sanitize(&self.document);
        self.commit_edit("Delete arcs", "gfx.arc.delete", false, 1);
        Ok(json!({ "deleted": targets.len(), "count": count, "revision": self.revision() }))
    }

    pub(crate) fn cmd_gfx_polygon_add(&mut self, params: &Value) -> Result<Value, EngineError> {
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let closed = parse_bool_param(params, "closed", false)?;
        let raw_pts = params
            .get("points")
            .ok_or_else(|| EngineError::InvalidParams("missing array parameter `points`".into()))?;
        let points = parse_polygon_points(self, raw_pts, snap, closed)?;
        let layer = parse_layer_param(params, "layer", LayerRole::SymbolBody)?;
        let props = parse_props_object(params, "props")?.unwrap_or_default();

        let graphics = graphics_of_mut(&mut self.document);
        let index = graphics.polygons.len();
        let point_count = points.len();
        graphics.polygons.push(Polygon {
            layer,
            points,
            props,
        });

        self.selection.clear();
        self.selection.polygons.insert(index);
        self.commit_edit("Add polygon", "gfx.polygon.add", false, 1);

        Ok(json!({
            "index": index,
            "layer": layer_role_label(layer),
            "point_count": point_count,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_gfx_polygon_update(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = graphics_of(&self.document).polygons.len();
        let idx = parse_index_param(params, len, "polygon")?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let closed = parse_bool_param(params, "closed", false)?;

        let existing = graphics_of(&self.document)
            .polygons
            .get(idx)
            .ok_or_else(|| EngineError::InvalidParams("polygon index out of bounds".into()))?
            .clone();

        let points = if let Some(raw_pts) = params.get("points").filter(|v| !v.is_null()) {
            parse_polygon_points(self, raw_pts, snap, closed)?
        } else {
            existing.points
        };
        let layer = parse_layer_param(params, "layer", existing.layer)?;
        let props = parse_props_object(params, "props")?.unwrap_or(existing.props);
        let point_count = points.len();

        if let Some(poly) = graphics_of_mut(&mut self.document).polygons.get_mut(idx) {
            poly.points = points;
            poly.layer = layer;
            poly.props = props;
        }
        self.commit_edit("Update polygon", "gfx.polygon.update", false, 1);

        Ok(json!({
            "index": idx,
            "layer": layer_role_label(layer),
            "point_count": point_count,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_gfx_polygon_delete(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = graphics_of(&self.document).polygons.len();
        let targets =
            resolve_single_or_multi_indices(params, &self.selection.polygons, len, "polygon")?;
        let graphics = graphics_of_mut(&mut self.document);
        for &idx in targets.iter().rev() {
            graphics.polygons.remove(idx);
        }
        let count = graphics.polygons.len();
        self.selection.polygons.clear();
        self.selection.sanitize(&self.document);
        self.commit_edit("Delete polygons", "gfx.polygon.delete", false, 1);
        Ok(json!({ "deleted": targets.len(), "count": count, "revision": self.revision() }))
    }

    pub(crate) fn cmd_gfx_text_add(&mut self, params: &Value) -> Result<Value, EngineError> {
        let text = validate_text_content(params, "text")?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;
        let pos = self.snap_point(parse_point_param(params, "pos")?, snap)?;
        let rot = parse_rotation_param(params, "rot", Rotation::Deg0)?;
        let flip = parse_bool_param(params, "flip", false)?;
        let xscale = parse_positive_f64(params, "xscale", Some(0.2))?;
        let yscale = parse_positive_f64(params, "yscale", Some(0.2))?;
        let layer = parse_layer_param(params, "layer", LayerRole::Text)?;
        let props = parse_props_object(params, "props")?.unwrap_or_default();

        let graphics = graphics_of_mut(&mut self.document);
        let index = graphics.texts.len();
        graphics.texts.push(Text {
            text: text.clone(),
            pos,
            rot,
            flip,
            xscale,
            yscale,
            layer,
            props,
        });

        self.selection.clear();
        self.selection.texts.insert(index);
        self.commit_edit("Add text", "gfx.text.add", false, 1);

        Ok(json!({
            "index": index,
            "text": text,
            "layer": layer_role_label(layer),
            "pos": [pos.x, pos.y],
            "rot": rot.degrees(),
            "flip": flip,
            "xscale": xscale,
            "yscale": yscale,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_gfx_text_update(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = graphics_of(&self.document).texts.len();
        let idx = parse_index_param(params, len, "text")?;
        let snap = parse_bool_param(params, "snap", self.snap_to_grid)?;

        let existing = graphics_of(&self.document)
            .texts
            .get(idx)
            .ok_or_else(|| EngineError::InvalidParams("text index out of bounds".into()))?
            .clone();

        let text = if params.get("text").is_some_and(|v| !v.is_null()) {
            validate_text_content(params, "text")?
        } else {
            existing.text
        };
        let pos = if params.get("pos").is_some_and(|v| !v.is_null()) {
            self.snap_point(parse_point_param(params, "pos")?, snap)?
        } else {
            existing.pos
        };
        let rot = parse_rotation_param(params, "rot", existing.rot)?;
        let flip = parse_bool_param(params, "flip", existing.flip)?;
        let xscale = parse_positive_f64(params, "xscale", Some(existing.xscale))?;
        let yscale = parse_positive_f64(params, "yscale", Some(existing.yscale))?;
        let layer = parse_layer_param(params, "layer", existing.layer)?;
        let props = parse_props_object(params, "props")?.unwrap_or(existing.props);

        if let Some(t) = graphics_of_mut(&mut self.document).texts.get_mut(idx) {
            t.text = text.clone();
            t.pos = pos;
            t.rot = rot;
            t.flip = flip;
            t.xscale = xscale;
            t.yscale = yscale;
            t.layer = layer;
            t.props = props;
        }
        self.commit_edit("Update text", "gfx.text.update", false, 1);

        Ok(json!({
            "index": idx,
            "text": text,
            "layer": layer_role_label(layer),
            "pos": [pos.x, pos.y],
            "rot": rot.degrees(),
            "flip": flip,
            "xscale": xscale,
            "yscale": yscale,
            "revision": self.revision(),
        }))
    }

    pub(crate) fn cmd_gfx_text_delete(&mut self, params: &Value) -> Result<Value, EngineError> {
        let len = graphics_of(&self.document).texts.len();
        let targets = resolve_single_or_multi_indices(params, &self.selection.texts, len, "text")?;
        let graphics = graphics_of_mut(&mut self.document);
        for &idx in targets.iter().rev() {
            graphics.texts.remove(idx);
        }
        let count = graphics.texts.len();
        self.selection.texts.clear();
        self.selection.sanitize(&self.document);
        self.commit_edit("Delete texts", "gfx.text.delete", false, 1);
        Ok(json!({ "deleted": targets.len(), "count": count, "revision": self.revision() }))
    }
}
