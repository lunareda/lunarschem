// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only connectivity, SPICE netlist, and rendering query commands
//! (`net.*`, `netlist.*`, `view.render`).

use ferroschem_netlist::{
    SpiceOptions, VerilogOptions, VhdlOptions, extract_connectivity, generate_spice_with_evaluator,
    generate_verilog_with_evaluator, generate_vhdl_with_evaluator,
};
use ferroschem_render::{
    LayerPalette, PalettePreset, RenderOptions, Scene2d, SceneOptions, render_png, render_svg,
};
use serde_json::{Value, json};

use crate::library::{SessionResolver, builtin_fundamentals};
use crate::project::{SessionScriptHost, default_session_vfs};
use crate::{EngineError, Session, base64, parse_bool_param, parse_f64_param, parse_u32_param};

impl Session {
    /// Build a resolved [`Scene2d`] with inline `tcleval(...)` / `lua(...)` expressions
    /// evaluated against a sandboxed session VFS and host (no host filesystem or env access).
    #[must_use]
    pub fn build_evaluated_scene(
        &mut self,
        palette: &LayerPalette,
        options: &SceneOptions,
    ) -> Scene2d {
        let vfs = ferroschem_script::MemoryVfs {
            env: self.script_runtime.config.pdk.vars.clone(),
            ..Default::default()
        };
        self.build_scene_with_vfs(palette, options, &vfs)
    }

    fn build_scene_with_vfs(
        &mut self,
        palette: &LayerPalette,
        options: &SceneOptions,
        vfs: &dyn ferroschem_script::ScriptVfs,
    ) -> Scene2d {
        self.ensure_all_sheet_symbols_loaded();
        let hier_path = self.hier_path();
        let resolver = SessionResolver {
            project: &self.library,
            external: &self.external_symbols,
            builtins: &builtin_fundamentals().memory,
        };
        let mut host = SessionScriptHost::new(hier_path.clone(), self.sim_dataset.as_ref());
        let mut evaluator = self.script_runtime.evaluator(vfs, &mut host);
        Scene2d::from_document_with_evaluator(
            &self.document,
            palette,
            options,
            &resolver,
            self.document_name.as_deref(),
            &hier_path,
            Some(&mut evaluator),
        )
    }
    pub(crate) fn cmd_net_list(&mut self) -> Result<Value, EngineError> {
        self.ensure_all_sheet_symbols_loaded();
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let resolver = self.resolver();
        let graph = extract_connectivity(sch, &resolver)?;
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

    pub(crate) fn cmd_net_inspect(&mut self, params: &Value) -> Result<Value, EngineError> {
        self.ensure_all_sheet_symbols_loaded();
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `name`".into()))?;
        let resolver = self.resolver();
        let graph = extract_connectivity(sch, &resolver)?;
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

    pub(crate) fn cmd_netlist_spice(&mut self, params: &Value) -> Result<Value, EngineError> {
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
        let strict_scripts = parse_bool_param(params, "strict_scripts", false)?;
        let lvs_netlist = parse_bool_param(params, "lvs_netlist", false)?;
        let lvs_ignore = parse_bool_param(params, "lvs_ignore", false)?;
        let simulator_override = match params.get("simulator") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let raw = v
                    .as_str()
                    .ok_or_else(|| {
                        EngineError::InvalidParams("`simulator` must be a string".into())
                    })?
                    .trim();
                if raw.is_empty() {
                    return Err(EngineError::InvalidParams(
                        "`simulator` must not be empty".into(),
                    ));
                }
                Some(raw.to_owned())
            }
        };

        self.ensure_all_sheet_symbols_loaded();
        let hier_path = self.hier_path();
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let resolver = SessionResolver {
            project: &self.library,
            external: &self.external_symbols,
            builtins: &builtin_fundamentals().memory,
        };
        let prev_simulator = self.script_runtime.spice_simulator();
        if let Some(sim) = simulator_override.as_deref() {
            self.script_runtime.set_spice_simulator(Some(sim));
        }
        let vfs = default_session_vfs();
        let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_ref());
        let opts = SpiceOptions {
            top_name: top_name.clone(),
            top_is_subckt,
            uppercase_subckt,
            spiceprefix,
            hierarchical,
            strict_scripts,
            lvs_netlist,
            lvs_ignore,
        };
        let result = {
            let mut evaluator = self.script_runtime.evaluator(&vfs, &mut host);
            generate_spice_with_evaluator(sch, &resolver, &opts, Some(&mut evaluator))
        };
        if simulator_override.is_some() {
            self.script_runtime
                .set_spice_simulator(prev_simulator.as_deref());
        }
        let result = result?;
        Ok(json!({
            "format": "spice",
            "top_name": top_name,
            "spice": result.text,
            "subcircuits": result.subcircuits,
            "globals": result.globals,
            "diagnostics": result.diagnostics,
        }))
    }

    pub(crate) fn cmd_netlist_verilog(&mut self, params: &Value) -> Result<Value, EngineError> {
        let top_name = match params.get("top_name") {
            None | Some(Value::Null) => self.document_name.as_deref().unwrap_or("top").to_owned(),
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`top_name` must be a string".into()))?
                .to_owned(),
        };
        let hierarchical = parse_bool_param(params, "hierarchical", true)?;
        let verilog_2001 = parse_bool_param(params, "verilog_2001", true)?;
        let bitblast = parse_bool_param(params, "bitblast", false)?;
        let split_files = parse_bool_param(params, "split_files", false)?;
        let strict_scripts = parse_bool_param(params, "strict_scripts", false)?;
        let lvs_ignore = parse_bool_param(params, "lvs_ignore", false)?;

        self.ensure_all_sheet_symbols_loaded();
        let hier_path = self.hier_path();
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let resolver = SessionResolver {
            project: &self.library,
            external: &self.external_symbols,
            builtins: &builtin_fundamentals().memory,
        };
        let vfs = default_session_vfs();
        let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_ref());
        let mut evaluator = self.script_runtime.evaluator(&vfs, &mut host);

        let opts = VerilogOptions {
            top_name: top_name.clone(),
            hierarchical,
            verilog_2001,
            bitblast,
            split_files,
            strict_scripts,
            lvs_ignore,
        };
        let result = generate_verilog_with_evaluator(sch, &resolver, &opts, Some(&mut evaluator))?;
        Ok(json!({
            "format": "verilog",
            "top_name": top_name,
            "verilog": result.text,
            "modules": result.modules,
            "files": result.files,
            "diagnostics": result.diagnostics,
        }))
    }

    pub(crate) fn cmd_netlist_vhdl(&mut self, params: &Value) -> Result<Value, EngineError> {
        let top_name = match params.get("top_name") {
            None | Some(Value::Null) => self.document_name.as_deref().unwrap_or("top").to_owned(),
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`top_name` must be a string".into()))?
                .to_owned(),
        };
        let hierarchical = parse_bool_param(params, "hierarchical", true)?;
        let split_files = parse_bool_param(params, "split_files", false)?;
        let strict_scripts = parse_bool_param(params, "strict_scripts", false)?;
        let lvs_ignore = parse_bool_param(params, "lvs_ignore", false)?;

        self.ensure_all_sheet_symbols_loaded();
        let hier_path = self.hier_path();
        let sch = self.document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let resolver = SessionResolver {
            project: &self.library,
            external: &self.external_symbols,
            builtins: &builtin_fundamentals().memory,
        };
        let vfs = default_session_vfs();
        let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_ref());
        let mut evaluator = self.script_runtime.evaluator(&vfs, &mut host);

        let opts = VhdlOptions {
            top_name: top_name.clone(),
            hierarchical,
            split_files,
            strict_scripts,
            lvs_ignore,
        };
        let result = generate_vhdl_with_evaluator(sch, &resolver, &opts, Some(&mut evaluator))?;
        Ok(json!({
            "format": "vhdl",
            "top_name": top_name,
            "vhdl": result.text,
            "entities": result.entities,
            "files": result.files,
            "diagnostics": result.diagnostics,
        }))
    }

    pub(crate) fn cmd_view_render(&mut self, params: &Value) -> Result<Value, EngineError> {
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
        let vfs = default_session_vfs();
        let scene = self.build_scene_with_vfs(
            &palette,
            &SceneOptions {
                show_hidden_text,
                show_pins,
            },
            &vfs,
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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn executes_netlist_verilog_command_in_1995_2001_bitblast_and_split_modes()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/ipin.sym",
                "text": "v {xschem version=3.4.8}\nK {type=ipin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/opin.sym",
                "text": "v {xschem version=3.4.8}\nK {type=opin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "logic/inv.sym",
                "text": "v {xschem version=3.4.8}\nK {type=subcircuit verilog_stop=true template=\"name=x1 del=50\"}\nB 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in}\nB 5 17.5 -2.5 22.5 2.5 {name=Y dir=out}\n"
            }),
        )?;
        s.execute(
            "lib.register_schematic",
            &json!({
                "name": "logic/inv.sch",
                "text": "v {xschem version=3.4.8}\nV {assign #del Y = ~A;}\n"
            }),
        )?;
        s.execute(
            "doc.load",
            &json!({
                "name": "top_v.sch",
                "text": "v {xschem version=3.4.8}\n\
                    C {devices/ipin.sym} -20 0 0 0 {name=p1 lab=IN[1:0]}\n\
                    C {devices/opin.sym} 20 0 0 0 {name=p2 lab=OUT[1:0]}\n\
                    C {logic/inv.sym} 0 0 0 0 {name=U[1:0] del=100}\n"
            }),
        )?;

        let v95 = s.execute(
            "netlist.verilog",
            &json!({ "verilog_2001": false, "split_files": true }),
        )?;
        let text = v95
            .get("verilog")
            .and_then(Value::as_str)
            .ok_or("missing verilog text")?;
        assert!(text.contains("module top_v ("));
        assert!(text.contains("U_1 ("));
        assert_eq!(v95.get("modules"), Some(&json!(["top_v", "inv"])));
        let files = v95
            .get("files")
            .and_then(Value::as_object)
            .ok_or("missing files map")?;
        assert!(files.contains_key("top_v.v"));
        assert!(files.contains_key("inv.v"));

        let v2001 = s.execute("netlist.verilog", &json!({ "bitblast": true }))?;
        let text2001 = v2001
            .get("verilog")
            .and_then(Value::as_str)
            .ok_or("missing verilog 2001 text")?;
        assert!(text2001.contains("output wire [1:0] OUT,"));
        assert!(text2001.contains("input wire [1:0] IN"));
        Ok(())
    }

    #[test]
    fn executes_netlist_vhdl_command_with_split_files() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/ipin.sym",
                "text": "v {xschem version=3.4.8}\nK {type=ipin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=out}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "devices/opin.sym",
                "text": "v {xschem version=3.4.8}\nK {type=opin template=\"name=p1 lab=xxx\"}\nB 5 -1.25 -1.25 1.25 1.25 {name=p dir=in}\n"
            }),
        )?;
        s.execute(
            "lib.register_symbol",
            &json!({
                "name": "logic/inv.sym",
                "text": "v {xschem version=3.4.8}\nK {type=subcircuit vhdl_stop=true template=\"name=x1 del=50\"}\nB 5 -22.5 -2.5 -17.5 2.5 {name=A dir=in}\nB 5 17.5 -2.5 22.5 2.5 {name=Y dir=out}\n"
            }),
        )?;
        s.execute(
            "lib.register_schematic",
            &json!({
                "name": "logic/inv.sch",
                "text": "v {xschem version=3.4.8}\nG {Y <= not A;}\n"
            }),
        )?;
        s.execute(
            "doc.load",
            &json!({
                "name": "top_vhdl.sch",
                "text": "v {xschem version=3.4.8}\n\
                    C {devices/ipin.sym} -20 0 0 0 {name=p1 lab=IN[1:0]}\n\
                    C {devices/opin.sym} 20 0 0 0 {name=p2 lab=OUT[1:0]}\n\
                    C {logic/inv.sym} 0 0 0 0 {name=U1 del=100}\n"
            }),
        )?;

        let res = s.execute("netlist.vhdl", &json!({ "split_files": true }))?;
        let text = res
            .get("vhdl")
            .and_then(Value::as_str)
            .ok_or("missing vhdl text")?;
        assert!(text.contains("entity top_vhdl is"));
        assert!(text.contains("OUT : out std_logic_vector (1 downto 0) ;"));
        assert!(text.contains("U1 : inv"));
        assert_eq!(res.get("entities"), Some(&json!(["top_vhdl", "inv"])));
        let files = res
            .get("files")
            .and_then(Value::as_object)
            .ok_or("missing files map")?;
        assert!(files.contains_key("top_vhdl.vhdl"));
        assert!(files.contains_key("inv.vhdl"));
        Ok(())
    }
}
