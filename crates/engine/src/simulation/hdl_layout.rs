// SPDX-License-Identifier: GPL-3.0-or-later
//! `hdl.layout.*`: make a layout from Verilog with LibreLane, tell how that can be done here, and
//! read the results of the last run (ADR 0042).
//!
//! A run takes a minute or more. `hdl.layout.run` waits for it; an app takes the request from
//! [`Session::hdl_layout_prepare`] and runs it on a thread of its own.

use std::collections::{BTreeMap, BTreeSet};

use ferrolayout_verify::find_pdk;
use ferroschem_hdl::{
    Clock, HdlModule, HdlRequest, LayoutReport, LayoutRequest, MAX_LAYOUT_TIMEOUT_MS, PortDir,
    Simulator,
};
use serde_json::{Value, json};

use super::hdl::{Sources, invalid, optional_string};
use crate::{EngineError, Session, parse_bool_param};

/// The clock a layout is made for when nothing says otherwise, in nanoseconds.
const DEFAULT_PERIOD_NS: f64 = 20.0;

pub(super) fn run_properties() -> Value {
    json!({
        "top": { "type": "string", "description": "The module that becomes the layout; [digital.layout] top, else the only one that no other uses" },
        "clock_port": { "type": "string", "description": "The clock input; [digital.layout] clock_port, else an input named like a clock" },
        "clock_period_ns": { "type": "number", "description": "20 by default. Without a clock, the time between the inputs and the outputs" },
        "utilization": { "type": "number", "minimum": 1, "maximum": 95, "description": "Percent of the core that cells fill; 45 by default" },
        "die_um": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Width and height of the die; fitted to the cells by default" },
        "pdk": { "type": "string", "description": "PDK name, such as sky130A; the workspace's by default" },
        "pdk_root": { "type": "string" },
        "cell_library": { "type": "string", "description": "The library of logic cells; the PDK's usual one by default" },
        "options": { "type": "object", "description": "Other LibreLane settings by name. One that can run a script needs `trusted`" },
        "container": { "type": "boolean", "description": "true uses LibreLane's container, false never does; by default only when its tools are not installed" },
        "out_dir": { "type": "string", "description": "The folder for the results; layout/<top> in the project by default" },
        "timeout_s": { "type": "number", "description": "Stop after this many seconds; two hours by default" },
        "trusted": { "type": "boolean", "description": "Allow code and options that run commands or reach outside the run folder" }
    })
}

/// The modules in the sources: which file each is in, and which modules it uses.
struct Design {
    modules: Vec<(String, HdlModule)>,
    uses: BTreeMap<String, BTreeSet<String>>,
    /// Sources without a module, such as packages.
    plain: BTreeSet<String>,
}

impl Design {
    fn read(sources: &Sources, defines: &BTreeMap<String, String>) -> Self {
        let mut design = Self {
            modules: Vec::new(),
            uses: sources.uses(),
            plain: BTreeSet::new(),
        };
        for (path, read) in sources.modules(defines) {
            // A file that cannot be read is left to the tools, which say what is wrong.
            let modules = read.unwrap_or_default();
            if modules.is_empty() {
                design.plain.insert(path.clone());
            }
            let modules = modules.into_iter().map(|module| (path.clone(), module));
            design.modules.extend(modules);
        }
        design
    }

    fn module(&self, name: &str) -> Option<&HdlModule> {
        let mut modules = self.modules.iter().map(|(_, module)| module);
        modules.find(|module| module.name == name)
    }

    /// The only module with ports that no other such module uses.
    fn top(&self) -> Result<String, EngineError> {
        let real = || {
            let modules = self.modules.iter().map(|(_, module)| module);
            modules.filter(|module| !module.is_testbench_like)
        };
        let used: BTreeSet<&String> = real()
            .filter_map(|module| self.uses.get(&module.name))
            .flatten()
            .collect();
        let tops: Vec<&str> = real()
            .map(|module| module.name.as_str())
            .filter(|name| !used.iter().any(|used| used == name))
            .collect();
        match tops.as_slice() {
            [top] => Ok((*top).to_owned()),
            [] => Err(invalid("no module with ports to make a layout from")),
            tops => Err(invalid(format!(
                "which module becomes the layout? Give `top`: {}",
                tops.join(", ")
            ))),
        }
    }

    /// The sources that `top` needs: a testbench, or a module it does not use, is left out.
    fn needed(&self, top: &str) -> BTreeSet<String> {
        let mut needed = self.plain.clone();
        let mut seen = BTreeSet::new();
        let mut open = vec![top.to_owned()];
        while let Some(name) = open.pop() {
            let file = self.modules.iter().find(|(_, module)| module.name == name);
            needed.extend(file.map(|(path, _)| path.clone()));
            if seen.insert(name.clone()) {
                open.extend(self.uses.get(&name).into_iter().flatten().cloned());
            }
        }
        needed
    }
}

/// The input of `module` that is named like a clock.
fn clock_input(module: &HdlModule) -> Option<String> {
    let inputs = || module.ports.iter().filter(|p| p.dir == PortDir::In);
    let named = |fits: &dyn Fn(&str) -> bool| {
        let mut inputs = inputs().map(|port| &port.name);
        inputs
            .find(|name| fits(&name.to_ascii_lowercase()))
            .cloned()
    };
    named(&|name| matches!(name, "clk" | "clock"))
        .or_else(|| named(&|name| name.contains("clk") || name.contains("clock")))
}

/// Drop the sources that are not `needed`, unless one of the others includes them.
fn leave_out_others(sources: &mut Sources, needed: &BTreeSet<String>) {
    let (kept, dropped): (Vec<String>, Vec<String>) = std::mem::take(&mut sources.sources)
        .into_iter()
        .partition(|path| needed.contains(path));
    let included: String = sources
        .files
        .iter()
        .filter(|file| !dropped.contains(&file.path))
        .flat_map(|file| file.text.lines())
        .filter(|line| line.contains("`include"))
        .collect();
    let named = |path: &str| {
        let name = path.rsplit('/').next().unwrap_or(path);
        included.contains(name)
    };
    sources
        .files
        .retain(|file| !dropped.contains(&file.path) || named(&file.path));
    sources.sources = kept;
}

fn with_folder(report: &LayoutReport, out_dir: &str) -> Value {
    let mut out = json!(report);
    out["out_dir"] = json!(out_dir);
    out
}

#[cfg(not(target_arch = "wasm32"))]
fn run(
    request: &LayoutRequest,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<LayoutReport, EngineError> {
    Ok(ferroschem_hdl::native::run_layout(request, cancel)?)
}

#[cfg(target_arch = "wasm32")]
fn run(
    _request: &LayoutRequest,
    _cancel: &std::sync::atomic::AtomicBool,
) -> Result<LayoutReport, EngineError> {
    Err(invalid("not supported yet: making a layout in a browser"))
}

#[cfg(not(target_arch = "wasm32"))]
fn status() -> Value {
    use ferroschem_hdl::native::{LayoutTools, find_layout_tools};
    match find_layout_tools(None) {
        Ok(tools) => json!({ "available": true, "container": tools == LayoutTools::Container }),
        Err(e) => json!({ "available": false, "error": e.to_string() }),
    }
}

#[cfg(target_arch = "wasm32")]
fn status() -> Value {
    json!({ "available": false, "error": "not supported yet: making a layout in a browser" })
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn report(params: &Value) -> Result<Value, EngineError> {
    let out_dir = optional_string(params, "out_dir")?.ok_or_else(|| invalid("give `out_dir`"))?;
    let read = ferroschem_hdl::native::read_layout_report(std::path::Path::new(&out_dir));
    let report = read.ok_or_else(|| invalid(format!("no layout was made in {out_dir}")))?;
    Ok(with_folder(&report, &out_dir))
}

#[cfg(target_arch = "wasm32")]
pub(super) fn report(_params: &Value) -> Result<Value, EngineError> {
    Err(invalid("not supported yet: layout results in a browser"))
}

impl Session {
    /// The layout run that `hdl.layout.run` would start with these parameters.
    ///
    /// # Errors
    /// Parameters or sources that make no layout, and a PDK that is not found.
    pub fn hdl_layout_prepare(&mut self, params: &Value) -> Result<LayoutRequest, EngineError> {
        let mut sources = self.hdl_sources(params)?;
        let defines = self.hdl_defines(params)?;
        let config = self.project_config().digital.layout.clone();
        let design = Design::read(&sources, &defines);
        let top = match optional_string(params, "top")?.or(config.top) {
            Some(top) => top,
            None => design.top()?,
        };
        let module = design
            .module(&top)
            .ok_or_else(|| invalid(format!("no module {top} in the sources")))?;
        leave_out_others(&mut sources, &design.needed(&top));

        let number = |key: &str, set: Option<&String>| match params.get(key) {
            None | Some(Value::Null) => set
                .map(|text| text.trim().parse::<f64>())
                .transpose()
                .map_err(|_| invalid(format!("[digital.layout] {key} must be a number"))),
            Some(value) => value
                .as_f64()
                .map(Some)
                .ok_or_else(|| invalid(format!("`{key}` must be a number"))),
        };
        let port = optional_string(params, "clock_port")?.or(config.clock_port);
        if let Some(port) = &port
            && module.port(port).is_none()
        {
            return Err(invalid(format!("{top} has no port {port}")));
        }
        let period = number("clock_period_ns", config.clock_period_ns.as_ref())?;
        let clock = Clock {
            port: port.or_else(|| clock_input(module)),
            period_ns: period.unwrap_or(DEFAULT_PERIOD_NS),
        };
        let utilization = number("utilization", config.utilization.as_ref())?;
        let die = match params.get("die_um").filter(|v| !v.is_null()) {
            Some(value) => Some(value.clone()),
            None => config.die_um.map(|die| json!(die)),
        };
        let die_um = die
            .map(serde_json::from_value::<[f64; 2]>)
            .transpose()
            .map_err(|_| invalid("`die_um` must be a width and a height"))?;
        let mut options = config.options;
        match params.get("options") {
            None | Some(Value::Null) => {}
            Some(Value::Object(more)) => {
                options.extend(
                    more.iter()
                        .map(|(name, value)| (name.clone(), value.clone())),
                );
            }
            Some(_) => return Err(invalid("`options` must be an object")),
        }
        let seconds = number("timeout_s", None)?.unwrap_or(0.0);
        #[allow(clippy::cast_precision_loss)]
        let most = MAX_LAYOUT_TIMEOUT_MS as f64;
        // Within 0 and the longest time limit.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let timeout_ms = (seconds * 1000.0).clamp(0.0, most) as u64;

        let folder = optional_string(params, "project_dir")?.or_else(|| self.project_folder());
        let out_dir = match (optional_string(params, "out_dir")?, folder) {
            (Some(out_dir), _) => out_dir,
            (None, Some(folder)) => {
                format!("{}/layout/{top}", folder.trim_end_matches(['/', '\\']))
            }
            (None, None) => return Err(invalid("give `out_dir`, the folder for the layout")),
        };
        let choice = self.pdk_choice(params)?;
        let host = self.require_tool_host()?;
        let pdk = find_pdk(host.as_ref(), choice.name.or(choice.project), choice.root)?;

        let mut design = HdlRequest::new(Simulator::Verilator);
        design.files = sources.files;
        design.sources = sources.sources;
        design.include_dirs = sources.include_dirs;
        design.defines = defines;
        design.top = Some(top);
        design.timeout_ms = timeout_ms;
        design.trusted = parse_bool_param(params, "trusted", false)?;
        let request = LayoutRequest {
            design,
            pdk: pdk.name,
            pdk_root: pdk.root,
            cell_library: optional_string(params, "cell_library")?.or(config.cell_library),
            clock,
            utilization,
            die_um,
            options,
            out_dir,
            container: match params.get("container") {
                None | Some(Value::Null) => config.container,
                Some(_) => Some(parse_bool_param(params, "container", false)?),
            },
        };
        request.validate()?;
        Ok(request)
    }

    /// How a layout can be made here, and for which of the installed PDKs.
    pub(super) fn cmd_hdl_layout_status(&self, params: &Value) -> Value {
        let mut out = status();
        let root = params.get("pdk_root").and_then(Value::as_str);
        let pdks = self.require_tool_host().ok().and_then(|host| {
            let root = root.map(str::to_owned).or_else(|| host.var("PDK_ROOT"))?;
            let mut names = host.list_dir(&root);
            names.retain(|name| {
                let settings = format!("{root}/{name}/libs.tech/librelane/config.tcl");
                host.resolve(&settings).is_some()
            });
            Some(names)
        });
        out["pdks"] = json!(pdks.unwrap_or_default());
        out
    }

    pub(super) fn cmd_hdl_layout_run(&mut self, params: &Value) -> Result<Value, EngineError> {
        let request = self.hdl_layout_prepare(params)?;
        self.hdl_cancel
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let report = run(&request, &self.hdl_cancel)?;
        Ok(with_folder(&report, &request.out_dir))
    }
}
