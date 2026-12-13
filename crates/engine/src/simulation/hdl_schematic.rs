// SPDX-License-Identifier: GPL-3.0-or-later
//! Digital blocks on a schematic: `hdl.symbol.generate` makes a symbol from a module or
//! entity header, and a run with `schematic: true` compiles the active schematic's
//! structural netlist together with the sources of the blocks placed on it.

use ferroschem_core::SymbolResolver;
use ferroschem_hdl::{HdlFile, HdlLanguage, Simulator, generate_hdl_fsym, hdl_symbol_file_name};
use serde_json::{Value, json};

use super::hdl::Sources;
use crate::{EngineError, Session, parse_bool_param};

/// Folder the schematic's netlist is staged under in a run.
pub(crate) const NETLIST_DIR: &str = "ferroschem_netlist";

fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::InvalidParams(message.into())
}

/// A block placed on the schematic whose symbol names its HDL code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HdlBlock {
    pub instance: String,
    pub module: String,
    pub language: HdlLanguage,
    /// Project-relative source files, in order.
    pub sources: Vec<String>,
    /// The line the module starts on, when the symbol records it.
    pub line: Option<u32>,
}

/// A Verilog and VHDL identifier from a document name: letters, digits and `_`,
/// never starting with a digit.
fn module_ident(name: &str) -> String {
    let stem = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = stem.split('.').next().unwrap_or(stem);
    let mut ident: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if ident.is_empty() || ident.starts_with(|c: char| c.is_ascii_digit()) {
        ident.insert_str(0, "sch_");
    }
    ident
}

impl Session {
    /// The HDL blocks placed on the active schematic, in instance order.
    #[must_use]
    pub fn schematic_hdl_blocks(&self) -> Vec<HdlBlock> {
        let Some(sch) = self.document.as_schematic() else {
            return Vec::new();
        };
        let resolver = self.resolver();
        sch.instances
            .iter()
            .filter_map(|inst| {
                let sym = resolver.resolve_symbol(&inst.symbol)?;
                let module = sym.props.get("hdl_module")?.trim().to_owned();
                let language = match sym.props.get("hdl_language").map(str::trim) {
                    Some("vhdl") => HdlLanguage::Vhdl,
                    Some("systemverilog") => HdlLanguage::SystemVerilog,
                    _ => HdlLanguage::Verilog,
                };
                let sources = sym
                    .props
                    .get("hdl_sources")
                    .map(|s| s.split_whitespace().map(ToOwned::to_owned).collect())
                    .unwrap_or_default();
                let line = sym
                    .props
                    .get("hdl_line")
                    .and_then(|l| l.trim().parse().ok());
                Some(HdlBlock {
                    instance: inst.instance_name().unwrap_or_default().to_owned(),
                    module,
                    language,
                    sources,
                    line,
                })
            })
            .collect()
    }

    /// The module name the active schematic's netlist gets.
    #[must_use]
    pub fn schematic_module_name(&self) -> String {
        module_ident(self.document_name.as_deref().unwrap_or("top"))
    }

    /// With `schematic: true`, stage the active schematic's netlist and its blocks' sources.
    pub(crate) fn add_schematic_sources(
        &mut self,
        params: &Value,
        sources: &mut Sources,
    ) -> Result<(), EngineError> {
        if !parse_bool_param(params, "schematic", false)? {
            return Ok(());
        }
        if self.document.as_schematic().is_none() {
            return Err(invalid("`schematic` needs a schematic open"));
        }
        self.ensure_all_sheet_symbols_loaded();
        let blocks = self.schematic_hdl_blocks();
        let ghdl = params.get("simulator").and_then(Value::as_str) == Some(Simulator::Ghdl.id());
        let vhdl = blocks.iter().any(|b| b.language == HdlLanguage::Vhdl);
        if vhdl && blocks.iter().any(|b| b.language.is_verilog()) {
            return Err(invalid(
                "the schematic has Verilog and VHDL blocks; a digital run takes one language",
            ));
        }
        let name = self.schematic_module_name();
        let (path, text) = if vhdl || ghdl {
            let out = self.cmd_netlist_vhdl(&json!({ "top_name": name }))?;
            let body = out["vhdl"].as_str().unwrap_or("");
            // The netlist's signals are `std_logic`; a schematic that names no
            // libraries of its own gets the standard one.
            let text = if body.to_ascii_lowercase().contains("library ieee") {
                body.to_owned()
            } else {
                format!("library ieee;\nuse ieee.std_logic_1164.all;\n\n{body}")
            };
            (format!("{NETLIST_DIR}/{name}.vhd"), text)
        } else {
            let out = self.cmd_netlist_verilog(&json!({ "top_name": name }))?;
            (
                format!("{NETLIST_DIR}/{name}.v"),
                out["verilog"].as_str().unwrap_or("").to_owned(),
            )
        };

        let mut missing: Vec<String> = Vec::new();
        for block in &blocks {
            for source in &block.sources {
                if !sources.files.iter().any(|f| &f.path == source) && !missing.contains(source) {
                    missing.push(source.clone());
                }
            }
        }
        if !missing.is_empty() {
            let found = self.read_block_sources(params, &missing)?;
            sources.files.extend(found);
        }
        for block in &blocks {
            for source in &block.sources {
                if !sources.sources.contains(source) {
                    sources.sources.push(source.clone());
                }
            }
        }
        sources.files.retain(|f| f.path != path);
        sources.files.push(HdlFile {
            path: path.clone(),
            text,
        });
        sources.sources.retain(|p| p != &path);
        sources.sources.push(path);
        Ok(())
    }

    /// Read block sources that were not passed in `files`, from the project folder.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn read_block_sources(
        &self,
        params: &Value,
        paths: &[String],
    ) -> Result<Vec<HdlFile>, EngineError> {
        let dir = params
            .get("project_dir")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| self.project_folder());
        let Some(dir) = dir else {
            return Err(invalid(format!(
                "open {} in the Digital tab, or open the project it belongs to",
                paths.join(", ")
            )));
        };
        let found = ferroschem_hdl::native::collect_project_files(
            std::path::Path::new(&dir),
            paths,
            &[],
            &[],
        )?;
        if let Some(gone) = paths
            .iter()
            .find(|p| !found.files.iter().any(|f| &&f.path == p))
        {
            return Err(invalid(format!("{gone} is not in the project folder")));
        }
        Ok(found.files)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn read_block_sources(
        &self,
        _params: &Value,
        paths: &[String],
    ) -> Result<Vec<HdlFile>, EngineError> {
        Err(invalid(format!(
            "open {} in the Digital tab first",
            paths.join(", ")
        )))
    }

    /// The folder of the loaded `ferroschem.toml`, if any.
    #[must_use]
    pub fn project_folder(&self) -> Option<String> {
        self.project_loaded_sources()
            .iter()
            .find(|p| p.ends_with("ferroschem.toml"))
            .and_then(|p| {
                let p = p.replace('\\', "/");
                p.rsplit_once('/').map(|(dir, _)| dir.to_owned())
            })
    }

    /// `hdl.symbol.generate`: a symbol for a module or entity, registered in the
    /// project's library unless `register` is false.
    pub(crate) fn cmd_hdl_symbol_generate(&mut self, params: &Value) -> Result<Value, EngineError> {
        let inspected = self.execute_hdl("hdl.inspect", params)?;
        let path = inspected["path"].as_str().unwrap_or("").to_owned();
        let module: ferroschem_hdl::HdlModule = serde_json::from_value(inspected["module"].clone())
            .map_err(|e| invalid(format!("cannot read the module: {e}")))?;
        let fsym = generate_hdl_fsym(&module, &path)?;
        let file_name = hdl_symbol_file_name(&module.name);
        let symbol = ferroschem_format::parse_symbol(&fsym)?;
        let pins: Vec<Value> = symbol
            .pins
            .iter()
            .map(|p| {
                json!({
                    "name": p.name,
                    "dir": format!("{:?}", p.dir).to_lowercase(),
                    "at": [p.pos.x, p.pos.y],
                })
            })
            .collect();
        let register = parse_bool_param(params, "register", true)?;
        if register {
            self.library.insert_symbol(&file_name, symbol);
            self.bump_revision();
        }
        Ok(json!({
            "module": module.name,
            "path": path,
            "line": module.line,
            "file_name": file_name,
            "fsym": fsym,
            "pins": pins,
            "registered": register,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::module_ident;

    #[test]
    fn schematic_names_become_identifiers() {
        assert_eq!(module_ident("adder.fsch"), "adder");
        assert_eq!(module_ident("dir/my-top.sch"), "my_top");
        assert_eq!(module_ident("2stage.sch"), "sch_2stage");
        assert_eq!(module_ident(""), "sch_");
    }
}
