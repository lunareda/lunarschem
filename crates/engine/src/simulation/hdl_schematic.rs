// SPDX-License-Identifier: GPL-3.0-or-later
//! Digital blocks on a schematic: `hdl.symbol.generate` makes a symbol from a module or
//! entity header, and a run with `schematic: true` compiles the active schematic's
//! structural netlist together with the sources of the blocks placed on it.

use lunarschem_hdl::{HdlFile, HdlLanguage, Simulator, generate_hdl_lsym, hdl_symbol_file_name};
use serde_json::{Value, json};
use std::collections::BTreeSet;

use super::hdl::Sources;
use crate::{EngineError, Session, parse_bool_param};

/// Folder the schematic's netlist is staged under in a run.
pub(crate) const NETLIST_DIR: &str = "lunarschem_netlist";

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

fn is_vhdl(path: &str) -> bool {
    HdlLanguage::from_path(path) == Some(HdlLanguage::Vhdl)
}

/// The identifiers in HDL text, lower-cased, with comments left out.
fn identifiers(text: &str, vhdl: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut chars = text.chars().peekable();
    let flush = |word: &mut String, out: &mut Vec<String>| {
        if !word.is_empty() {
            out.push(std::mem::take(word).to_ascii_lowercase());
        }
    };
    while let Some(c) = chars.next() {
        let line_comment = if vhdl {
            c == '-' && chars.peek() == Some(&'-')
        } else {
            c == '/' && chars.peek() == Some(&'/')
        };
        if line_comment {
            flush(&mut word, &mut out);
            for c in chars.by_ref() {
                if c == '\n' {
                    break;
                }
            }
        } else if !vhdl && c == '/' && chars.peek() == Some(&'*') {
            flush(&mut word, &mut out);
            chars.next();
            let mut star = false;
            for c in chars.by_ref() {
                if star && c == '/' {
                    break;
                }
                star = c == '*';
            }
        } else if c.is_ascii_alphanumeric() || c == '_' || (!vhdl && c == '$') {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// The modules, primitives (Verilog) or entities (VHDL) a file defines, lower-cased.
fn defined_names(text: &str, vhdl: bool) -> BTreeSet<String> {
    let words = identifiers(text, vhdl);
    let mut names = BTreeSet::new();
    for (i, word) in words.iter().enumerate() {
        let Some(name) = words.get(i + 1) else {
            break;
        };
        let defines = if vhdl {
            word == "entity" && words.get(i + 2).is_some_and(|w| w == "is")
        } else {
            matches!(word.as_str(), "module" | "macromodule" | "primitive")
        };
        if defines {
            names.insert(name.clone());
        }
    }
    names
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
                let sym = lunarschem_core::resolve_instance_symbol(inst, &resolver)?;
                let module = sym.props.get("hdl_module")?.trim().to_owned();
                let language = match sym.props.get("hdl_language").map(str::trim) {
                    Some("vhdl") => HdlLanguage::Vhdl,
                    Some("systemverilog") => HdlLanguage::SystemVerilog,
                    _ => HdlLanguage::Verilog,
                };
                let sources = sym
                    .props
                    .get("hdl_sources")
                    .map(lunarschem_core::file_list)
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

    /// Whether the active schematic can be compiled as Verilog or VHDL: it has blocks, and no part
    /// that only SPICE knows, such as a source. Then it is a mixed circuit, for an analog run.
    #[must_use]
    pub fn schematic_is_digital(&self) -> bool {
        let Some(sch) = self.document.as_schematic() else {
            return false;
        };
        let resolver = self.resolver();
        let digital = |sym: &lunarschem_core::Symbol| {
            ["hdl_module", "verilog_format", "vhdl_format"]
                .iter()
                .any(|key| sym.props.get(key).is_some())
                || matches!(
                    sym.props.get("type").map(str::trim),
                    Some("subcircuit" | "primitive")
                )
        };
        !self.schematic_hdl_blocks().is_empty()
            && sch
                .instances
                .iter()
                .filter_map(|inst| lunarschem_core::resolve_instance_symbol(inst, &resolver))
                .all(|sym| {
                    lunarschem_netlist::SymbolRole::classify(sym)
                        != lunarschem_netlist::SymbolRole::Device
                        || digital(sym)
                })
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

    /// Read block sources that were not passed in `files`, from the project folder, or else from
    /// the schematic's own (`working_dir`).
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
            .or_else(|| self.digital_folder())
            .or_else(|| {
                params
                    .get("working_dir")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            })
            .filter(|dir| !dir.is_empty());
        let Some(dir) = dir else {
            return Err(invalid(format!(
                "open {} in the Digital Sources panel, or open the project it belongs to",
                paths.join(", ")
            )));
        };
        let found = lunarschem_hdl::native::collect_project_files(
            std::path::Path::new(&dir),
            paths,
            &[],
            &[],
        )?;
        if let Some(gone) = paths
            .iter()
            .find(|p| !found.files.iter().any(|f| &&f.path == p))
        {
            return Err(invalid(format!(
                "{gone} is not in the folder {dir}; open it in the Digital Sources panel"
            )));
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
            "open {} in the Digital Sources panel first",
            paths.join(", ")
        )))
    }

    /// The project's folder: the folder of the first loaded workspace file
    /// (`lunarschem.toml` or `.yaml`; a parent workspace's comes first), else the
    /// outermost folder of an open workspace that has no file. Loaded paths come first so
    /// the folder is spelled as the user's files are, not as a resolved link.
    #[must_use]
    pub fn project_folder(&self) -> Option<String> {
        self.project_loaded_sources()
            .iter()
            .find(|p| {
                lunarschem_script::SHARED_FILE_NAMES
                    .iter()
                    .any(|name| p.ends_with(name))
            })
            .and_then(|p| {
                let p = p.replace('\\', "/");
                p.rsplit_once('/').map(|(dir, _)| dir.to_owned())
            })
            .or_else(|| self.workspace_folders().pop())
    }

    /// The folder that `[digital]` paths, the sources of blocks and `layout` start from: that of
    /// the nearest workspace whose own files list sources, else the open workspace's. In a
    /// workspace inside another one this is not [`Self::project_folder`].
    #[must_use]
    pub fn digital_folder(&self) -> Option<String> {
        std::iter::successors(self.workspace(), |ws| ws.parent.as_deref())
            .find(|ws| {
                [&ws.shared, &ws.local]
                    .iter()
                    .any(|config| !config.digital.sources.is_empty())
            })
            .or_else(|| self.workspace())
            .map(|ws| ws.root.replace('\\', "/"))
            .filter(|root| !root.is_empty())
            .or_else(|| self.project_folder())
    }

    /// The files a block's symbol names: the module's own file first, then each other source
    /// that defines a module, primitive or entity it uses, and so on down. A gate-level netlist
    /// needs the standard cell models and their primitives beside it; files it does not use,
    /// such as a testbench, stay out.
    fn block_sources(&self, params: &Value, own: &str) -> Result<Vec<String>, EngineError> {
        let sources = self.hdl_sources(params)?;
        let defined: Vec<(&String, BTreeSet<String>)> = sources
            .sources
            .iter()
            .filter(|p| p.as_str() != own)
            .filter_map(|p| Some((p, defined_names(sources.text(p)?, is_vhdl(p)))))
            .collect();
        let mut out = vec![own.to_owned()];
        let mut next = 0;
        while let Some(path) = out.get(next).cloned() {
            next += 1;
            let Some(text) = sources.text(&path) else {
                continue;
            };
            let used: BTreeSet<String> = identifiers(text, is_vhdl(&path)).into_iter().collect();
            for (other, names) in &defined {
                if !out.contains(other) && names.iter().any(|n| used.contains(n)) {
                    out.push((*other).clone());
                }
            }
        }
        Ok(out)
    }

    /// `hdl.symbol.generate`: a symbol for a module or entity, registered in the
    /// project's library unless `register` is false.
    pub(crate) fn cmd_hdl_symbol_generate(&mut self, params: &Value) -> Result<Value, EngineError> {
        let inspected = self.execute_hdl("hdl.inspect", params)?;
        let path = inspected["path"].as_str().unwrap_or("").to_owned();
        let module: lunarschem_hdl::HdlModule = serde_json::from_value(inspected["module"].clone())
            .map_err(|e| invalid(format!("cannot read the module: {e}")))?;
        let sources = self.block_sources(params, &path)?;
        let files: Vec<&str> = sources.iter().map(|path| path.as_ref()).collect();
        let lsym = generate_hdl_lsym(&module, &files, &self.supply_pins(&module))?;
        let file_name = hdl_symbol_file_name(&module.name);
        let symbol = lunarschem_format::parse_symbol(&lsym)?;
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
            "sources": sources,
            "line": module.line,
            "file_name": file_name,
            "lsym": lsym,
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
        assert_eq!(module_ident("adder.lsch"), "adder");
        assert_eq!(module_ident("dir/my-top.sch"), "my_top");
        assert_eq!(module_ident("2stage.sch"), "sch_2stage");
        assert_eq!(module_ident(""), "sch_");
    }
}
