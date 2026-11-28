// SPDX-License-Identifier: GPL-3.0-or-later
//! Engine (layer L2): the single command surface used by the UI, CLI, MCP
//! server, scripts and the built-in assistant.
//!
//! Command ids are our own dotted lower-case names: `<area>.<thing>[.<variant>]`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod base64;

use std::collections::BTreeSet;

use ferroschem_core::{Document, Schematic};
use ferroschem_netlist::{SpiceOptions, extract_connectivity, generate_spice};
use ferroschem_render::{
    LayerPalette, MAX_TRANSFORM_DEPTH, MemoryLibrary, PalettePreset, RenderOptions, Scene2d,
    SceneOptions, render_png, render_svg, resolve_subcircuit_sheet,
};
use serde_json::{Value, json};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("unknown command: {0}")]
    UnknownCommand(String),
    #[error("invalid parameters: {0}")]
    InvalidParams(String),
    #[error("format error: {0}")]
    Format(#[from] ferroschem_format::FormatError),
    #[error("netlist error: {0}")]
    Netlist(#[from] ferroschem_netlist::NetlistError),
    #[error("render error: {0}")]
    Render(#[from] ferroschem_render::RenderError),
}

#[derive(Debug, Clone)]
struct HierarchyEntry {
    document: Document,
    document_name: Option<String>,
    instance_name: String,
}

/// An open design, its symbol/subcircuit library, and its active hierarchy stack.
#[derive(Debug)]
pub struct Session {
    pub document: Document,
    pub document_name: Option<String>,
    pub library: MemoryLibrary,
    hierarchy_stack: Vec<HierarchyEntry>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            document: Document::Schematic(Schematic::default()),
            document_name: None,
            library: MemoryLibrary::new(),
            hierarchy_stack: Vec::new(),
        }
    }
}

impl Session {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the active hierarchy path (e.g. `""` at root, `"x1."` inside `x1`).
    #[must_use]
    pub fn hier_path(&self) -> String {
        let mut out = String::new();
        for entry in &self.hierarchy_stack {
            out.push_str(&entry.instance_name);
            out.push('.');
        }
        out
    }

    /// Run a command by id with JSON parameters. Never opens a dialog.
    pub fn execute(&mut self, id: &str, params: &Value) -> Result<Value, EngineError> {
        match id {
            "sch.wire.count" => {
                let count = self
                    .document
                    .as_schematic()
                    .map_or(0, |sch| sch.wires.len());
                Ok(Value::from(count))
            }
            "doc.load" => self.cmd_doc_load(params),
            "doc.referenced_symbols" => Ok(self.cmd_doc_referenced_symbols()),
            "doc.instances" => Ok(self.cmd_doc_instances()),
            "lib.register_symbol" => self.cmd_lib_register_symbol(params),
            "lib.register_schematic" => self.cmd_lib_register_schematic(params),
            "hier.descend" => self.cmd_hier_descend(params),
            "hier.ascend" => self.cmd_hier_ascend(),
            "net.list" => self.cmd_net_list(),
            "net.inspect" => self.cmd_net_inspect(params),
            "netlist.spice" => self.cmd_netlist_spice(params),
            "view.render" => self.cmd_view_render(params),
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }

    fn cmd_doc_load(&mut self, params: &Value) -> Result<Value, EngineError> {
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
        self.document = doc;
        self.document_name = name;
        self.hierarchy_stack.clear();
        Ok(summary)
    }

    fn cmd_doc_referenced_symbols(&self) -> Value {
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

    fn cmd_doc_instances(&self) -> Value {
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
                    "schematic": inst.props.get("schematic"),
                })
            })
            .collect();
        Value::Array(list)
    }

    fn cmd_lib_register_symbol(&mut self, params: &Value) -> Result<Value, EngineError> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `name`".into()))?;
        let text = params
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `text`".into()))?;
        let sym = ferroschem_format::parse_symbol(text)?;
        let pin_count = sym.pins.len();
        self.library.insert_symbol(name, sym);
        Ok(json!({
            "registered": name,
            "pins": pin_count,
        }))
    }

    fn cmd_lib_register_schematic(&mut self, params: &Value) -> Result<Value, EngineError> {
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
        Ok(json!({
            "registered": name,
            "wires": wires,
            "instances": instances,
        }))
    }

    fn cmd_hier_descend(&mut self, params: &Value) -> Result<Value, EngineError> {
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

        let inst = sch
            .instances
            .get(inst_idx)
            .ok_or_else(|| EngineError::InvalidParams("instance index out of bounds".into()))?;
        let target = resolve_subcircuit_sheet(inst, &self.library).ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "no registered subcircuit schematic found for `{}`",
                inst.symbol
            ))
        })?;

        let inst_label = inst
            .instance_name()
            .map_or_else(|| format!("inst{inst_idx}"), str::to_owned);
        let next_doc = Document::Schematic(target.schematic.clone());
        let next_name = target.name;

        let prev_doc = std::mem::replace(&mut self.document, next_doc);
        let prev_name = self.document_name.replace(next_name.clone());
        self.hierarchy_stack.push(HierarchyEntry {
            document: prev_doc,
            document_name: prev_name,
            instance_name: inst_label,
        });

        Ok(json!({
            "path": self.hier_path(),
            "document": self.document_name,
            "depth": self.hierarchy_stack.len(),
        }))
    }

    fn cmd_hier_ascend(&mut self) -> Result<Value, EngineError> {
        let parent = self
            .hierarchy_stack
            .pop()
            .ok_or_else(|| EngineError::InvalidParams("already at root schematic sheet".into()))?;
        self.document = parent.document;
        self.document_name = parent.document_name;
        Ok(json!({
            "path": self.hier_path(),
            "document": self.document_name,
            "depth": self.hierarchy_stack.len(),
        }))
    }

    fn cmd_net_list(&self) -> Result<Value, EngineError> {
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let graph = extract_connectivity(sch, &self.library)?;
        let nets: Vec<Value> = graph
            .nets
            .values()
            .map(|net| {
                json!({
                    "name": net.name,
                    "bus_width": net.bus_width,
                    "is_unnamed": net.is_unnamed,
                    "is_global": net.is_global,
                    "global_kind": net.global_kind,
                    "is_port": net.is_port,
                    "is_noconn": net.is_noconn,
                    "wire_count": net.wire_indices.len(),
                    "device_pin_count": net.device_pins.len(),
                })
            })
            .collect();
        let pin_to_net: Vec<Value> = graph
            .pin_to_net
            .iter()
            .map(|(&(instance_index, pin_index), net)| {
                json!({
                    "instance_index": instance_index,
                    "pin_index": pin_index,
                    "net": net,
                })
            })
            .collect();

        Ok(json!({
            "nets": nets,
            "ports": graph.ports,
            "wire_to_net": graph.wire_to_net,
            "pin_to_net": pin_to_net,
            "diagnostics": graph.diagnostics,
            "has_shorts": graph.has_shorts(),
        }))
    }

    fn cmd_net_inspect(&self, params: &Value) -> Result<Value, EngineError> {
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `name`".into()))?;
        let graph = extract_connectivity(sch, &self.library)?;
        let net = graph
            .net(name)
            .ok_or_else(|| EngineError::InvalidParams(format!("net `{name}` not found")))?;
        let signals = graph
            .expand_net(name)
            .map(|e| e.items)
            .unwrap_or_else(|_| vec![name.to_owned()]);

        Ok(json!({
            "name": net.name,
            "bus_width": net.bus_width,
            "signals": signals,
            "is_unnamed": net.is_unnamed,
            "is_global": net.is_global,
            "global_kind": net.global_kind,
            "is_port": net.is_port,
            "is_noconn": net.is_noconn,
            "wire_indices": net.wire_indices,
            "device_pins": net.device_pins,
            "label_instances": net.label_instances,
        }))
    }

    fn cmd_netlist_spice(&self, params: &Value) -> Result<Value, EngineError> {
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let top_name = match params.get("top_name") {
            None | Some(Value::Null) => self.document_name.as_deref().unwrap_or("top").to_owned(),
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`top_name` must be a string".into()))?
                .to_owned(),
        };
        let top_is_subckt = parse_bool_param(params, "top_is_subckt", false)?;
        let uppercase_subckt = parse_bool_param(params, "uppercase_subckt", false)?;
        let spiceprefix = parse_bool_param(params, "spiceprefix", true)?;
        let hierarchical = parse_bool_param(params, "hierarchical", true)?;

        let opts = SpiceOptions {
            top_name: top_name.clone(),
            top_is_subckt,
            uppercase_subckt,
            spiceprefix,
            hierarchical,
        };
        let result = generate_spice(sch, &self.library, &opts)?;
        Ok(json!({
            "format": "spice",
            "top_name": top_name,
            "spice": result.text,
            "subcircuits": result.subcircuits,
            "globals": result.globals,
            "diagnostics": result.diagnostics,
        }))
    }

    fn cmd_view_render(&self, params: &Value) -> Result<Value, EngineError> {
        let format = match params.get("format") {
            None | Some(Value::Null) => "svg",
            Some(v) => v.as_str().ok_or_else(|| {
                EngineError::InvalidParams("`format` must be \"svg\" or \"png\"".into())
            })?,
        };

        let preset_name = match params.get("palette") {
            None | Some(Value::Null) => "dark_ic",
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`palette` must be a string".into()))?,
        };
        let preset = PalettePreset::from_name(preset_name).ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "unknown palette `{preset_name}` (expected dark_ic, light_cad, or paper)"
            ))
        })?;

        let width = parse_u32_param(params, "width", 800)?;
        let height = parse_u32_param(params, "height", 600)?;
        let padding_px = parse_f64_param(params, "padding", 32.0)?;
        let show_grid = parse_bool_param(params, "grid", false)?;
        let show_hidden_text = parse_bool_param(params, "show_hidden_text", false)?;
        let show_pins = parse_bool_param(params, "show_pins", true)?;

        let palette = LayerPalette::from_preset(preset);
        let hier_path = self.hier_path();
        let scene = Scene2d::from_document_with_resolver(
            &self.document,
            &palette,
            &SceneOptions {
                show_hidden_text,
                show_pins,
            },
            &self.library,
            self.document_name.as_deref(),
            &hier_path,
        );
        let render_opts = RenderOptions {
            width,
            height,
            padding_px,
            show_grid,
            ..RenderOptions::default()
        };

        if format.eq_ignore_ascii_case("svg") {
            let svg = render_svg(&scene, &render_opts)?;
            Ok(json!({
                "format": "svg",
                "width": width,
                "height": height,
                "palette": preset.as_str(),
                "svg": svg,
            }))
        } else if format.eq_ignore_ascii_case("png") {
            let png = render_png(&scene, &render_opts)?;
            let png_base64 = base64::encode(&png);
            Ok(json!({
                "format": "png",
                "width": width,
                "height": height,
                "palette": preset.as_str(),
                "png_base64": png_base64,
            }))
        } else {
            Err(EngineError::InvalidParams(format!(
                "unsupported render format `{format}` (expected svg or png)"
            )))
        }
    }
}

fn parse_u32_param(params: &Value, key: &str, default: u32) -> Result<u32, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a positive u32"))),
    }
}

fn parse_f64_param(params: &Value, key: &str, default: f64) -> Result<f64, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a finite number"))),
    }
}

fn parse_bool_param(params: &Value, key: &str, default: bool) -> Result<bool, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a boolean"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn renders_svg_and_png_via_view_render_command() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        let sym_text = "v {xschem version=3.4.8}\nK {type=resistor}\nL 4 0 -20 0 20 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\n";
        let loaded = s.execute("doc.load", &json!({ "text": sym_text }))?;
        assert_eq!(loaded.get("kind").and_then(Value::as_str), Some("symbol"));

        let svg_res = s.execute(
            "view.render",
            &json!({ "format": "svg", "palette": "light_cad", "width": 320, "height": 240, "grid": true }),
        )?;
        let svg = svg_res
            .get("svg")
            .and_then(Value::as_str)
            .ok_or("missing svg output")?;
        assert!(svg.contains("<svg"));
        assert!(svg.contains("</svg>"));

        let png_res = s.execute(
            "view.render",
            &json!({ "format": "png", "palette": "dark_ic", "width": 320, "height": 240 }),
        )?;
        let b64 = png_res
            .get("png_base64")
            .and_then(Value::as_str)
            .ok_or("missing png_base64 output")?;
        let raw_png = base64::decode(b64)?;
        assert!(raw_png.starts_with(b"\x89PNG\r\n\x1a\n"));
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
    fn rejects_unknown_command_or_bad_render_params() {
        let mut s = Session::new();
        assert!(matches!(
            s.execute("nope", &Value::Null),
            Err(EngineError::UnknownCommand(_))
        ));
        assert!(matches!(
            s.execute("view.render", &json!({ "format": "bmp" })),
            Err(EngineError::InvalidParams(_))
        ));
        assert!(matches!(
            s.execute("view.render", &json!({ "palette": "neon" })),
            Err(EngineError::InvalidParams(_))
        ));
    }

    #[test]
    fn extracts_connectivity_on_parsed_rc_lowpass_and_xschem_cmos_inv()
    -> Result<(), Box<dyn std::error::Error>> {
        use ferroschem_core::{MemoryLibrary, PinDirection};
        use ferroschem_netlist::{GlobalKind, extract_connectivity};

        let mut lib = MemoryLibrary::new();
        lib.insert_symbol(
            "devices/ipin.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=ipin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/opin.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=opin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/gnd.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=l1 lab=0\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/res.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/capa.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=capacitor template=\"name=C1 value=1p\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=p dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=m dir=inout}\n",
            )?,
        );

        let rc_sch = ferroschem_format::parse_schematic(
            "v {xschem version=3.4.8}\n\
             N 0 0 40 0 {lab=VIN}\n\
             N 100 0 180 0 {lab=VOUT}\n\
             N 140 0 140 40 {lab=#net1}\n\
             N 140 100 140 140 {lab=0}\n\
             C {devices/ipin.sym} 0 0 0 0 {name=p1 lab=VIN}\n\
             C {devices/res.sym} 70 0 1 0 {name=R1 value=10k}\n\
             C {devices/capa.sym} 140 70 0 0 {name=C1 value=1n}\n\
             C {devices/opin.sym} 180 0 0 0 {name=p2 lab=VOUT}\n\
             C {devices/gnd.sym} 140 140 0 0 {name=g1}\n",
        )?;

        let rc_graph = extract_connectivity(&rc_sch, &lib)?;
        assert!(rc_graph.diagnostics.is_empty());
        assert_eq!(rc_graph.net_names(), vec!["0", "VIN", "VOUT"]);
        assert_eq!(rc_graph.net_for_wire(2), Some("VOUT"));
        assert_eq!(rc_graph.net_for_pin(1, 1), Some("VIN")); // R1.M at (40,0)
        assert_eq!(rc_graph.net_for_pin(1, 0), Some("VOUT")); // R1.P at (100,0)
        assert_eq!(rc_graph.net_for_pin(2, 0), Some("VOUT")); // C1.p at (140,40)
        assert_eq!(rc_graph.net_for_pin(2, 1), Some("0")); // C1.m at (140,100)
        assert_eq!(
            rc_graph.net("0").and_then(|n| n.global_kind),
            Some(GlobalKind::Ground)
        );
        assert_eq!(rc_graph.ports.len(), 2);
        assert_eq!(rc_graph.ports[0].direction, PinDirection::In);
        assert_eq!(rc_graph.ports[1].direction, PinDirection::Out);

        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cmos_path = repo_root.join("reference/xschem/xschem_library/examples/cmos_inv.sch");
        if cmos_path.exists() {
            let devices_dir = repo_root.join("reference/xschem/xschem_library/devices");
            let mut xschem_lib = MemoryLibrary::new();
            for sym_file in [
                "opin.sym",
                "ipin.sym",
                "vdd.sym",
                "lab_pin.sym",
                "pmos4.sym",
                "nmos4.sym",
                "title.sym",
                "res.sym",
                "ammeter.sym",
            ] {
                let text = std::fs::read_to_string(devices_dir.join(sym_file))?;
                let sym = ferroschem_format::parse_symbol(&text)?;
                xschem_lib.insert_symbol(format!("devices/{sym_file}"), sym);
            }

            let cmos_text = std::fs::read_to_string(&cmos_path)?;
            let cmos_sch = ferroschem_format::parse_schematic(&cmos_text)?;
            let graph = extract_connectivity(&cmos_sch, &xschem_lib)?;

            assert!(
                graph.diagnostics.is_empty(),
                "unexpected diagnostics: {:?}",
                graph.diagnostics
            );
            assert_eq!(
                graph.net_names(),
                vec!["0", "A", "D", "VDD", "Z", "net1", "net2"]
            );
            assert_eq!(graph.ports.len(), 2);
            assert!(
                graph
                    .ports
                    .iter()
                    .any(|p| p.name == "A" && p.direction == PinDirection::In)
            );
            assert!(
                graph
                    .ports
                    .iter()
                    .any(|p| p.name == "Z" && p.direction == PinDirection::Out)
            );
            assert_eq!(
                graph.net("VDD").and_then(|n| n.global_kind),
                Some(GlobalKind::Global)
            );
        }

        Ok(())
    }

    #[test]
    fn extracts_bus_taps_and_vectorized_instances_from_parsed_schematics()
    -> Result<(), Box<dyn std::error::Error>> {
        use ferroschem_core::MemoryLibrary;
        use ferroschem_netlist::{extract_connectivity, map_pin_bus_to_instances};

        let mut lib = MemoryLibrary::new();
        lib.insert_symbol(
            "devices/bus_tap.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.6}\nK {type=bus_tap template=\"name=l1 lab=[0]\"}\n\
                 B 5 9.375 -10.625 10.625 -9.375 {name=tap dir=inout}\n\
                 B 5 -0.625 -0.625 0.625 0.625 {name=bus dir=inout}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/res.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=resistor template=\"name=R1 value=1k\"}\n\
                 B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\n\
                 B 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/gnd.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=l1 lab=0\"}\n\
                 B 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
            )?,
        );

        let sch = ferroschem_format::parse_schematic(
            "v {xschem version=3.4.8}\n\
             N 0 0 120 0 {bus=true lab=DATA[7:0]}\n\
             N 60 10 60 50 {}\n\
             C {devices/bus_tap.sym} 50 0 1 0 {name=t1 lab=[3:0]}\n\
             C {devices/res.sym} 60 80 0 0 {name=R1[3:0] value=1k}\n\
             C {devices/gnd.sym} 60 110 0 0 {name=g1}\n",
        )?;

        let graph = extract_connectivity(&sch, &lib)?;
        assert!(graph.diagnostics.is_empty());
        assert_eq!(graph.net_for_wire(0), Some("DATA[7:0]"));
        assert_eq!(graph.net_for_wire(1), Some("DATA[3:0]"));
        assert_eq!(graph.net("DATA[7:0]").map(|n| n.bus_width), Some(8));
        assert_eq!(graph.net("DATA[3:0]").map(|n| n.bus_width), Some(4));
        assert_eq!(graph.net_for_pin(1, 0), Some("DATA[3:0]"));
        assert_eq!(graph.net_for_pin(1, 1), Some("0"));

        let mapped_p = map_pin_bus_to_instances("R1[3:0]", "P", "DATA[3:0]")?;
        assert_eq!(mapped_p[0].instance_name, "R1[3]");
        assert_eq!(mapped_p[0].signals, vec!["DATA[3]"]);
        assert_eq!(mapped_p[3].instance_name, "R1[0]");
        assert_eq!(mapped_p[3].signals, vec!["DATA[0]"]);

        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bus_path = repo_root.join("reference/xschem/xschem_library/examples/test_bus_tap.sch");
        if bus_path.exists() {
            let devices_dir = repo_root.join("reference/xschem/xschem_library/devices");
            let mut xschem_lib = MemoryLibrary::new();
            for sym_file in ["lab_pin.sym", "bus_tap.sym", "res.sym", "title.sym"] {
                let text = std::fs::read_to_string(devices_dir.join(sym_file))?;
                xschem_lib.insert_symbol(
                    format!("devices/{sym_file}"),
                    ferroschem_format::parse_symbol(&text)?,
                );
            }

            let bus_sch = ferroschem_format::parse_schematic(&std::fs::read_to_string(&bus_path)?)?;
            let bus_graph = extract_connectivity(&bus_sch, &xschem_lib)?;
            assert!(
                !bus_graph.has_shorts(),
                "unexpected shorts: {:?}",
                bus_graph.diagnostics
            );
            assert_eq!(bus_graph.net("DATA[15:0]").map(|n| n.bus_width), Some(16));
            assert_eq!(bus_graph.net("DATA[7:4]").map(|n| n.bus_width), Some(4));
            assert_eq!(bus_graph.net("DATA[11:8]").map(|n| n.bus_width), Some(4));
            assert_eq!(bus_graph.net("DATA[3:0]").map(|n| n.bus_width), Some(4));
            assert_eq!(bus_graph.net("DATA[15:12]").map(|n| n.bus_width), Some(4));
            assert_eq!(bus_graph.net("DIN[15..0]").map(|n| n.bus_width), Some(16));
            assert_eq!(bus_graph.net("DIN0").map(|n| n.bus_width), Some(1));
            assert_eq!(bus_graph.net("DIN[4..1]").map(|n| n.bus_width), Some(4));
            assert_eq!(bus_graph.net("ADD[3:0]").map(|n| n.bus_width), Some(4));
            assert_eq!(bus_graph.net("DOUT[15:0]").map(|n| n.bus_width), Some(16));
            assert_eq!(bus_graph.net("DOUT[7:1]").map(|n| n.bus_width), Some(7));
            assert_eq!(bus_graph.net("DOUT[15:8]").map(|n| n.bus_width), Some(8));
        }

        Ok(())
    }

    #[test]
    fn generates_spice_netlists_for_parsed_hierarchy_and_xschem_cmos_inv()
    -> Result<(), Box<dyn std::error::Error>> {
        use ferroschem_core::MemoryLibrary;
        use ferroschem_netlist::{SpiceOptions, generate_spice};

        let mut lib = MemoryLibrary::new();
        lib.insert_symbol(
            "devices/vsource.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=vsource format=\"@name @pinlist @value@savecurrent\" template=\"name=V1 value=3 savecurrent=false\"}\n\
                 B 5 -2.5 -32.5 2.5 -27.5 {name=p dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=m dir=inout}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/res.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\n\
                 B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/gnd.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=l1 lab=0\"}\n\
                 B 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/vdd.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=label global=true template=\"name=l1 lab=VDD\"}\n\
                 B 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/ipin.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=ipin format=\"*.ipin @lab\" template=\"name=p1 lab=xxx\"}\n\
                 B 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/opin.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=opin format=\"*.opin @lab\" template=\"name=p1 lab=xxx\"}\n\
                 B 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n",
            )?,
        );
        lib.insert_symbol(
            "devices/code.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=netlist_commands format=\"\n@value\n\" template=\"name=s1 only_toplevel=false value=\"}\n",
            )?,
        );
        lib.insert_symbol(
            "inv.sym",
            ferroschem_format::parse_symbol(
                "v {xschem version=3.4.8}\nK {type=subcircuit format=\"@name @pinlist @symname RVAL=@RVAL\" template=\"name=X1 RVAL=1k\"}\n\
                 B 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in}\nB 5 17.5 -2.5 22.5 2.5 {name=Z dir=out}\n",
            )?,
        );
        lib.insert_schematic(
            "inv.sch",
            ferroschem_format::parse_schematic(
                "v {xschem version=3.4.8}\n\
                 N 0 0 0 10 {lab=A}\nN 0 70 0 80 {lab=Z}\nN 50 0 80 0 {}\n\
                 C {devices/ipin.sym} 0 0 0 0 {name=p1 lab=A}\n\
                 C {devices/opin.sym} 0 80 0 0 {name=p2 lab=Z}\n\
                 C {devices/res.sym} 0 40 0 0 {name=R1 value=RVAL}\n\
                 C {devices/vdd.sym} 50 0 0 0 {name=v1}\n",
            )?,
        );

        let top = ferroschem_format::parse_schematic(
            "v {xschem version=3.4.8}\n\
             N 0 0 40 0 {lab=IN}\nN 80 0 120 0 {lab=OUT}\nN 0 60 20 60 {}\n\
             C {devices/vsource.sym} 0 30 0 0 {name=V1 value=\"DC 1.2\"}\n\
             C {devices/gnd.sym} 0 60 0 0 {name=g1}\n\
             C {inv.sym} 60 0 0 0 {name=X1 RVAL=3.3k}\n\
             C {devices/code.sym} 0 200 0 0 {name=s1 place=end value=\".tran 1n 5n\"}\n",
        )?;

        let sp = generate_spice(
            &top,
            &lib,
            &SpiceOptions {
                top_name: "top.sch".into(),
                ..SpiceOptions::default()
            },
        )?;
        assert!(sp.text.contains("V1 IN 0 DC 1.2"));
        assert!(sp.text.contains("X1 IN OUT inv RVAL=3.3k"));
        assert!(sp.text.contains(".subckt inv A Z RVAL=1k"));
        assert!(sp.text.contains("R1 A Z RVAL m=1"));
        assert!(sp.text.contains(".global VDD"));
        assert!(sp.text.contains(".tran 1n 5n"));
        assert!(sp.text.ends_with(".end\n"));

        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cmos_path = repo_root.join("reference/xschem/xschem_library/examples/cmos_inv.sch");
        if cmos_path.exists() {
            let devices_dir = repo_root.join("reference/xschem/xschem_library/devices");
            let mut xschem_lib = MemoryLibrary::new();
            for sym_file in [
                "opin.sym",
                "ipin.sym",
                "vdd.sym",
                "lab_pin.sym",
                "pmos4.sym",
                "nmos4.sym",
                "title.sym",
                "res.sym",
                "ammeter.sym",
            ] {
                let text = std::fs::read_to_string(devices_dir.join(sym_file))?;
                xschem_lib.insert_symbol(
                    format!("devices/{sym_file}"),
                    ferroschem_format::parse_symbol(&text)?,
                );
            }

            let cmos_sch =
                ferroschem_format::parse_schematic(&std::fs::read_to_string(&cmos_path)?)?;
            let flat = generate_spice(
                &cmos_sch,
                &xschem_lib,
                &SpiceOptions {
                    top_name: "cmos_inv.sch".into(),
                    ..SpiceOptions::default()
                },
            )?;
            assert!(flat.diagnostics.is_empty(), "{:?}", flat.diagnostics);
            assert!(flat.text.contains("*.opin Z"));
            assert!(flat.text.contains("*.ipin A"));
            assert!(flat.text.contains("M2 net1 A VDD VDD p w=WP l=LLP m=1"));
            assert!(flat.text.contains("M1 D A 0 0 n w=WN l=LLN m=1"));
            assert!(flat.text.contains("R1 net2 D 10 m=1"));
            assert!(flat.text.contains("V1 net1 D 0"));
            assert!(flat.text.contains("Vmeas net2 Z 0"));
            assert!(flat.text.contains(".save I(Vmeas)"));
            assert!(flat.text.contains(".global VDD"));
            assert!(!flat.text.contains("title"));
            assert!(flat.text.ends_with(".end\n"));

            let sub = generate_spice(
                &cmos_sch,
                &xschem_lib,
                &SpiceOptions {
                    top_name: "cmos_inv.sch".into(),
                    top_is_subckt: true,
                    ..SpiceOptions::default()
                },
            )?;
            assert!(sub.text.contains(".subckt cmos_inv Z A"));
            assert!(sub.text.contains("*.PININFO Z:O A:I"));
            assert!(sub.text.contains(".ends\n"));
            assert!(!sub.text.ends_with(".end\n"));
        }

        Ok(())
    }

    #[test]
    fn executes_net_list_net_inspect_and_netlist_spice_commands()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();

        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/res.sym",
                "text": "v {xschem version=3.4.8}\nK {type=resistor format=\"@name @pinlist @value m=@m\" template=\"name=R1 value=1k m=1\"}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\nB 5 -2.5 27.5 2.5 32.5 {name=M dir=inout}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/gnd.sym",
                "text": "v {xschem version=3.4.8}\nK {type=label global=ground template=\"name=l1 lab=0\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/ipin.sym",
                "text": "v {xschem version=3.4.8}\nK {type=ipin format=\"*.ipin @lab\" template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n"
            }),
        )?;

        let sch_text = "v {xschem version=3.4.8}\n\
            N 0 0 40 0 {lab=BUS[1:0]}\n\
            N 40 60 40 80 {}\n\
            C {devices/ipin.sym} 0 0 0 0 {name=p1 lab=BUS[1:0]}\n\
            C {devices/res.sym} 40 30 0 0 {name=R1[1:0] value=2k}\n\
            C {devices/gnd.sym} 40 80 0 0 {name=g1}\n";
        s.execute(
            "doc.load",
            &json!({ "name": "bus_div.sch", "text": sch_text }),
        )?;

        let list = s.execute("net.list", &Value::Null)?;
        assert_eq!(list.get("has_shorts").and_then(Value::as_bool), Some(false));
        let nets = list
            .get("nets")
            .and_then(Value::as_array)
            .ok_or("missing nets array")?;
        assert_eq!(nets.len(), 2);

        let inspected = s.execute("net.inspect", &json!({ "name": "BUS[1:0]" }))?;
        assert_eq!(inspected.get("bus_width").and_then(Value::as_u64), Some(2));
        assert_eq!(inspected.get("signals"), Some(&json!(["BUS[1]", "BUS[0]"])));

        let spice = s.execute("netlist.spice", &json!({ "top_is_subckt": true }))?;
        let spice_text = spice
            .get("spice")
            .and_then(Value::as_str)
            .ok_or("missing spice output")?;
        assert!(spice_text.contains(".subckt bus_div BUS[1] BUS[0]"));
        assert!(spice_text.contains("R1[1] BUS[1] 0 2k m=1"));
        assert!(spice_text.contains("R1[0] BUS[0] 0 2k m=1"));

        assert!(matches!(
            s.execute("net.inspect", &json!({ "name": "MISSING" })),
            Err(EngineError::InvalidParams(_))
        ));
        s.execute(
            "doc.load",
            &json!({ "text": "v {xschem version=3.4.8}\nK {type=resistor}\n" }),
        )?;
        assert!(matches!(
            s.execute("net.list", &Value::Null),
            Err(EngineError::InvalidParams(_))
        ));
        Ok(())
    }
}
