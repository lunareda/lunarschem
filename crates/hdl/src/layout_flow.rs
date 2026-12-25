// SPDX-License-Identifier: GPL-3.0-or-later
//! From Verilog to a finished layout: what is asked for, the configuration LibreLane gets, and what
//! came of it (ADR 0042).
//!
//! LibreLane is an outside program that runs Yosys, OpenROAD, Magic, KLayout and Netgen one after
//! the other. Starting it is in [`crate::native`]; everything here builds for a browser too.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Diagnostic, HdlError, HdlLanguage, HdlRequest};

/// Time limit when a request gives none: two hours.
pub const DEFAULT_LAYOUT_TIMEOUT_MS: u64 = 2 * 3_600_000;
/// Longest time limit accepted: two days.
pub const MAX_LAYOUT_TIMEOUT_MS: u64 = 48 * 3_600_000;

/// How much of the core the cells fill when nothing else is asked for, in percent.
const DEFAULT_UTILIZATION: f64 = 45.0;
/// The smallest die that holds a power grid, in micrometres.
const MIN_DIE_UM: f64 = 70.0;
/// What the core leaves free inside the die, both sides together.
const DIE_MARGIN_UM: f64 = 30.0;
/// From this core width on the PDK's own power grid fits.
const PDK_GRID_UM: f64 = 200.0;
/// The closest that power straps are placed on a small die.
const MIN_STRAP_PITCH_UM: f64 = 30.0;

/// LibreLane settings that are plain numbers or words. Any other can name a script or a file, and
/// needs a design the user trusts.
const PLAIN_OPTIONS: [&str; 16] = [
    "CTS_CLK_MAX_WIRE_LENGTH",
    "DESIGN_REPAIR_MAX_WIRE_LENGTH",
    "FP_ASPECT_RATIO",
    "GRT_ALLOW_CONGESTION",
    "HEURISTIC_ANTENNA_THRESHOLD",
    "IO_DELAY_CONSTRAINT",
    "MAX_FANOUT_CONSTRAINT",
    "PDN_HPITCH",
    "PDN_VPITCH",
    "PL_RESIZER_HOLD_SLACK_MARGIN",
    "PL_RESIZER_SETUP_SLACK_MARGIN",
    "PL_TARGET_DENSITY_PCT",
    "RT_MAX_LAYER",
    "RUN_KLAYOUT_XOR",
    "RUN_LINTER",
    "SYNTH_STRATEGY",
];

/// The clock the design runs on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    /// `None` for a design without flip-flops. The period is then what its inputs and outputs have
    /// between them.
    pub port: Option<String>,
    pub period_ns: f64,
}

/// A layout to make from Verilog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutRequest {
    /// The sources and the module that becomes the layout, `top`. The simulator is not used.
    pub design: HdlRequest,
    /// The PDK's name, and the folder that holds its folder.
    pub pdk: String,
    pub pdk_root: String,
    /// The library of logic cells; the PDK's usual one when unset.
    #[serde(default)]
    pub cell_library: Option<String>,
    pub clock: Clock,
    /// How much of the core the cells fill, in percent.
    #[serde(default)]
    pub utilization: Option<f64>,
    /// Width and height of the die, in micrometres; from the size of the cells when unset.
    #[serde(default)]
    pub die_um: Option<[f64; 2]>,
    /// More LibreLane settings, by their names there.
    #[serde(default)]
    pub options: BTreeMap<String, Value>,
    /// The folder that gets the results.
    pub out_dir: String,
    /// Use LibreLane's container: `None` uses it when the tools are not installed.
    #[serde(default)]
    pub container: Option<bool>,
}

impl LayoutRequest {
    /// The module that becomes the layout.
    #[must_use]
    pub fn top(&self) -> &str {
        self.design.top.as_deref().unwrap_or_default()
    }

    /// The time limit to apply.
    #[must_use]
    pub fn timeout_ms(&self) -> u64 {
        match self.design.timeout_ms {
            0 => DEFAULT_LAYOUT_TIMEOUT_MS,
            ms => ms.min(MAX_LAYOUT_TIMEOUT_MS),
        }
    }

    /// Check everything the flow relies on before a file is written.
    ///
    /// # Errors
    /// As [`HdlRequest::validate`], and for a VHDL source, a missing top module, and values that
    /// make no layout.
    pub fn validate(&self) -> Result<(), HdlError> {
        let invalid = |message: String| Err(HdlError::Invalid(message));
        let vhdl = |path: &&String| HdlLanguage::from_path(path) == Some(HdlLanguage::Vhdl);
        if let Some(source) = self.design.sources.iter().find(vhdl) {
            return Err(HdlError::NotSupported(format!(
                "a layout from VHDL ({source}); Verilog and SystemVerilog work"
            )));
        }
        self.design.validate()?;
        if self.top().is_empty() {
            return invalid("choose the module that becomes the layout as `top`".to_owned());
        }
        for (what, name) in [
            ("PDK", Some(&self.pdk)),
            ("cell library", self.cell_library.as_ref()),
            ("clock port", self.clock.port.as_ref()),
        ] {
            if name.is_some_and(|name| !is_plain_name(name)) {
                return invalid(format!("{} is no {what}", name.map_or("", |n| n)));
            }
        }
        // The tools of the flow take their files apart at spaces.
        let mut paths = [&self.pdk_root, &self.out_dir]
            .into_iter()
            .chain(&self.design.sources)
            .chain(&self.design.include_dirs);
        if let Some(path) = paths.find(|path| path.contains(char::is_whitespace)) {
            return invalid(format!(
                "the tools that make a layout cannot use a path with spaces: {path}"
            ));
        }
        let within = |value: f64, low: f64, high: f64| (low..=high).contains(&value);
        if !within(self.clock.period_ns, 0.01, 1e6) {
            return invalid("the clock period must be 0.01 to 1000000 ns".to_owned());
        }
        if self.utilization.is_some_and(|u| !within(u, 1.0, 95.0)) {
            return invalid("the utilization must be 1 to 95 percent".to_owned());
        }
        if let Some(die) = self.die_um
            && !die.iter().all(|side| within(*side, 20.0, 20_000.0))
        {
            return invalid("each side of the die must be 20 to 20000 um".to_owned());
        }
        let own = ["DESIGN_NAME", "VERILOG_FILES", "PDK", "PDK_ROOT"];
        for (name, value) in &self.options {
            let plain = !value.is_object() && !value.is_array();
            if own.contains(&name.as_str()) || !is_plain_name(name) {
                return invalid(format!("{name} cannot be set as a LibreLane option"));
            }
            if !self.design.trusted && !(plain && PLAIN_OPTIONS.contains(&name.as_str())) {
                return invalid(format!(
                    "the LibreLane option {name} can run scripts or read files; it needs a trusted design"
                ));
            }
        }
        Ok(())
    }

    /// LibreLane's configuration. `folder` is where the sources are, relative to it; `cell_libs`
    /// the timing files by corner, when the PDK's own names do not do; `cell_area` what the cells
    /// take, once synthesis has told.
    #[must_use]
    pub fn config(
        &self,
        folder: &str,
        cell_libs: &BTreeMap<String, Vec<String>>,
        cell_area: Option<f64>,
    ) -> Value {
        let path = |name: &String| format!("dir::{folder}/{name}");
        let sources: Vec<String> = self.design.sources.iter().map(path).collect();
        let mut config = json!({
            "DESIGN_NAME": self.top(),
            "VERILOG_FILES": sources,
            "CLOCK_PORT": self.clock.port,
            "CLOCK_PERIOD": self.clock.period_ns,
        });
        let mut set = |name: &str, value: Value| {
            if let Some(map) = config.as_object_mut() {
                map.insert(name.to_owned(), value);
            }
        };
        if !self.design.include_dirs.is_empty() {
            let dirs: Vec<String> = self.design.include_dirs.iter().map(path).collect();
            set("VERILOG_INCLUDE_DIRS", json!(dirs));
        }
        if !self.design.defines.is_empty() {
            let defines = self.design.defines.iter().map(|(name, value)| {
                if value.is_empty() {
                    name.clone()
                } else {
                    format!("{name}={value}")
                }
            });
            set("VERILOG_DEFINES", json!(defines.collect::<Vec<_>>()));
        }
        if !cell_libs.is_empty() {
            set("CELL_LIBS", json!(cell_libs));
        }
        let utilization = self.utilization.unwrap_or(DEFAULT_UTILIZATION);
        set("FP_CORE_UTIL", json!(utilization));
        set(
            "PL_TARGET_DENSITY_PCT",
            json!((utilization + 10.0).min(98.0)),
        );
        // A small die has no room for the PDK's power grid, which is made for large ones.
        let core = cell_area
            .filter(|area| area.is_finite() && *area >= 0.0)
            .map(|area| (area * 100.0 / utilization).sqrt());
        let die = self.die_um.or_else(|| {
            let side = core.filter(|side| *side < PDK_GRID_UM)?;
            let side = (side + DIE_MARGIN_UM).ceil().max(MIN_DIE_UM);
            Some([side, side])
        });
        if let Some([width, height]) = die {
            set("FP_SIZING", json!("absolute"));
            set("DIE_AREA", json!([0, 0, width, height]));
            let core = width.min(height) - DIE_MARGIN_UM;
            if core < PDK_GRID_UM {
                let pitch = (core / 3.0).round().max(MIN_STRAP_PITCH_UM);
                set("PDN_VPITCH", json!(pitch));
                set("PDN_HPITCH", json!(pitch));
            }
        }
        for (name, value) in &self.options {
            set(name, value.clone());
        }
        config
    }
}

fn is_plain_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with(['-', '.'])
        && name.chars().all(plain)
}

/// Where a run is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutStep {
    /// From 1, of about [`LayoutStep::USUAL_STEPS`].
    pub number: u32,
    /// What it does, for people.
    pub stage: String,
}

impl LayoutStep {
    /// How many steps a run usually has.
    pub const USUAL_STEPS: u32 = 78;

    /// The step whose folder is called `name`, such as `28-openroad-globalplacement`.
    #[must_use]
    pub fn from_folder(name: &str) -> Option<Self> {
        let (number, step) = name.split_once('-')?;
        // The first word that is in the name decides.
        const STAGES: [(&str, &str); 20] = [
            ("lint", "Checking the Verilog"),
            ("yosys", "Synthesis"),
            ("sta", "Timing"),
            ("rcx", "Timing"),
            ("irdrop", "Timing"),
            ("placement", "Placement"),
            ("repairdesign", "Placement"),
            ("cts", "Clock tree"),
            ("streamout", "Writing the layout"),
            ("writelef", "Writing the layout"),
            ("render", "Writing the layout"),
            ("fill", "Writing the layout"),
            ("antenna", "Routing"),
            ("routing", "Routing"),
            ("trdrc", "Routing"),
            ("wire", "Routing"),
            ("drc", "Checking the layout"),
            ("lvs", "Checking the layout"),
            ("xor", "Checking the layout"),
            ("spice", "Checking the layout"),
        ];
        let known = STAGES.iter().find(|(word, _)| step.contains(word));
        let stage = match known {
            Some((_, stage)) => stage,
            None if step.starts_with("checker") || step.starts_with("misc") => {
                "Checking the results"
            }
            None => "Floorplan",
        };
        Some(Self {
            number: number.parse().ok()?,
            stage: (*stage).to_owned(),
        })
    }
}

/// One check of the finished layout. No `count` when it did not run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutCheck {
    pub name: String,
    pub count: Option<u64>,
}

/// What came of a run. It is kept beside the layout as `layout.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutReport {
    /// There is a layout, every check is clean and the timing is met.
    pub ok: bool,
    pub top: String,
    pub pdk: String,
    pub clock: Clock,
    pub utilization: Option<f64>,
    pub die_um: Option<[f64; 2]>,
    /// Logic cells, without the ones that only fill space.
    pub cells: Option<u64>,
    pub cell_area_um2: Option<f64>,
    pub size_um: Option<[f64; 2]>,
    /// Time left at the slowest corner; below 0 the design is too slow for its clock.
    pub setup_slack_ns: Option<f64>,
    /// Below 0 the design does not work at any clock.
    pub hold_slack_ns: Option<f64>,
    pub max_clock_mhz: Option<f64>,
    pub power_w: Option<f64>,
    pub checks: Vec<LayoutCheck>,
    /// The results by kind (`gds`, `def`, `lef`, `netlist`, ...), as file names in the folder.
    pub files: BTreeMap<String, String>,
    /// Mistakes found in the sources.
    pub diagnostics: Vec<Diagnostic>,
    /// What went wrong, in the tools' words.
    pub problems: Vec<String>,
    /// Why the run was stopped early.
    pub stop: Option<String>,
    pub duration_ms: u64,
    /// SHA-256 of the layout as it was written, which tells whether it was edited since.
    pub gds_sha256: Option<String>,
}

impl LayoutReport {
    /// The report for `request` from LibreLane's metrics.
    #[must_use]
    pub fn new(request: &LayoutRequest, metrics: &Value) -> Self {
        let number = |key: &str| {
            let value = metrics.get(key)?;
            let value = value.as_f64().or_else(|| value.as_str()?.parse().ok());
            value.filter(|v| v.is_finite())
        };
        // Counts are small and never negative.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let count = |key: &str| number(key).map(|v| v.max(0.0) as u64);
        let checks = [
            ("Routing", "route__drc_errors"),
            ("Magic DRC", "magic__drc_error__count"),
            ("KLayout DRC", "klayout__drc_error__count"),
            ("LVS", "design__lvs_error__count"),
            ("Antennas", "antenna__violating__nets"),
        ];
        Self {
            top: request.top().to_owned(),
            pdk: request.pdk.clone(),
            clock: request.clock.clone(),
            utilization: request.utilization,
            die_um: request.die_um,
            cells: count("design__instance__count__stdcell")
                .or_else(|| count("design__instance__count")),
            cell_area_um2: number("design__instance__area__stdcell")
                .or_else(|| number("design__instance__area")),
            size_um: metrics["design__die__bbox"].as_str().and_then(|text| {
                let sides: Vec<f64> = text
                    .split_whitespace()
                    .filter_map(|n| n.parse().ok())
                    .collect();
                match sides.as_slice() {
                    [left, bottom, right, top] => Some([right - left, top - bottom]),
                    _ => None,
                }
            }),
            setup_slack_ns: number("timing__setup__ws"),
            hold_slack_ns: number("timing__hold__ws"),
            max_clock_mhz: number("timing__clock__fmax").filter(|_| request.clock.port.is_some()),
            power_w: number("power__total"),
            checks: checks
                .map(|(name, key)| LayoutCheck {
                    name: name.to_owned(),
                    count: count(key),
                })
                .to_vec(),
            ..Self::default()
        }
    }

    /// Whether the clock is met at every corner.
    #[must_use]
    pub fn timing_met(&self) -> bool {
        let late = |slack: Option<f64>| slack.is_some_and(|s| s < 0.0);
        !late(self.setup_slack_ns) && !late(self.hold_slack_ns)
    }

    /// Set [`Self::ok`] from the rest.
    pub fn judge(&mut self) {
        let clean = self.checks.iter().all(|check| check.count == Some(0));
        self.ok =
            self.files.contains_key("gds") && clean && self.timing_met() && self.stop.is_none();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HdlFile, Simulator};

    fn request() -> LayoutRequest {
        let mut design = HdlRequest::new(Simulator::Verilator);
        design.files.push(HdlFile {
            path: "rtl/counter.v".to_owned(),
            text: "module counter(input clk); endmodule".to_owned(),
        });
        design.sources.push("rtl/counter.v".to_owned());
        design.top = Some("counter".to_owned());
        LayoutRequest {
            design,
            pdk: "sky130A".to_owned(),
            pdk_root: "/pdks".to_owned(),
            cell_library: None,
            clock: Clock {
                port: Some("clk".to_owned()),
                period_ns: 10.0,
            },
            utilization: None,
            die_um: None,
            options: BTreeMap::new(),
            out_dir: "/out".to_owned(),
            container: None,
        }
    }

    #[test]
    fn a_small_design_gets_a_die_and_power_grid_that_fit_it() {
        let config = |area| request().config("src", &BTreeMap::new(), area);
        let small = config(Some(366.6));
        assert_eq!(small["DIE_AREA"], json!([0, 0, 70.0, 70.0]));
        assert_eq!(small["PDN_VPITCH"], json!(30.0));
        assert_eq!(small["VERILOG_FILES"], json!(["dir::src/rtl/counter.v"]));
        let large = config(Some(1e6));
        assert!(large.get("DIE_AREA").is_none() && large.get("PDN_VPITCH").is_none());
    }

    #[test]
    fn an_option_that_can_run_a_script_needs_a_trusted_design() {
        let mut request = request();
        assert_eq!(request.validate(), Ok(()));
        let options = &mut request.options;
        options.insert("SYNTH_STRATEGY".to_owned(), json!("DELAY 1"));
        assert_eq!(request.validate(), Ok(()));
        let options = &mut request.options;
        options.insert("PDN_CFG".to_owned(), json!("grid.tcl"));
        assert!(request.validate().is_err());
        request.design.trusted = true;
        assert_eq!(request.validate(), Ok(()));
        "--flow".clone_into(&mut request.pdk);
        assert!(request.validate().is_err());
    }

    #[test]
    fn a_layout_is_only_good_when_every_check_ran_and_the_clock_is_met() {
        let mut metrics = json!({
            "route__drc_errors": 0, "magic__drc_error__count": 0, "klayout__drc_error__count": 0,
            "design__lvs_error__count": 0, "antenna__violating__nets": 0,
            "timing__setup__ws": 5.86, "timing__hold__ws": 0.1,
            "design__die__bbox": "0.0 0.0 70.0 60.0",
        });
        let judged = |metrics: &Value| {
            let mut report = LayoutReport::new(&request(), metrics);
            report
                .files
                .insert("gds".to_owned(), "counter.gds".to_owned());
            report.judge();
            report
        };
        let report = judged(&metrics);
        assert!(report.ok);
        assert_eq!(report.size_um, Some([70.0, 60.0]));
        metrics["timing__setup__ws"] = json!(-0.2);
        assert!(!judged(&metrics).ok, "too slow");
        metrics["timing__setup__ws"] = json!(1);
        metrics["magic__drc_error__count"] = Value::Null;
        assert!(
            !judged(&metrics).ok,
            "a check that did not run is not clean"
        );
    }
}
