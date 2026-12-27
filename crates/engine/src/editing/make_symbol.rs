// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 LunarSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! "Make Symbol from Schematic" generator and `sym.generate_from_schematic`
//! command in `L2 engine`.

use std::collections::HashSet;

use lunarschem_core::{
    DEFAULT_PIN_SIZE, LayerRole, Line, Pin, PinDirection, Point, Properties, Rect, Rotation,
    Schematic, Symbol, SymbolResolver, Text,
};
use serde_json::{Value, json};

use crate::edit_sym::pin_to_json;

use crate::{EngineError, LibraryKind, Session, parse_bool_param, parse_f64_param};

/// Pin arrangement strategy for [`generate_symbol_from_schematic`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PinLayoutMode {
    /// Classic `xschem` `make_sym.awk` layout: inputs/generics on left, outputs/inouts on right.
    #[default]
    Classic,
    /// Power rails (`VDD`/`VCC`) on top, ground (`VSS`/`GND`) on bottom, signals left/right.
    PowerTopBottom,
}

impl PinLayoutMode {
    /// Parse `"classic"` or `"power_tb"` (also accepting `"power-tb"`).
    pub fn parse(s: &str) -> Result<Self, EngineError> {
        match s {
            "classic" => Ok(Self::Classic),
            "power_tb" | "power-tb" => Ok(Self::PowerTopBottom),
            other => Err(EngineError::InvalidParams(format!(
                "unknown pin_layout `{other}` (expected classic or power_tb)"
            ))),
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::PowerTopBottom => "power_tb",
        }
    }
}

/// Configuration options for [`generate_symbol_from_schematic`].
#[derive(Debug, Clone)]
pub struct MakeSymbolOptions {
    pub symbol_name: String,
    pub pin_layout: PinLayoutMode,
    /// Distance from symbol origin `(0, 0)` to left/right pin tips. When left out, 150 for
    /// the classic layout, and what the labels need with the power pins at top and bottom.
    pub half_width: Option<f64>,
    /// Pitch between adjacent pins (`20.0` by default).
    pub pin_spacing: f64,
    /// Stub lead length between pin tip and symbol body box (`20.0` by default).
    pub lead_length: f64,
    /// Preserve `props`, `comment`, and `netlist_blocks` from `existing_symbol`.
    pub preserve_existing_props: bool,
}

impl Default for MakeSymbolOptions {
    fn default() -> Self {
        Self {
            symbol_name: "untitled.lsym".to_owned(),
            pin_layout: PinLayoutMode::Classic,
            half_width: None,
            pin_spacing: 20.0,
            lead_length: 20.0,
            preserve_existing_props: true,
        }
    }
}

/// Output produced by [`generate_symbol_from_schematic`].
#[derive(Debug, Clone)]
pub struct GeneratedSymbolResult {
    pub symbol: Symbol,
    pub warnings: Vec<String>,
    pub preserved_existing_props: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PortKind {
    Input,
    Output,
    InOut,
    Generic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgePlacement {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone)]
struct ExtractedPort {
    name: String,
    kind: PortKind,
    y: f64,
    x: f64,
    props: Properties,
}

impl Session {
    /// The project's own symbol `name`. A built-in or PDK part of the same name is another cell, and its
    /// netlist line would stand in for the circuit.
    fn project_symbol(&self, name: &str) -> Option<Symbol> {
        if self.library.contains_symbol(name) {
            return self.library.resolve_symbol(name).cloned();
        }
        let provider = self.library_provider.as_ref()?;
        let file = |path: &str| path.rsplit(['/', '\\']).next().map(str::to_lowercase);
        let entry = provider
            .entries()
            .iter()
            .find(|e| e.library_kind == LibraryKind::Project && file(&e.id) == file(name))?;
        Some(provider.load_symbol(&entry.id).ok()??.1)
    }

    pub(crate) fn cmd_sym_generate_from_schematic(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        if self.document.as_schematic().is_none() {
            return Err(EngineError::InvalidParams(
                "active document is not a schematic".into(),
            ));
        }

        let symbol_name = match params.get("symbol_name").and_then(Value::as_str) {
            Some(s) if !s.trim().is_empty() => s.trim().to_owned(),
            Some(_) => {
                return Err(EngineError::InvalidParams(
                    "`symbol_name` cannot be empty".into(),
                ));
            }
            None => derive_symbol_name(self.document_name.as_deref()),
        };

        let format = match params.get("format") {
            None | Some(Value::Null) => {
                if symbol_name.ends_with(".sym") {
                    "xschem"
                } else {
                    "native"
                }
            }
            Some(v) => match v.as_str() {
                Some("native") => "native",
                Some("xschem") => "xschem",
                Some(other) => {
                    return Err(EngineError::InvalidParams(format!(
                        "unsupported format `{other}` (expected native or xschem)"
                    )));
                }
                None => {
                    return Err(EngineError::InvalidParams(
                        "`format` must be a string".into(),
                    ));
                }
            },
        };

        let pin_layout = match params.get("pin_layout") {
            None | Some(Value::Null) => PinLayoutMode::Classic,
            Some(v) => {
                let s = v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("`pin_layout` must be a string".into())
                })?;
                PinLayoutMode::parse(s)?
            }
        };

        let half_width = match params.get("width") {
            None | Some(Value::Null) => None,
            Some(_) => Some(parse_f64_param(params, "width", 150.0)?),
        };
        if half_width.is_some_and(|w| w < 40.0) {
            return Err(EngineError::InvalidParams(
                "`width` must be at least 40.0".into(),
            ));
        }
        let pin_spacing = parse_f64_param(params, "spacing", 20.0)?;
        if pin_spacing < 10.0 {
            return Err(EngineError::InvalidParams(
                "`spacing` must be at least 10.0".into(),
            ));
        }
        let preserve_existing_props = parse_bool_param(params, "preserve_existing_props", true)?;
        let register = parse_bool_param(params, "register", false)?;

        let existing_from_param = match params.get("existing_symbol_text") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let txt = v.as_str().ok_or_else(|| {
                    EngineError::InvalidParams("`existing_symbol_text` must be a string".into())
                })?;
                Some(lunarschem_format::parse_symbol(txt)?)
            }
        };

        let existing_sym = if preserve_existing_props {
            existing_from_param.or_else(|| self.project_symbol(&symbol_name))
        } else {
            None
        };

        let generated = {
            let sch = self.document.as_schematic().ok_or_else(|| {
                EngineError::InvalidParams("active document is not a schematic".into())
            })?;
            let resolver = self.resolver();
            let opts = MakeSymbolOptions {
                symbol_name: symbol_name.clone(),
                pin_layout,
                half_width,
                pin_spacing,
                lead_length: 20.0,
                preserve_existing_props,
            };
            generate_symbol_from_schematic(sch, &resolver, existing_sym.as_ref(), &opts)
        };

        let text = match format {
            "native" => lunarschem_format::native::write_symbol(&generated.symbol),
            _ => lunarschem_format::xschem::write_symbol(&generated.symbol),
        };
        let pin_count = generated.symbol.pins.len();
        let pins_json: Vec<Value> = generated
            .symbol
            .pins
            .iter()
            .enumerate()
            .map(|(i, p)| pin_to_json(i, p))
            .collect();

        if register {
            self.library.insert_symbol(&symbol_name, generated.symbol);
            self.bump_revision();
        }

        Ok(json!({
            "symbol_name": symbol_name,
            "format": format,
            "pin_layout": pin_layout.as_str(),
            "pin_count": pin_count,
            "pins": pins_json,
            "warnings": generated.warnings,
            "registered": register,
            "preserved_existing_props": generated.preserved_existing_props,
            "text": text,
        }))
    }
}

fn derive_symbol_name(sch_name: Option<&str>) -> String {
    let Some(raw) = sch_name.map(str::trim).filter(|s| !s.is_empty()) else {
        return "untitled.lsym".to_owned();
    };
    if let Some(stem) = raw
        .strip_suffix(".lsch")
        .or_else(|| raw.strip_suffix(".fsch"))
    {
        format!("{stem}.lsym")
    } else if let Some(stem) = raw.strip_suffix(".sch") {
        format!("{stem}.sym")
    } else if [".lsym", ".fsym", ".sym"].iter().any(|e| raw.ends_with(e)) {
        raw.to_owned()
    } else {
        format!("{raw}.lsym")
    }
}

fn classify_port_instance(symbol_ref: &str, resolver: &dyn SymbolResolver) -> Option<PortKind> {
    if let Some(sym) = resolver.resolve_symbol(symbol_ref)
        && let Some(ty) = sym.props.get("type").map(str::trim)
    {
        match ty {
            "ipin" => return Some(PortKind::Input),
            "opin" => return Some(PortKind::Output),
            "iopin" => return Some(PortKind::InOut),
            "generic" => return Some(PortKind::Generic),
            _ => {}
        }
    }
    let normalized = symbol_ref.replace('\\', "/");
    let file = normalized.rsplit('/').next().unwrap_or(&normalized);
    let stem = file
        .strip_suffix(".lsym")
        .or_else(|| file.strip_suffix(".fsym"))
        .or_else(|| file.strip_suffix(".sym"))
        .unwrap_or(file);
    match stem {
        "ipin" => Some(PortKind::Input),
        "opin" => Some(PortKind::Output),
        "iopin" => Some(PortKind::InOut),
        "generic_pin" => Some(PortKind::Generic),
        _ => None,
    }
}

fn classify_power_rail(pin_name: &str) -> Option<EdgePlacement> {
    let base = pin_name
        .split(['[', '<', ':'])
        .next()
        .unwrap_or(pin_name)
        .trim()
        .to_ascii_lowercase();
    if base.is_empty() {
        return None;
    }
    let is_top = matches!(
        base.as_str(),
        "vdd" | "vcc" | "avdd" | "dvdd" | "vdda" | "vddd" | "vp" | "vpos" | "vbat" | "vpwr" | "vpb"
    ) || base.starts_with("vdd_")
        || base.starts_with("vcc_")
        || base.starts_with("avdd_")
        || base.starts_with("dvdd_");
    if is_top {
        return Some(EdgePlacement::Top);
    }
    let is_bottom = matches!(
        base.as_str(),
        "vss"
            | "gnd"
            | "agnd"
            | "dgnd"
            | "vssa"
            | "vssd"
            | "vn"
            | "vneg"
            | "vgnd"
            | "vnb"
            | "sub"
            | "vsub"
            | "gnda"
            | "gndd"
    ) || base.starts_with("vss_")
        || base.starts_with("gnd_");
    if is_bottom {
        return Some(EdgePlacement::Bottom);
    }
    None
}

fn clean_coord(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

/// Generate a reusable [`Symbol`] from a [`Schematic`]'s interface port instances
/// (`ipin`, `opin`, `iopin`, `generic_pin`), adapted from `xschem`'s `make_sym.awk`.
#[must_use]
pub fn generate_symbol_from_schematic(
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
    existing_symbol: Option<&Symbol>,
    opts: &MakeSymbolOptions,
) -> GeneratedSymbolResult {
    let mut ports = Vec::new();
    let mut warnings = Vec::new();
    let mut seen_labels = HashSet::new();

    for inst in &sch.instances {
        let Some(kind) = classify_port_instance(&inst.symbol, resolver) else {
            continue;
        };
        let label = inst.props.get("lab").map(str::trim).unwrap_or("");
        if label.is_empty() {
            warnings.push(format!(
                "skipped unnamed {} port at ({:.0}, {:.0})",
                inst.symbol, inst.pos.x, inst.pos.y
            ));
            continue;
        }
        if !seen_labels.insert(label.to_owned()) {
            warnings.push(format!("skipped duplicate port label `{label}`"));
            continue;
        }
        let mut pin_props = Properties::new();
        for (k, v) in inst.props.iter() {
            if k != "lab" && k != "name" {
                pin_props.set(k, v);
            }
        }
        ports.push(ExtractedPort {
            name: label.to_owned(),
            kind,
            y: inst.pos.y,
            x: inst.pos.x,
            props: pin_props,
        });
    }

    ports.sort_by(|a, b| {
        a.y.total_cmp(&b.y)
            .then_with(|| a.x.total_cmp(&b.x))
            .then_with(|| a.name.cmp(&b.name))
    });

    let mut left_ports = Vec::new();
    let mut right_ports = Vec::new();
    let mut top_ports = Vec::new();
    let mut bottom_ports = Vec::new();

    for port in ports {
        let edge = match opts.pin_layout {
            PinLayoutMode::Classic => match port.kind {
                PortKind::Input | PortKind::Generic => EdgePlacement::Left,
                PortKind::Output | PortKind::InOut => EdgePlacement::Right,
            },
            PinLayoutMode::PowerTopBottom => {
                if port.kind != PortKind::Generic
                    && let Some(rail_edge) = classify_power_rail(&port.name)
                {
                    rail_edge
                } else {
                    match port.kind {
                        PortKind::Input | PortKind::Generic => EdgePlacement::Left,
                        PortKind::Output | PortKind::InOut => EdgePlacement::Right,
                    }
                }
            }
        };
        match edge {
            EdgePlacement::Left => left_ports.push(port),
            EdgePlacement::Right => right_ports.push(port),
            EdgePlacement::Top => top_ports.push(port),
            EdgePlacement::Bottom => bottom_ports.push(port),
        }
    }

    let spacing = opts.pin_spacing;
    let lead = opts.lead_length;
    let tb_max = top_ports.len().max(bottom_ports.len());
    let min_body_hw = if tb_max > 0 {
        ((tb_max as f64) * spacing) * 0.5 + 10.0
    } else {
        20.0
    };
    let sym_stem = opts
        .symbol_name
        .rsplit('/')
        .next()
        .unwrap_or(&opts.symbol_name);
    let title = sym_stem
        .strip_suffix(".lsym")
        .or_else(|| sym_stem.strip_suffix(".fsym"))
        .or_else(|| sym_stem.strip_suffix(".sym"))
        .unwrap_or(sym_stem);
    let title_half = title.chars().count() as f64 * 0.5 * 0.3 * 30.0;
    let label_width = |ports: &[ExtractedPort]| {
        let longest = ports.iter().map(|p| p.name.chars().count()).max();
        longest.unwrap_or(0) as f64 * LABEL_CHAR
    };
    let wanted_hw = match (opts.half_width, opts.pin_layout) {
        (Some(half_width), _) => half_width - lead,
        (None, PinLayoutMode::Classic) => 150.0 - lead,
        (None, PinLayoutMode::PowerTopBottom) => {
            let side = label_width(&left_ports).max(label_width(&right_ports));
            // The symbol's own sheet shows `@symname` in place of the name.
            let title_right = title_half.max("@symname".len() as f64 * 9.0 - title_half);
            ((side + title_right + 15.0) / 10.0).ceil() * 10.0
        }
    };
    let body_hw = wanted_hw.max(min_body_hw);
    let pin_x_abs = body_hw + lead;

    let lr_rows = left_ports.len().max(right_ports.len()).max(1);
    let y_first = -((lr_rows as f64 - 1.0) * 0.5) * spacing;
    // The labels of the power pins get room of their own above and below the rows.
    let body_top = y_first - spacing * 0.5 - rail_room(&top_ports);
    let body_bot = y_first + (lr_rows as f64) * spacing - spacing * 0.5 + rail_room(&bottom_ports);

    let mut sym = Symbol::default();
    let mut preserved_existing_props = false;
    if opts.preserve_existing_props
        && let Some(existing) = existing_symbol
    {
        sym.props = existing.props.clone();
        sym.comment = existing.comment.clone();
        sym.netlist_blocks = existing.netlist_blocks.clone();
        preserved_existing_props =
            !sym.props.is_empty() || !sym.comment.is_empty() || !sym.netlist_blocks.is_empty();
    }
    if sym.props.is_empty() {
        sym.props.set("type", "subcircuit");
        sym.props.set("format", "@name @pinlist @symname");
        sym.props.set("template", "name=x1");
    }

    let title_x = clean_coord(-title_half);
    sym.graphics.texts.push(Text {
        text: "@symname".to_owned(),
        pos: Point::new(
            title_x,
            clean_coord(y_first + (lr_rows as f64 - 1.0) * 0.5 * spacing - 6.0),
        ),
        rot: Rotation::Deg0,
        flip: false,
        xscale: 0.3,
        yscale: 0.3,
        layer: LayerRole::Text,
        props: Properties::new(),
    });
    sym.graphics.texts.push(Text {
        text: "@name".to_owned(),
        pos: Point::new(clean_coord(body_hw - 5.0), clean_coord(body_top - 12.0)),
        rot: Rotation::Deg0,
        flip: true,
        xscale: 0.2,
        yscale: 0.2,
        layer: LayerRole::Text,
        props: Properties::new(),
    });

    sym.graphics.rects.push(Rect {
        layer: LayerRole::SymbolBody,
        a: Point::new(clean_coord(-body_hw), clean_coord(body_top)),
        b: Point::new(clean_coord(body_hw), clean_coord(body_bot)),
        props: Properties::new(),
    });

    let text_dist = 5.0;
    let lab_voffset = 4.0;

    for (idx, port) in left_ports.into_iter().enumerate() {
        let y = clean_coord(y_first + (idx as f64) * spacing);
        if port.kind == PortKind::Generic {
            sym.graphics.rects.push(Rect {
                layer: LayerRole::Custom(3),
                a: Point::new(clean_coord(-pin_x_abs - 2.5), clean_coord(y - 2.5)),
                b: Point::new(clean_coord(-pin_x_abs + 2.5), clean_coord(y + 2.5)),
                props: generic_box_props(&port),
            });
        } else {
            sym.pins.push(Pin {
                name: port.name.clone(),
                dir: PinDirection::In,
                pos: Point::new(clean_coord(-pin_x_abs), y),
                size: DEFAULT_PIN_SIZE,
                props: port.props,
            });
        }
        sym.graphics.lines.push(Line {
            layer: LayerRole::SymbolBody,
            a: Point::new(clean_coord(-pin_x_abs), y),
            b: Point::new(clean_coord(-body_hw), y),
            props: Properties::new(),
        });
        sym.graphics.texts.push(Text {
            text: port.name,
            pos: Point::new(
                clean_coord(-body_hw + text_dist),
                clean_coord(y - lab_voffset),
            ),
            rot: Rotation::Deg0,
            flip: false,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::new(),
        });
    }

    for (idx, port) in right_ports.into_iter().enumerate() {
        let y = clean_coord(y_first + (idx as f64) * spacing);
        let (dir, line_layer) = match port.kind {
            PortKind::Output => (PinDirection::Out, LayerRole::SymbolBody),
            PortKind::InOut => (PinDirection::InOut, LayerRole::Custom(7)),
            PortKind::Input | PortKind::Generic => (PinDirection::InOut, LayerRole::SymbolBody),
        };
        sym.pins.push(Pin {
            name: port.name.clone(),
            dir,
            pos: Point::new(clean_coord(pin_x_abs), y),
            size: DEFAULT_PIN_SIZE,
            props: port.props,
        });
        sym.graphics.lines.push(Line {
            layer: line_layer,
            a: Point::new(clean_coord(body_hw), y),
            b: Point::new(clean_coord(pin_x_abs), y),
            props: Properties::new(),
        });
        sym.graphics.texts.push(Text {
            text: port.name,
            pos: Point::new(
                clean_coord(body_hw - text_dist),
                clean_coord(y - lab_voffset),
            ),
            rot: Rotation::Deg0,
            flip: true,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::new(),
        });
    }

    emit_vertical_edge_pins(
        &mut sym, top_ports, body_top, -lead, spacing, text_dist, true,
    );
    emit_vertical_edge_pins(
        &mut sym,
        bottom_ports,
        body_bot,
        lead,
        spacing,
        text_dist,
        false,
    );

    GeneratedSymbolResult {
        symbol: sym,
        warnings,
        preserved_existing_props,
    }
}

/// Width of one letter of a pin label, at its scale of 0.2.
const LABEL_CHAR: f64 = 6.0;

/// Height inside the body for the labels of the pins on its top or bottom edge, in whole
/// grid steps so that the pins stay on the grid. One label is written across; several
/// stand on end, side by side.
fn rail_room(ports: &[ExtractedPort]) -> f64 {
    match ports {
        [] => 0.0,
        [_] => 20.0,
        _ => {
            let longest = ports.iter().map(|p| p.name.chars().count()).max();
            ((longest.unwrap_or(0) as f64 * LABEL_CHAR + 10.0) / 10.0).ceil() * 10.0
        }
    }
}

fn generic_box_props(port: &ExtractedPort) -> Properties {
    let mut props = Properties::new();
    props.set("name", &port.name);
    for (k, v) in port.props.iter() {
        props.set(k, v);
    }
    props
}

fn emit_vertical_edge_pins(
    sym: &mut Symbol,
    ports: Vec<ExtractedPort>,
    body_edge_y: f64,
    lead_dy: f64,
    spacing: f64,
    text_dist: f64,
    is_top: bool,
) {
    if ports.is_empty() {
        return;
    }
    let x_first = -((ports.len() as f64 - 1.0) * 0.5) * spacing;
    let pin_y = clean_coord(body_edge_y + lead_dy);
    let across = ports.len() == 1;
    for (idx, port) in ports.into_iter().enumerate() {
        let x = clean_coord(x_first + (idx as f64) * spacing);
        let dir = match port.kind {
            PortKind::Input | PortKind::Generic => PinDirection::In,
            PortKind::Output => PinDirection::Out,
            PortKind::InOut => PinDirection::InOut,
        };
        sym.pins.push(Pin {
            name: port.name.clone(),
            dir,
            pos: Point::new(x, pin_y),
            size: DEFAULT_PIN_SIZE,
            props: port.props,
        });
        sym.graphics.lines.push(Line {
            layer: LayerRole::SymbolBody,
            a: Point::new(x, clean_coord(body_edge_y)),
            b: Point::new(x, pin_y),
            props: Properties::new(),
        });
        let half = port.name.chars().count() as f64 * LABEL_CHAR * 0.5;
        let (pos, rot, flip) = if across {
            let y = if is_top {
                body_edge_y + text_dist
            } else {
                body_edge_y - text_dist - 8.0
            };
            (Point::new(clean_coord(x - half), y), Rotation::Deg0, false)
        } else {
            let y = if is_top {
                body_edge_y + text_dist
            } else {
                body_edge_y - text_dist
            };
            let at = Point::new(clean_coord(x - 4.0), clean_coord(y));
            (at, Rotation::Deg90, !is_top)
        };
        sym.graphics.texts.push(Text {
            text: port.name,
            pos,
            rot,
            flip,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::new(),
        });
    }
}
