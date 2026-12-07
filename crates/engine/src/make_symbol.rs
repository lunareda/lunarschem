// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 FerroSchem Contributors
// Adapted from XSCHEM, Copyright (C) 1998-2026 Stefan Frederik Schippers (GPL-2.0-or-later)
//! "Make Symbol from Schematic" generator and `sym.generate_from_schematic`
//! command in `L2 engine`.

use std::collections::HashSet;

use ferroschem_core::{
    DEFAULT_PIN_SIZE, LayerRole, Line, Pin, PinDirection, Point, Properties, Rect, Rotation,
    Schematic, Symbol, SymbolResolver, Text,
};
use serde_json::{Value, json};

use crate::edit_sym::pin_to_json;
use crate::{EngineError, Session, parse_bool_param, parse_f64_param};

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
    /// Distance from symbol origin `(0, 0)` to left/right pin tips (`150.0` by default).
    pub half_width: f64,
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
            symbol_name: "untitled.fsym".to_owned(),
            pin_layout: PinLayoutMode::Classic,
            half_width: 150.0,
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

        let half_width = parse_f64_param(params, "width", 150.0)?;
        if half_width < 40.0 {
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
                Some(ferroschem_format::parse_symbol(txt)?)
            }
        };

        if preserve_existing_props && existing_from_param.is_none() {
            self.ensure_symbol_loaded(&symbol_name);
        }

        let generated = {
            let sch = self.document.as_schematic().ok_or_else(|| {
                EngineError::InvalidParams("active document is not a schematic".into())
            })?;
            let resolver = self.resolver();
            let existing_sym = if preserve_existing_props {
                existing_from_param
                    .as_ref()
                    .or_else(|| resolver.resolve_symbol(&symbol_name))
            } else {
                None
            };
            let opts = MakeSymbolOptions {
                symbol_name: symbol_name.clone(),
                pin_layout,
                half_width,
                pin_spacing,
                lead_length: 20.0,
                preserve_existing_props,
            };
            generate_symbol_from_schematic(sch, &resolver, existing_sym, &opts)
        };

        let text = match format {
            "native" => ferroschem_format::native::write_symbol(&generated.symbol),
            _ => ferroschem_format::xschem::write_symbol(&generated.symbol),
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
        return "untitled.fsym".to_owned();
    };
    if let Some(stem) = raw.strip_suffix(".fsch") {
        format!("{stem}.fsym")
    } else if let Some(stem) = raw.strip_suffix(".sch") {
        format!("{stem}.sym")
    } else if raw.ends_with(".fsym") || raw.ends_with(".sym") {
        raw.to_owned()
    } else {
        format!("{raw}.fsym")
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
        .strip_suffix(".fsym")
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
        "vdd" | "vcc" | "avdd" | "dvdd" | "vdda" | "vddd" | "vp" | "vpos" | "vbat"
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
    let body_hw = (opts.half_width - lead).max(min_body_hw);
    let pin_x_abs = body_hw + lead;

    let lr_rows = left_ports.len().max(right_ports.len()).max(1);
    let y_first = -((lr_rows as f64 - 1.0) * 0.5) * spacing;
    let mut body_top = y_first - spacing * 0.5;
    let mut body_bot = y_first + (lr_rows as f64) * spacing - spacing * 0.5;
    if (!top_ports.is_empty() || !bottom_ports.is_empty()) && (body_bot - body_top) < 40.0 {
        body_top -= 10.0;
        body_bot += 10.0;
    }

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

    let sym_stem = opts
        .symbol_name
        .rsplit('/')
        .next()
        .unwrap_or(&opts.symbol_name);
    let title_x = clean_coord(-(sym_stem.len() as f64) * 0.5 * 0.3 * 30.0);
    sym.graphics.texts.push(Text {
        text: "@symname".to_owned(),
        pos: Point::new(title_x, clean_coord(-20.0 * 0.3)),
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
        let label_y = if is_top {
            clean_coord(body_edge_y + text_dist)
        } else {
            clean_coord(body_edge_y - text_dist)
        };
        sym.graphics.texts.push(Text {
            text: port.name,
            pos: Point::new(clean_coord(x - 4.0), label_y),
            rot: Rotation::Deg90,
            flip: !is_top,
            xscale: 0.2,
            yscale: 0.2,
            layer: LayerRole::Text,
            props: Properties::new(),
        });
    }
}
