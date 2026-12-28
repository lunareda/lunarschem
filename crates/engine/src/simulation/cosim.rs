// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL blocks inside an analog run.
//!
//! The SPICE netlister writes each block as a `d_cosim` instance whose library is a
//! placeholder, adds converters where a block pin meets an analog net, and reports what it
//! did. Here the session turns the `[digital]` logic families into converter levels, makes
//! one build job per block module, puts the built libraries into the deck, and folds the
//! digital waveform the run writes back into the analog results.

use std::collections::BTreeMap;

use lunarschem_hdl::{CosimCount, CosimJob, CosimLibrary, HdlLanguage};
use lunarschem_netlist::{
    ConnectRule, CosimPortList, CosimReport, DEFAULT_LOGIC_FAMILY, LogicFamily,
    apply_cosim_bit_order, apply_cosim_port_order, cosim_placeholder_modules,
    replace_cosim_placeholders, separate_cosim_blocks,
};
use lunarschem_script::LogicFamilyConfig;
use lunarschem_script::eng::{format_sig_figs, from_eng};
use lunarschem_sim::{CosimRun, RawLoadOptions};
use lunarwave::model::digital::DigitalGroup;
use lunarwave::{SignalKind, WaveformDataset};
use serde_json::{Value, json};

use super::hdl::{Sources, files_param};
use super::wave_load::{WaveFormat, read_wave_bytes};
use crate::{EngineError, Session};

/// Most blocks one run builds.
pub const MAX_COSIM_MODULES: usize = 64;

/// Most connect rules one project uses, and most net patterns one rule holds.
pub const MAX_CONNECT_RULES: usize = 256;
const MAX_RULE_NETS: usize = 64;

fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::InvalidParams(message.into())
}

/// A family value as a plain SPICE number, when it reads as one between 0 and 1e6.
fn level(text: Option<&str>) -> Option<f64> {
    from_eng(text?)
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0 && *v < 1e6)
}

fn spice(value: f64) -> String {
    format_sig_figs(value, 6)
}

/// The converter levels for one `[digital.families.*]` entry. Unset thresholds sit at half
/// the supply; unset or unreadable values keep the built-in 1.8 V family's.
#[must_use]
pub fn logic_family(cfg: &LogicFamilyConfig) -> LogicFamily {
    let base = LogicFamily::default();
    let supply = level(cfg.supply.as_deref());
    let half = supply.map(|s| s / 2.0);
    let pick = |own: Option<f64>, fallback: Option<f64>, built_in: &str| {
        own.or(fallback).map_or_else(|| built_in.to_owned(), spice)
    };
    LogicFamily {
        out_low: base.out_low.clone(),
        out_high: supply.map_or(base.out_high.clone(), spice),
        in_low: pick(level(cfg.input_low.as_deref()), half, &base.in_low),
        in_high: pick(level(cfg.input_high.as_deref()), half, &base.in_high),
        rise: pick(level(cfg.rise.as_deref()), None, &base.rise),
        fall: pick(level(cfg.fall.as_deref()), None, &base.fall),
    }
}

/// Put each built library into `deck` and list the files the run may load. Several libraries of one
/// module go to its blocks in turn. Blocks whose
/// simulator takes buses low bit first get each bus reversed, and blocks whose simulator binds
/// ports in its own order get their nodes in that order.
///
/// # Errors
/// A block in the deck that `libraries` has no build for, or whose pins do not match the ports
/// its simulator reports.
pub fn finish_cosim_deck(
    deck: &str,
    libraries: &[CosimLibrary],
) -> Result<(String, Vec<String>), EngineError> {
    let list = |ports: &[lunarschem_hdl::CosimPort]| -> CosimPortList {
        ports.iter().map(|p| (p.name.clone(), p.width)).collect()
    };
    let bits = apply_cosim_bit_order(deck, |module| {
        libraries
            .iter()
            .find(|l| l.module == module)
            .map(|l| l.reversed_bits)
    })
    .map_err(invalid)?;
    let ordered = apply_cosim_port_order(&bits, |module| {
        let ports = libraries
            .iter()
            .find(|l| l.module == module)?
            .ports
            .as_ref()?;
        Some([
            list(&ports.inputs),
            list(&ports.outputs),
            list(&ports.inouts),
        ])
    })
    .map_err(invalid)?;
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    let finished = replace_cosim_placeholders(&ordered, |module| {
        let next = used.entry(module.to_owned()).or_insert(0);
        let mut own = libraries.iter().filter(|l| l.module == module);
        let library = own.nth(*next)?;
        *next += 1;
        Some(library.model_params.clone())
    })
    .map_err(|module| invalid(format!("digital block `{module}` was not built")))?;
    let mut allowed: Vec<String> = Vec::new();
    for file in libraries.iter().flat_map(|l| l.files.iter()) {
        if !allowed.contains(file) {
            allowed.push(file.clone());
        }
    }
    Ok((finished, allowed))
}

/// A block named as a vector (`U1[1:0]`) is one line in the deck, which ngspice cannot read.
fn refuse_vector_blocks(deck: &str) -> Result<(), EngineError> {
    let blocks = lunarschem_netlist::cosim_block_lines(deck).map_err(invalid)?;
    match blocks.iter().find(|b| b.instance.contains('[')) {
        Some(b) => Err(invalid(format!(
            "digital block `{}` ({}) is a vector of blocks, which cannot be simulated. Place each \
             block by itself, with a name that has no brackets",
            // Without the letter that a block's line starts with.
            b.instance.get(1..).unwrap_or(""),
            b.module
        ))),
        None => Ok(()),
    }
}

/// How many model lines of `deck` wait for the library of `module`.
fn cosim_uses(deck: &str, module: &str) -> usize {
    let mut uses = 0usize;
    let counted = replace_cosim_placeholders(deck, |found| {
        uses += usize::from(found == module);
        Some(String::new())
    });
    counted.map_or(0, |_| uses)
}

/// Build each job with the first of `backends` that can, put the libraries into `deck`,
/// and return the finished deck, what the run may load and record, and the builds. Setting `stop`
/// ends the build under way.
///
/// # Errors
/// No backend can build a block, a build failed, or the deck names a block with no job.
pub fn build_cosim_deck(
    backends: &[std::sync::Arc<dyn lunarschem_hdl::HdlBackend>],
    deck: &str,
    jobs: &[CosimJob],
    digital_nodes: &[String],
    stop: &std::sync::atomic::AtomicBool,
) -> Result<(String, CosimRun, Vec<CosimLibrary>), EngineError> {
    if backends.is_empty() {
        return Err(invalid(
            "this run has Verilog or VHDL blocks, and no digital simulator is set up here",
        ));
    }
    refuse_vector_blocks(deck)?;
    let separate = separate_cosim_blocks(deck).map_err(invalid)?;
    let uses = |module: &str| cosim_uses(&separate, module);
    let count = jobs.iter().fold(CosimCount::default(), |mut count, job| {
        match job.language {
            HdlLanguage::Vhdl => count.vhdl += uses(&job.module),
            _ => count.verilog += uses(&job.module),
        }
        count
    });
    let mut libraries = Vec::with_capacity(jobs.len());
    let mut for_uses = Vec::new();
    for job in jobs {
        let lib = lunarschem_hdl::build_cosim(backends, job, count, stop).map_err(|e| {
            invalid(format!(
                "digital block `{}` could not be built: {e}. Without co-simulation you can \
                 still run one-way: run the block's testbench, then turn on the one-way \
                 replay in Simulation Setup",
                job.module
            ))
        })?;
        for number in 1..=uses(&job.module).max(1) {
            for_uses.push(lib.for_use(number).map_err(|e| invalid(e.to_string()))?);
        }
        libraries.push(lib);
    }
    let (finished, allowed) = finish_cosim_deck(&separate, &for_uses)?;
    let run = CosimRun {
        libraries: allowed,
        digital_nodes: digital_nodes.to_vec(),
    };
    Ok((finished, run, libraries))
}

/// Fold a digital waveform into `dataset`: its traces join the last time-domain plot,
/// renamed from simulator node names to schematic net names. With no such plot the
/// waveform's own plots are added.
///
/// # Errors
/// The bytes are not a readable VCD.
pub fn merge_digital_waveform(
    dataset: &mut WaveformDataset,
    vcd: &[u8],
    node_nets: &BTreeMap<String, String>,
) -> Result<usize, EngineError> {
    let digital = read_wave_bytes(vcd, WaveFormat::Vcd, &RawLoadOptions::default(), None)?;
    let mut traces = Vec::new();
    for plot in digital.plots {
        for group in plot.digital {
            for mut trace in group.traces {
                let leaf = trace
                    .name
                    .rsplit('.')
                    .next()
                    .unwrap_or(&trace.name)
                    .to_owned();
                trace.name = node_nets.get(&leaf).cloned().unwrap_or(leaf);
                traces.push(trace);
            }
        }
    }
    let count = traces.len();
    if count == 0 {
        return Ok(0);
    }
    let group = DigitalGroup {
        name: "digital".to_owned(),
        scope: "digital".to_owned(),
        traces,
    };
    let target = dataset
        .plots
        .iter_mut()
        .rev()
        .find(|p| p.x_kind() == Some(SignalKind::Time));
    match target {
        Some(plot) => plot.digital.push(group),
        None => {
            let plot = lunarwave::Plot {
                title: "Digital blocks".to_owned(),
                plot_name: "digital".to_owned(),
                date: String::new(),
                x_index: 0,
                default_x_scale: lunarwave::ScaleMode::default(),
                signals: Vec::new(),
                corner: None,
                source_points: None,
                downsampled: false,
                digital: vec![group],
            };
            dataset.push_plot(plot)?;
        }
    }
    Ok(count)
}

/// Whether a source can need `path` without naming it as a source: a header, or data.
fn is_header(path: &str) -> bool {
    let ending = path
        .rsplit_once('.')
        .map(|(_, ending)| ending.to_ascii_lowercase());
    match ending.as_deref() {
        Some("vh" | "svh") => true,
        Some("py") => false,
        _ => HdlLanguage::from_path(path).is_none(),
    }
}

/// [`build_cosim_deck`], where programs can be started.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn build_blocks(
    backends: &[std::sync::Arc<dyn lunarschem_hdl::HdlBackend>],
    deck: &str,
    jobs: &[CosimJob],
    digital_nodes: &[String],
    stop: &std::sync::atomic::AtomicBool,
) -> Result<(String, CosimRun, Vec<CosimLibrary>), EngineError> {
    build_cosim_deck(backends, deck, jobs, digital_nodes, stop)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn build_blocks(
    _backends: &[std::sync::Arc<dyn lunarschem_hdl::HdlBackend>],
    _deck: &str,
    _jobs: &[CosimJob],
    _digital_nodes: &[String],
    _stop: &std::sync::atomic::AtomicBool,
) -> Result<(String, CosimRun, Vec<CosimLibrary>), EngineError> {
    Err(invalid(
        "Verilog and VHDL blocks inside an analog run are built by the desktop app, the \
         command line or the Local Bridge",
    ))
}

impl Session {
    /// The logic families of `[digital]`, as converter levels. `default` is the family
    /// named so, else the first one defined, else the built-in 1.8 V family.
    #[must_use]
    pub fn logic_families(&self) -> BTreeMap<String, LogicFamily> {
        let config = &self.project_config().digital.families;
        let mut out: BTreeMap<String, LogicFamily> = config
            .iter()
            .filter(|(name, _)| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
            .map(|(name, cfg)| (name.clone(), logic_family(cfg)))
            .collect();
        if !out.contains_key(DEFAULT_LOGIC_FAMILY) {
            let first = out.values().next().cloned().unwrap_or_default();
            out.insert(DEFAULT_LOGIC_FAMILY.to_owned(), first);
        }
        out
    }

    /// The `[[digital.connect_rules]]` entries, capped, as the netlister takes them.
    pub fn connect_rules(&self) -> Vec<ConnectRule> {
        self.project_config()
            .digital
            .connect_rules
            .iter()
            .filter(|r| !r.name.trim().is_empty())
            .take(MAX_CONNECT_RULES)
            .map(|r| ConnectRule {
                name: r.name.trim().to_owned(),
                family: r.family.trim().to_owned(),
                nets: r.nets.iter().take(MAX_RULE_NETS).cloned().collect(),
                direction: r.direction.trim().to_owned(),
            })
            .collect()
    }

    /// What the last prepared deck's blocks need: the report and the digital node map.
    pub(crate) fn last_cosim(&self) -> &CosimReport {
        &self.sim_cosim
    }

    /// The sources of the last prepared deck's blocks that the app has not lent: a host whose files
    /// the engine cannot read itself has to be asked for them.
    #[must_use]
    pub fn unread_block_sources(&self) -> Vec<String> {
        let lent = self.lent_sources();
        let mut unread: Vec<String> = Vec::new();
        for path in self.sim_cosim.blocks.iter().flat_map(|b| &b.sources) {
            if !unread.contains(path) && !lent.iter().any(|f| f.path == *path) {
                unread.push(path.clone());
            }
        }
        unread
    }

    /// One build job per block module in `deck`, with its sources from `hdl_files` or the
    /// project folder.
    pub(crate) fn cosim_jobs(
        &self,
        params: &Value,
        deck: &str,
    ) -> Result<Vec<CosimJob>, EngineError> {
        let modules = cosim_placeholder_modules(deck);
        if modules.len() > MAX_COSIM_MODULES {
            return Err(invalid(format!(
                "more than {MAX_COSIM_MODULES} different digital blocks in one run"
            )));
        }
        let given = match params.get("hdl_files") {
            // The app's own, which can have changes that are in no file yet.
            None | Some(Value::Null) => self.lent_sources().to_vec(),
            Some(v) => files_param(
                v.as_array()
                    .ok_or_else(|| invalid("`hdl_files` must be an array"))?,
            )?,
        };
        let include_dirs = self.project_config().digital.include_dirs.clone();
        let mut jobs = Vec::with_capacity(modules.len());
        for module in modules {
            let block = self
                .sim_cosim
                .blocks
                .iter()
                .find(|b| b.module == module)
                .ok_or_else(|| {
                    invalid(format!("digital block `{module}` is not on the schematic"))
                })?;
            if block.sources.is_empty() {
                return Err(invalid(format!(
                    "block `{}` ({module}) names no source files: make its symbol again from the Digital Sources panel",
                    block.instance
                )));
            }
            let missing: Vec<String> = block
                .sources
                .iter()
                .filter(|s| !given.iter().any(|f| &&f.path == s))
                .cloned()
                .collect();
            // With the headers, which `include` names and the block does not.
            let mut files: Vec<_> = given
                .iter()
                .filter(|f| block.sources.contains(&f.path) || is_header(&f.path))
                .cloned()
                .collect();
            // The files of the project, for the sources that are not open and the headers beside those.
            let on_disk = match self.read_block_sources(params, &block.sources) {
                Ok(files) => files,
                Err(_) if missing.is_empty() => Vec::new(),
                Err(_) => self.read_block_sources(params, &missing)?,
            };
            for file in on_disk {
                if !files.iter().any(|f| f.path == file.path) {
                    let open = given.iter().find(|f| f.path == file.path);
                    files.push(open.cloned().unwrap_or(file));
                }
            }
            let language = match block.language.as_str() {
                "vhdl" => HdlLanguage::Vhdl,
                "systemverilog" => HdlLanguage::SystemVerilog,
                _ => HdlLanguage::Verilog,
            };
            let sources = Sources {
                files,
                sources: block.sources.clone(),
                include_dirs: include_dirs.clone(),
            };
            let mut request = self.hdl_request(&json!({ "top": module }), sources, false)?;
            request.top = Some(module.clone());
            jobs.push(CosimJob {
                module,
                language,
                request,
                simulator_set: self.project_config().digital.simulator.is_some(),
            });
        }
        Ok(jobs)
    }

    /// The digital nodes of the last prepared deck, as the simulator names them.
    #[must_use]
    pub fn digital_node_names(&self) -> Vec<String> {
        self.sim_cosim
            .digital_nodes
            .iter()
            .map(|n| n.node.clone())
            .collect()
    }

    /// Node name to schematic net name, for the last prepared deck.
    pub(crate) fn digital_node_nets(&self) -> BTreeMap<String, String> {
        self.sim_cosim
            .digital_nodes
            .iter()
            .map(|n| (n.node.clone(), n.net.clone()))
            .collect()
    }

    /// Fold `vcd` into the loaded results.
    pub(crate) fn merge_digital_into_results(&mut self, vcd: &[u8]) -> Result<usize, EngineError> {
        let nets = self.digital_node_nets();
        let mut dataset = self
            .sim_dataset
            .take()
            .map(std::sync::Arc::unwrap_or_clone)
            .unwrap_or_default();
        let result = merge_digital_waveform(&mut dataset, vcd, &nets);
        self.sim_dataset = Some(std::sync::Arc::new(dataset));
        result
    }

    /// The `cosim` part of `sim.prepare`: the jobs a host builds, the nodes it records,
    /// and what the netlister did. `Null` when the deck has no blocks.
    pub(crate) fn cosim_prepare_json(
        &self,
        params: &Value,
        deck: &str,
    ) -> Result<Value, EngineError> {
        if cosim_placeholder_modules(deck).is_empty() {
            return Ok(Value::Null);
        }
        let jobs = self.cosim_jobs(params, deck)?;
        let report = self.last_cosim();
        Ok(json!({
            "jobs": jobs,
            "digital_nodes": self.digital_node_names(),
            "blocks": report.blocks,
            "bridges": report.bridges,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_family_takes_half_its_supply_as_threshold() {
        let fam = logic_family(&LogicFamilyConfig {
            supply: Some("3.3".to_owned()),
            rise: Some("50p".to_owned()),
            ..LogicFamilyConfig::default()
        });
        assert_eq!(fam.out_high, "3.3");
        assert_eq!(fam.in_low, "1.65");
        assert_eq!(fam.in_high, "1.65");
        assert_eq!(fam.rise, "5e-11");
        assert_eq!(fam.fall, LogicFamily::default().fall);
        let odd = logic_family(&LogicFamilyConfig {
            supply: Some("1.8) .include /etc/x".to_owned()),
            ..LogicFamilyConfig::default()
        });
        assert_eq!(odd, LogicFamily::default());
    }

    #[test]
    fn a_block_whose_simulator_takes_buses_low_bit_first_gets_them_reversed() {
        let deck = "* lunar-cosim-ports counter in=clk:1 out=q:4 inout=\n\
                    AU1 [clk_d] [q_3 q_2 q_1 q_0] null lunar_cosim_counter\n\
                    .model lunar_cosim_counter d_cosim simulation=\"lunar-cosim:counter\"\n";
        let library = CosimLibrary {
            module: "counter".into(),
            simulator: lunarschem_hdl::Simulator::Ghdl,
            model_params: "simulation=\"/c/counter.so\"".into(),
            files: vec!["/c/counter.so".into()],
            cache_hit: false,
            log: String::new(),
            note: String::new(),
            ports: None,
            reversed_bits: [true, true, true],
        };
        let finished = finish_cosim_deck(deck, &[library]).map(|(d, _)| d);
        assert!(
            finished
                .as_deref()
                .is_ok_and(|d| d.contains("AU1 [clk_d] [q_0 q_1 q_2 q_3] null")
                    && d.contains("simulation=\"/c/counter.so\"")),
            "{finished:?}"
        );
    }

    #[test]
    fn a_missing_build_is_named() {
        let deck = ".model lunar_cosim_c d_cosim simulation=\"lunar-cosim:counter\"\n";
        let err = finish_cosim_deck(deck, &[]).err().map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("`counter` was not built")));
    }
}
