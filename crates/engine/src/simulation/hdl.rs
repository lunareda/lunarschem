// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL commands (`hdl.*`): list and inspect a project's modules, check its
//! sources with a simulator, and run a testbench whose waveform loads as `wave.load` does.
//!
//! Sources come either as `files` (path and text, as the browser keeps them) or, outside a
//! browser, from a `project_dir` read through the `[digital]` patterns of `lunarschem.toml`.
//! The simulators are separate programs the host attaches with
//! [`Session::set_hdl_backends`]; LunarSchem never fetches or bundles them (ADR 0024).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use lunarschem_hdl::{
    DumpFormat, HdlError, HdlFile, HdlLanguage, HdlModule, HdlRequest, HdlSyntax, MAX_RUN_BYTES,
    MAX_RUN_FILES, MAX_TIMEOUT_MS, Simulator, SymbolKind, VerilogReadOptions, check_relative_path,
    glob_match, has_cocotb_test, is_python, outline, read_hdl_modules,
};
use serde_json::{Value, json};

use super::hdl_design::only_top;
use crate::registry::CommandMeta;
use crate::{EngineError, Session, parse_bool_param};

/// The latest end time `end_time` takes, in seconds: an hour of simulated time.
const MAX_END_TIME_S: f64 = 3600.0;

pub(super) fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::InvalidParams(message.into())
}

/// The parameters that say where the sources are, shared by every `hdl.*` command but status.
fn source_properties() -> serde_json::Map<String, Value> {
    let Value::Object(map) = json!({
        "files": {
            "type": "array",
            "description": "The project's files as project-relative path and text, in place of project_dir",
            "items": {
                "type": "object",
                "properties": { "path": { "type": "string" }, "text": { "type": "string" } },
                "required": ["path", "text"]
            }
        },
        "project_dir": { "type": "string", "description": "The project folder to read sources from (not in a browser)" },
        "sources": { "type": "array", "items": { "type": "string" }, "description": "Source patterns such as rtl/*.v, in compile order; [digital] sources by default" },
        "include_dirs": { "type": "array", "items": { "type": "string" }, "description": "Project-relative include folders; [digital] include_dirs by default" },
        "data": { "type": "array", "items": { "type": "string" }, "description": "Patterns of other files a testbench reads, such as data/*.hex" },
        "defines": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Macros or generics added to [digital] defines" }
    }) else {
        return serde_json::Map::new();
    };
    map
}

pub(super) fn schema(extra: Value) -> Value {
    let mut properties = source_properties();
    if let Value::Object(extra) = extra {
        properties.extend(extra);
    }
    json!({ "type": "object", "properties": properties })
}

/// The options of a lint or a run.
fn run_properties() -> Value {
    json!({
        "simulator": { "type": "string", "enum": ["icarus", "verilator", "ghdl"], "description": "VHDL sources always use ghdl; [digital] simulator, else icarus" },
        "top": { "type": "string", "description": "The top module or entity, or a Python file with cocotb tests; [digital] default_testbench, else the only testbench found" },
        "standard": { "type": "string", "enum": ["2001", "2005", "2012"] },
        "vhdl_standard": { "type": "string", "enum": ["93", "02", "08"] },
        "dump": { "type": "string", "enum": ["fst", "vcd"] },
        "end_time": { "type": "number", "description": "Stop the simulation at this time, in seconds" },
        "timeout_s": { "type": "number", "description": "Stop the simulator after this many seconds" },
        "max_dump_bytes": { "type": "integer", "minimum": 1, "description": "Stop the run when the waveform grows past this size" },
        "trusted": { "type": "boolean", "description": "Allow code that runs commands or reaches outside the run folder" },
        "append": { "type": "boolean", "description": "Add the waveform to the results already loaded" },
        "schematic": { "type": "boolean", "description": "Also compile the open schematic's netlist and the sources of the digital blocks placed on it" }
    })
}

/// The options of a run, with the testbenches in place of one top.
fn test_properties() -> Value {
    let mut properties = run_properties();
    if let Some(map) = properties.as_object_mut() {
        for key in ["top", "append", "schematic"] {
            map.remove(key);
        }
    }
    properties["tests"] = json!({ "type": "array", "items": { "type": "string" }, "description": "Testbench modules and Python test files; every one found by default" });
    properties
}

pub(crate) fn catalog() -> Vec<CommandMeta> {
    let meta = |id, label, params_schema| CommandMeta {
        id,
        label,
        category: "hdl",
        mutates_document: false,
        params_schema,
    };
    let mut list = vec![
        meta(
            "hdl.sources.list",
            "List Verilog and VHDL Sources",
            schema(json!({})),
        ),
        meta(
            "hdl.inspect",
            "Show a Module's Ports and Parameters",
            schema(
                json!({ "module": { "type": "string", "description": "Module or entity name" } }),
            ),
        ),
        meta(
            "hdl.outline",
            "List What Sources Declare",
            schema(json!({})),
        ),
        meta(
            "hdl.definition",
            "Find Where a Name Is Declared",
            schema(super::hdl_names::place_properties()),
        ),
        meta(
            "hdl.rename",
            "Rename a Name in the Sources",
            schema(super::hdl_names::rename_properties()),
        ),
        meta(
            "hdl.format",
            "Format a Verilog Source",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The file's name, which says its language" },
                    "text": { "type": "string" }
                },
                "required": ["path", "text"]
            }),
        ),
        meta(
            "hdl.layout.run",
            "Make a Layout from Verilog",
            schema(super::hdl_layout::run_properties()),
        ),
        meta(
            "hdl.layout.status",
            "Show How Layouts Can Be Made Here",
            json!({ "type": "object", "properties": { "pdk_root": { "type": "string" } } }),
        ),
        meta(
            "hdl.layout.report",
            "Show the Results of the Last Layout Run",
            json!({
                "type": "object",
                "properties": { "out_dir": { "type": "string", "description": "The folder with the layout and its layout.json" } },
                "required": ["out_dir"]
            }),
        ),
        meta("hdl.lint", "Check HDL Sources", schema(run_properties())),
        meta(
            "hdl.sim.prepare",
            "Prepare a Digital Simulation",
            schema(run_properties()),
        ),
        meta(
            "hdl.sim.run",
            "Run a Digital Simulation",
            schema(run_properties()),
        ),
        meta(
            "hdl.test.run",
            "Run Every Testbench",
            schema(test_properties()),
        ),
        meta(
            "hdl.symbol.generate",
            "Make a Symbol from a Module",
            schema(json!({
                "module": { "type": "string", "description": "Module or entity name" },
                "register": { "type": "boolean", "description": "Add the symbol to the project's library (default true)" }
            })),
        ),
        meta(
            "hdl.schematic.make",
            "Draw a Schematic from a Verilog Module",
            schema(json!({
                "module": { "type": "string", "description": "The module to draw; the top one by default" }
            })),
        ),
        meta(
            "hdl.sim.status",
            "Show Digital Simulators",
            json!({ "type": "object", "properties": {} }),
        ),
    ];
    list.extend(super::hdl_links::metas(meta));
    list.extend(super::hdl_sources::metas(meta));
    list
}

/// The files of a project and which of them are compiled, in order.
pub(crate) struct Sources {
    pub files: Vec<HdlFile>,
    pub sources: Vec<String>,
    pub include_dirs: Vec<String>,
}

impl Sources {
    pub(crate) fn text(&self, path: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|f| f.path == path)
            .map(|f| f.text.as_str())
    }

    /// The modules that each module makes instances of, by name.
    pub(crate) fn uses(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut uses: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for path in &self.sources {
            let text = self.text(path).unwrap_or_default();
            for symbol in outline(HdlSyntax::for_path(path), text).symbols {
                if let (SymbolKind::Instance, Some(of)) = (symbol.kind, symbol.of) {
                    uses.entry(symbol.scope).or_default().insert(of);
                }
            }
        }
        uses
    }

    /// Every module in the sources, with the file it is in; a file the reader cannot follow
    /// gives its error in place of modules.
    pub(crate) fn modules(
        &self,
        defines: &BTreeMap<String, String>,
    ) -> Vec<(String, Result<Vec<HdlModule>, HdlError>)> {
        let defines: HashMap<String, String> = defines
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        self.sources
            .iter()
            .map(|path| {
                let Some(text) = self.text(path) else {
                    return (
                        path.clone(),
                        Err(HdlError::Invalid(format!("{path} is not staged"))),
                    );
                };
                let own_dir = path.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned();
                let resolve = |name: &str| -> Option<String> {
                    std::iter::once(own_dir.as_str())
                        .chain(self.include_dirs.iter().map(String::as_str))
                        .map(|dir| {
                            let dir = dir.trim_end_matches('/');
                            if dir.is_empty() || dir == "." {
                                name.to_owned()
                            } else {
                                format!("{dir}/{name}")
                            }
                        })
                        .find_map(|candidate| self.text(&candidate).map(ToOwned::to_owned))
                };
                let options = VerilogReadOptions {
                    defines: defines.clone(),
                    include: Some(&resolve),
                    language: None,
                };
                (path.clone(), read_hdl_modules(path, text, &options))
            })
            .collect()
    }
}

pub(super) fn string_list(params: &Value, key: &str) -> Result<Option<Vec<String>>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) if items.len() <= MAX_RUN_FILES => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(ToOwned::to_owned)
                    .ok_or_else(|| invalid(format!("`{key}` must list strings")))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(_) => Err(invalid(format!(
            "`{key}` must be an array of at most {MAX_RUN_FILES} strings"
        ))),
    }
}

pub(super) fn optional_string(params: &Value, key: &str) -> Result<Option<String>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| invalid(format!("`{key}` must be a non-empty string"))),
    }
}

/// `files` from the parameters, checked against the run caps.
pub(crate) fn files_param(items: &[Value]) -> Result<Vec<HdlFile>, EngineError> {
    if items.len() > MAX_RUN_FILES {
        return Err(invalid(format!("more than {MAX_RUN_FILES} files")));
    }
    let mut total = 0_usize;
    items
        .iter()
        .map(|item| {
            let path = item.get("path").and_then(Value::as_str);
            let text = item.get("text").and_then(Value::as_str);
            let (Some(path), Some(text)) = (path, text) else {
                return Err(invalid("each of `files` needs a string `path` and `text`"));
            };
            check_relative_path(path)?;
            total = total.saturating_add(text.len());
            if total > MAX_RUN_BYTES {
                return Err(invalid(format!("the files pass {MAX_RUN_BYTES} bytes")));
            }
            Ok(HdlFile {
                path: path.to_owned(),
                text: text.to_owned(),
            })
        })
        .collect()
}

/// The Python files with cocotb tests.
pub(super) fn python_tests(sources: &Sources) -> Vec<&str> {
    let files = sources.files.iter();
    files
        .filter(|file| is_python(&file.path) && has_cocotb_test(&file.text))
        .map(|file| file.path.as_str())
        .collect()
}

/// True for the files a simulator compiles, as opposed to the headers they include.
fn is_compiled_source(path: &str) -> bool {
    let header = path
        .rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext.to_ascii_lowercase().as_str(), "vh" | "svh"));
    HdlLanguage::from_path(path).is_some() && !header
}

#[cfg(not(target_arch = "wasm32"))]
fn read_project_dir(
    dir: &str,
    patterns: &[String],
    include_dirs: &[String],
    data: &[String],
) -> Result<(Vec<HdlFile>, Vec<String>), EngineError> {
    let found = lunarschem_hdl::native::collect_project_files(
        std::path::Path::new(dir),
        patterns,
        include_dirs,
        data,
    )?;
    Ok((found.files, found.sources))
}

#[cfg(target_arch = "wasm32")]
fn read_project_dir(
    _dir: &str,
    _patterns: &[String],
    _include_dirs: &[String],
    _data: &[String],
) -> Result<(Vec<HdlFile>, Vec<String>), EngineError> {
    Err(invalid(
        "not supported yet: `project_dir` in a browser; pass `files`",
    ))
}

impl Session {
    pub(crate) fn execute_hdl(&mut self, id: &str, params: &Value) -> Result<Value, EngineError> {
        match id {
            "hdl.sources.list" => self.cmd_hdl_sources_list(params),
            "hdl.inspect" => self.cmd_hdl_inspect(params),
            "hdl.source.read" => self.cmd_hdl_source_read(params),
            "hdl.source.edit" => self.cmd_hdl_source_edit(params),
            "hdl.outline" => self.cmd_hdl_outline(params),
            "hdl.definition" => self.cmd_hdl_definition(params),
            "hdl.rename" => self.cmd_hdl_rename(params),
            "hdl.format" => super::hdl_names::format(params),
            "hdl.layout.run" => self.run_long(id, params),
            "hdl.layout.status" => Ok(self.cmd_hdl_layout_status(params)),
            "hdl.layout.report" => super::hdl_layout::report(params),
            "hdl.path.find" => self.cmd_hdl_path_find(params),
            "hdl.path.list" => self.cmd_hdl_path_list(params),
            "hdl.layout.find" => self.cmd_hdl_layout_find(params),
            "hdl.layout.at" => self.cmd_hdl_layout_at(params),
            "hdl.schematic.make" => self.cmd_hdl_schematic_make(params),
            "hdl.lint" => self.run_long(id, params),
            "hdl.sim.prepare" => self.cmd_hdl_sim_prepare(params),
            "hdl.sim.run" => self.run_long(id, params),
            "hdl.test.run" => self.run_long(id, params),
            "hdl.sim.status" => Ok(self.cmd_hdl_sim_status()),
            "hdl.symbol.generate" => self.cmd_hdl_symbol_generate(params),
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }

    /// The sources a command works on, from `files` or `project_dir`.
    pub(crate) fn hdl_sources(&self, params: &Value) -> Result<Sources, EngineError> {
        let digital = &self.project_config().digital;
        let include_dirs =
            string_list(params, "include_dirs")?.unwrap_or_else(|| digital.include_dirs.clone());
        for dir in &include_dirs {
            check_relative_path(dir)?;
        }
        let patterns = string_list(params, "sources")?
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| digital.sources.clone());
        let data = string_list(params, "data")?.unwrap_or_default();

        let dir = optional_string(params, "project_dir")?;
        let given = match params.get("files") {
            Some(Value::Array(items)) => Some(files_param(items)?),
            Some(_) => return Err(invalid("`files` must be an array")),
            // The app's own.
            None if dir.is_none() && !self.lent_sources().is_empty() => {
                Some(self.lent_sources().to_vec())
            }
            // With none of them open in the app, the open workspace's own from disk.
            None if dir.is_none() && !parse_bool_param(params, "schematic", false)? => {
                self.workspace_sources()?
            }
            None => None,
        };
        let (files, sources) = if let Some(files) = given {
            let mut sources: Vec<String> = Vec::new();
            if patterns.is_empty() {
                sources.extend(
                    files
                        .iter()
                        .filter(|f| is_compiled_source(&f.path))
                        .map(|f| f.path.clone()),
                );
            } else {
                for pattern in &patterns {
                    for file in files.iter().filter(|f| glob_match(pattern, &f.path)) {
                        if is_compiled_source(&file.path) && !sources.contains(&file.path) {
                            sources.push(file.path.clone());
                        }
                    }
                }
            }
            (files, sources)
        } else if let Some(dir) = dir {
            // A schematic's blocks name their own sources.
            if patterns.is_empty() && parse_bool_param(params, "schematic", false)? {
                (Vec::new(), Vec::new())
            } else if patterns.is_empty() {
                return Err(invalid(
                    "give `sources` patterns or set `sources` under [digital] in lunarschem.toml",
                ));
            } else {
                read_project_dir(&dir, &patterns, &include_dirs, &data)?
            }
        } else if parse_bool_param(params, "schematic", false)? {
            (Vec::new(), Vec::new())
        } else {
            return Err(invalid("expected `files` or `project_dir`"));
        };
        if sources.is_empty() && !parse_bool_param(params, "schematic", false)? {
            return Err(invalid("no Verilog or VHDL source matched"));
        }
        Ok(Sources {
            files,
            sources,
            include_dirs,
        })
    }

    /// The files the open workspace's `[digital]` settings list, read from disk. None without a
    /// workspace, without such settings or in a browser.
    fn workspace_sources(&self) -> Result<Option<Vec<HdlFile>>, EngineError> {
        let digital = &self.project_config().digital;
        let dir = self.workspace().and_then(|_| self.digital_folder());
        match dir {
            Some(dir) if !digital.sources.is_empty() && cfg!(not(target_arch = "wasm32")) => {
                read_project_dir(&dir, &digital.sources, &digital.include_dirs, &[])
                    .map(|(files, _)| Some(files))
            }
            _ => Ok(None),
        }
    }

    /// `[digital]` defines with the `defines` parameter on top.
    pub(super) fn hdl_defines(
        &self,
        params: &Value,
    ) -> Result<BTreeMap<String, String>, EngineError> {
        let mut defines = self.project_config().digital.defines.clone();
        match params.get("defines") {
            None | Some(Value::Null) => {}
            Some(Value::Object(map)) => {
                for (name, value) in map {
                    let value = match value {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        Value::Bool(b) => u8::from(*b).to_string(),
                        _ => return Err(invalid("`defines` values must be strings or numbers")),
                    };
                    defines.insert(name.clone(), value);
                }
            }
            Some(_) => return Err(invalid("`defines` must be an object")),
        }
        Ok(defines)
    }

    fn cmd_hdl_sources_list(&self, params: &Value) -> Result<Value, EngineError> {
        let sources = self.hdl_sources(params)?;
        let defines = self.hdl_defines(params)?;
        let uses = sources.uses();
        let mut testbenches = Vec::new();
        let mut real = Vec::new();
        let listed: Vec<Value> = sources
            .modules(&defines)
            .into_iter()
            .map(|(path, read)| {
                let language = HdlLanguage::from_path(&path).map(|l| match l {
                    HdlLanguage::Verilog => "verilog",
                    HdlLanguage::SystemVerilog => "systemverilog",
                    HdlLanguage::Vhdl => "vhdl",
                });
                match read {
                    Ok(modules) => {
                        let modules: Vec<Value> = modules
                            .iter()
                            .map(|m| {
                                if m.is_testbench_like {
                                    testbenches.push(m.name.clone());
                                } else {
                                    real.push(m.name.clone());
                                }
                                json!({
                                    "name": m.name,
                                    "testbench": m.is_testbench_like,
                                    "ports": m.ports.len(),
                                    "params": m.params.len(),
                                    "uses": uses.get(&m.name),
                                })
                            })
                            .collect();
                        json!({ "path": path, "language": language, "modules": modules })
                    }
                    Err(e) => json!({ "path": path, "language": language, "error": e.to_string() }),
                }
            })
            .collect();
        let real: Vec<&str> = real.iter().map(String::as_str).collect();
        Ok(json!({
            "sources": listed,
            "files": sources.files.len(),
            "include_dirs": sources.include_dirs,
            "testbenches": testbenches,
            "top": only_top(&real, &uses).ok(),
            "python_tests": python_tests(&sources),
        }))
    }

    fn cmd_hdl_inspect(&self, params: &Value) -> Result<Value, EngineError> {
        let name = optional_string(params, "module")?
            .ok_or_else(|| invalid("missing string parameter `module`"))?;
        let sources = self.hdl_sources(params)?;
        let defines = self.hdl_defines(params)?;
        let mut problems = Vec::new();
        for (path, read) in sources.modules(&defines) {
            match read {
                Ok(modules) => {
                    if let Some(module) = modules.into_iter().find(|m| m.name == name) {
                        let module = serde_json::to_value(module)
                            .map_err(|e| invalid(format!("cannot describe {name}: {e}")))?;
                        return Ok(json!({ "path": path, "module": module }));
                    }
                }
                Err(e) => problems.push(format!("{path}: {e}")),
            }
        }
        let mut message = format!("no module or entity named `{name}` in the sources");
        if !problems.is_empty() {
            message.push_str(&format!(" (unreadable: {})", problems.join("; ")));
        }
        Err(invalid(message))
    }

    /// The run a lint or simulation asks for. `need_top` finds a testbench when none is named.
    pub(crate) fn hdl_request(
        &self,
        params: &Value,
        sources: Sources,
        need_top: bool,
    ) -> Result<HdlRequest, EngineError> {
        let digital = &self.project_config().digital;
        let any_vhdl = sources
            .sources
            .iter()
            .any(|p| HdlLanguage::from_path(p) == Some(HdlLanguage::Vhdl));
        let simulator = match optional_string(params, "simulator")?
            .or_else(|| (!any_vhdl).then(|| digital.simulator.clone()).flatten())
        {
            Some(id) => Simulator::from_id(&id).ok_or_else(|| {
                invalid(format!(
                    "unknown simulator `{id}` (expected icarus, verilator or ghdl)"
                ))
            })?,
            None if any_vhdl => Simulator::Ghdl,
            None => Simulator::Icarus,
        };
        let defines = self.hdl_defines(params)?;
        let mut top = optional_string(params, "top")?;
        let mut missing_default: Option<String> = None;
        if top.is_none()
            && let Some(configured) = digital.default_testbench.as_deref()
        {
            let has_configured = if is_python(configured) {
                sources.files.iter().any(|f| f.path == configured)
            } else {
                sources
                    .modules(&defines)
                    .into_iter()
                    .filter_map(|(_, read)| read.ok())
                    .flatten()
                    .any(|m| m.name == configured)
            };
            if has_configured {
                top = Some(configured.to_owned());
            } else {
                missing_default = Some(configured.to_owned());
            }
        }
        if top.is_none() && need_top {
            let mut found: Vec<String> = sources
                .modules(&defines)
                .into_iter()
                .filter_map(|(_, read)| read.ok())
                .flatten()
                .filter(|m| m.is_testbench_like)
                .map(|m| m.name)
                .collect();
            found.dedup();
            top = match found.len() {
                1 => found.pop(),
                0 => {
                    if let Some(configured) = missing_default {
                        return Err(invalid(format!(
                            "default_testbench `{configured}` in workspace settings was not found in the open sources, and no testbench (a module with no ports) was found"
                        )));
                    }
                    return Err(invalid(
                        "no testbench found (a module with no ports): choose one as `top` or set default_testbench under [digital]",
                    ));
                }
                _ => {
                    if let Some(configured) = missing_default {
                        return Err(invalid(format!(
                            "default_testbench `{configured}` in workspace settings was not found; more than one testbench ({}) exists — choose one as `top`",
                            found.join(", ")
                        )));
                    }
                    return Err(invalid(format!(
                        "more than one testbench ({}): choose one as `top`",
                        found.join(", ")
                    )));
                }
            };
        }
        let python_test = top.take_if(|top| is_python(top));
        if let Some(test) = &python_test {
            top = Some(super::hdl_design::Design::read(&sources, &defines).tested_by(test)?);
        }
        let dump = match optional_string(params, "dump")?.or_else(|| digital.dump.clone()) {
            Some(id) => DumpFormat::from_id(&id)
                .ok_or_else(|| invalid(format!("unknown dump `{id}` (expected fst or vcd)")))?,
            None => DumpFormat::default(),
        };
        let end_time_ps = match params.get("end_time") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let seconds = v
                    .as_f64()
                    .filter(|s| s.is_finite() && *s > 0.0 && *s <= MAX_END_TIME_S)
                    .ok_or_else(|| {
                        invalid(format!(
                            "`end_time` must be a time in seconds above 0 and at most {MAX_END_TIME_S}"
                        ))
                    })?;
                // Bounded above, so the picosecond count fits a u64.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let ps = (seconds * 1e12).round().max(1.0) as u64;
                Some(ps)
            }
        };
        let timeout_ms = match params.get("timeout_s") {
            None | Some(Value::Null) => 0,
            Some(v) => {
                let seconds = v
                    .as_f64()
                    .filter(|s| s.is_finite() && *s > 0.0)
                    .ok_or_else(|| invalid("`timeout_s` must be a positive number of seconds"))?;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let ms = (seconds * 1000.0).min(MAX_TIMEOUT_MS as f64).max(1.0) as u64;
                ms
            }
        };
        let max_dump_bytes = match params.get("max_dump_bytes") {
            None | Some(Value::Null) => 0,
            Some(v) => v
                .as_u64()
                .filter(|n| *n > 0)
                .ok_or_else(|| invalid("`max_dump_bytes` must be a positive integer"))?,
        };

        let mut request = HdlRequest::new(simulator);
        request.files = sources.files;
        request.sources = sources.sources;
        request.include_dirs = sources.include_dirs;
        request.defines = defines;
        request.standard =
            optional_string(params, "standard")?.or_else(|| digital.standard.clone());
        request.vhdl_standard =
            optional_string(params, "vhdl_standard")?.or_else(|| digital.vhdl_standard.clone());
        request.top = top;
        request.python_test = python_test;
        request.dump = dump;
        request.end_time_ps = end_time_ps;
        request.timeout_ms = timeout_ms;
        request.max_dump_bytes = max_dump_bytes;
        request.trusted = parse_bool_param(params, "trusted", false)?;
        request.validate()?;
        Ok(request)
    }

    fn cmd_hdl_sim_prepare(&mut self, params: &Value) -> Result<Value, EngineError> {
        let request = self.hdl_prepare(params, true)?;
        let files: Vec<Value> = request
            .files
            .iter()
            .map(|f| json!({ "path": f.path, "bytes": f.text.len() }))
            .collect();
        Ok(json!({
            "simulator": request.simulator.id(),
            "available": self.hdl_backend(request.simulator).is_ok(),
            "top": request.top,
            "sources": request.sources,
            "include_dirs": request.include_dirs,
            "defines": request.defines,
            "standard": request.standard,
            "vhdl_standard": request.vhdl_standard,
            "dump": request.dump.id(),
            "end_time_ps": request.end_time_ps,
            "timeout_ms": request.effective_timeout_ms(),
            "max_dump_bytes": request.effective_max_dump_bytes(),
            "trusted": request.trusted,
            "files": files,
        }))
    }
}
