// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only connectivity, SPICE netlist, and rendering query commands
//! (`net.*`, `netlist.*`, `view.render`).

use lunarschem_netlist::{
    SpiceOptions, VerilogOptions, VhdlOptions, extract_connectivity, generate_spice_with_evaluator,
    generate_verilog_with_evaluator, generate_vhdl_with_evaluator,
};
use lunarschem_render::{
    LayerPalette, PalettePreset, RenderOptions, Scene2d, SceneOptions, render_png, render_svg,
};
use serde_json::{Value, json};

use crate::library::{NotingResolver, SessionResolver, builtin_fundamentals};
use crate::project::SessionScriptHost;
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
        let vfs = lunarschem_script::MemoryVfs {
            env: self.script_runtime.config.pdk.vars.clone(),
            ..Default::default()
        };
        self.build_scene_with_vfs(palette, options, &vfs)
    }

    fn build_scene_with_vfs(
        &mut self,
        palette: &LayerPalette,
        options: &SceneOptions,
        vfs: &dyn lunarschem_script::ScriptVfs,
    ) -> Scene2d {
        self.ensure_all_sheet_symbols_loaded();
        let hier_path = self.hier_path();
        let resolver = lunarschem_core::DisplayResolver {
            inner: SessionResolver {
                project: &self.library,
                external: &self.external_symbols,
                builtins: &builtin_fundamentals().memory,
            },
            compact: self.compact_helpers(),
        };
        let mut host = SessionScriptHost::new(hier_path.clone(), self.sim_dataset.as_deref());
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

    /// `netlist.spice`: the netlist as another program reads it, with a model line for every Verilog
    /// and VHDL block. A run does that later, once cells may have been taken from their layouts.
    pub(crate) fn cmd_netlist_spice_for_export(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let mut out = self.cmd_netlist_spice(params)?;
        if let Some(text) = out["spice"].as_str() {
            let separate = lunarschem_netlist::separate_cosim_blocks(text)
                .map_err(EngineError::InvalidParams)?;
            out["spice"] = json!(separate);
        }
        Ok(out)
    }

    pub(crate) fn cmd_netlist_spice(&mut self, params: &Value) -> Result<Value, EngineError> {
        // The sheet shown, or the top sheet although one below it is shown.
        let whole = parse_bool_param(params, "whole_document", false)?;
        let own_name = if whole {
            self.top_document_name()
        } else {
            self.document_name.as_deref()
        };
        let top_name = match params.get("top_name") {
            None | Some(Value::Null) => own_name.unwrap_or("top").to_owned(),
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
        let hdl_cells = parse_bool_param(params, "hdl_cells", false)?;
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
        let open_sheets = whole.then(|| self.library_with_open_sheets()).flatten();
        let top_sheet = open_sheets.as_ref().map(|_| self.top_document().clone());
        let hier_path = if whole {
            String::new()
        } else {
            self.hier_path()
        };
        let document = top_sheet.as_ref().unwrap_or(&self.document);
        let sch = document.as_schematic().ok_or_else(|| {
            EngineError::InvalidParams("active document is not a schematic".into())
        })?;
        let resolver = NotingResolver::new(SessionResolver {
            project: open_sheets.as_ref().unwrap_or(&self.library),
            external: &self.external_symbols,
            builtins: &builtin_fundamentals().memory,
        });
        let prev_simulator = self.script_runtime.spice_simulator();
        if let Some(sim) = simulator_override.as_deref() {
            self.script_runtime.set_spice_simulator(Some(sim));
        }
        let vfs = self.sheet_vfs();
        let bus_replacement_char = self.project_config().netlist.bus_replacement_char.clone();
        let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_deref());
        let opts = SpiceOptions {
            top_name: top_name.clone(),
            top_is_subckt,
            uppercase_subckt,
            spiceprefix,
            hierarchical,
            strict_scripts,
            lvs_netlist,
            lvs_ignore,
            hdl_cells,
            logic_families: self.logic_families(),
            connect_rules: self.connect_rules(),
            bus_replacement_char,
            simulator: self.script_runtime.active_spice_simulator(&vfs),
        };
        let result = {
            let mut evaluator = self.script_runtime.evaluator(&vfs, &mut host);
            generate_spice_with_evaluator(sch, &resolver, &opts, Some(&mut evaluator))
        };
        if simulator_override.is_some() {
            self.script_runtime
                .set_spice_simulator(prev_simulator.as_deref());
        }
        let mut result = result?;
        result.diagnostics.extend(resolver.into_notes());
        Ok(json!({
            "format": "spice",
            "top_name": top_name,
            "spice": result.text,
            "subcircuits": result.subcircuits,
            "globals": result.globals,
            "diagnostics": result.diagnostics,
            "hdl_cells": result.hdl_cells,
            "cosim": (!result.cosim.is_empty()).then_some(&result.cosim),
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
        let vfs = self.sheet_vfs();
        let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_deref());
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
        let vfs = self.sheet_vfs();
        let mut host = SessionScriptHost::new(hier_path, self.sim_dataset.as_deref());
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

    /// `view.compact_helpers`: show helper blocks as compact badges or in full (ADR 0033). A
    /// view setting, so neither the document nor the undo history changes.
    pub(crate) fn cmd_view_compact_helpers(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let enabled = params
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| EngineError::InvalidParams("`enabled` must be a boolean".into()))?;
        let changed = self.compact_helpers() != enabled;
        self.compact_helpers = Some(enabled);
        if changed {
            self.bump_revision();
        }
        Ok(json!({ "enabled": enabled }))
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
        let show_param_labels = parse_bool_param(params, "show_param_labels", true)?;
        let text_scale_percent = parse_u32_param(params, "text_scale_percent", 100)?;
        let text_scale_percent = u16::try_from(text_scale_percent)
            .ok()
            .filter(|p| lunarschem_render::TEXT_SCALE_PERCENT_RANGE.contains(p))
            .ok_or_else(|| {
                EngineError::InvalidParams("`text_scale_percent` must be between 50 and 300".into())
            })?;

        let palette = LayerPalette::from_preset(preset);
        let vfs = self.sheet_vfs();
        let scene = self.build_scene_with_vfs(
            &palette,
            &SceneOptions {
                show_hidden_text,
                show_pins,
                show_param_labels,
                text_scale_percent,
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
mod tests;
