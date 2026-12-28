// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL blocks inside an analog run.
//!
//! ngspice's `d_cosim` model loads a compiled design and steps it with the analog solution.
//! A [`CosimJob`] says which module to compile and from which files; a backend that can build
//! one returns a [`CosimLibrary`] whose `model_params` go into the `d_cosim` model line. Which
//! simulator builds a block follows [`cosim_candidates`]: for Verilog, the one the request names,
//! then the other of Icarus through ngspice's `ivlng` library (the default) and Verilator through
//! ngspice's `vlnggen` script; for VHDL, GHDL through ngspice's `ghnggen` script.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::{HdlBackend, HdlError, HdlLanguage, HdlRequest, Simulator};

/// One block to build for a mixed-signal run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosimJob {
    pub module: String,
    pub language: HdlLanguage,
    /// The files and options; `top` is the module, `simulator` is the one to try first.
    pub request: HdlRequest,
}

/// A built block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosimLibrary {
    pub module: String,
    pub simulator: Simulator,
    /// The `d_cosim` model parameters, such as `simulation="/cache/counter.so"`.
    pub model_params: String,
    /// The files ngspice loads, by absolute path.
    pub files: Vec<String>,
    pub cache_hit: bool,
    pub log: String,
    /// The order the block's simulator binds `d_cosim` ports in, when it is not the order the
    /// ports are declared in. Verilator's binding follows the headers it generates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<CosimPorts>,
    /// Whether the block's simulator takes each multi-bit input, output and inout port low bit
    /// first, where LunarSchem writes buses high bit first. Some GHDL builds do, and which ones
    /// is found by running a small check block.
    #[serde(default, skip_serializing_if = "plain_bit_order")]
    pub reversed_bits: [bool; 3],
}

fn plain_bit_order(reversed: &[bool; 3]) -> bool {
    !reversed.iter().any(|b| *b)
}

/// One port of a built block, as its simulator binds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosimPort {
    pub name: String,
    /// Bits, at least 1.
    pub width: u32,
}

/// The ports of a built block in the order its simulator binds them, by direction.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CosimPorts {
    pub inputs: Vec<CosimPort>,
    pub outputs: Vec<CosimPort>,
    pub inouts: Vec<CosimPort>,
}

/// Most ports one block may report.
pub const MAX_COSIM_PORTS: usize = 4096;

/// Most bits one port may report.
pub const MAX_COSIM_PORT_WIDTH: u32 = 65_536;

impl CosimPorts {
    /// The ports Verilator lists in one of the headers it generates for ngspice (`inputs.h`,
    /// `outputs.h`, `inouts.h`): one `VL_DATA(size,name,msb,lsb)` line per port.
    ///
    /// # Errors
    /// A line that does not read as a port, or more ports or bits than the limits.
    pub fn parse_verilator_header(text: &str) -> Result<Vec<CosimPort>, HdlError> {
        let mut ports = Vec::new();
        for line in text.lines().map(str::trim) {
            let Some(rest) = line.strip_prefix("VL_DATA(") else {
                continue;
            };
            let bad = || HdlError::Run(format!("Verilator wrote an unreadable port line `{line}`"));
            let inner = rest.strip_suffix(')').ok_or_else(bad)?;
            let fields: Vec<&str> = inner.split(',').map(str::trim).collect();
            let [_size, name, msb, lsb] = fields.as_slice() else {
                return Err(bad());
            };
            let msb: i64 = msb.parse().map_err(|_| bad())?;
            let lsb: i64 = lsb.parse().map_err(|_| bad())?;
            let width = u32::try_from(msb.abs_diff(lsb).saturating_add(1))
                .ok()
                .filter(|w| *w <= MAX_COSIM_PORT_WIDTH)
                .ok_or_else(bad)?;
            if name.is_empty() || name.chars().any(char::is_whitespace) {
                return Err(bad());
            }
            ports.push(CosimPort {
                name: (*name).to_owned(),
                width,
            });
            if ports.len() > MAX_COSIM_PORTS {
                return Err(HdlError::Run(format!(
                    "the block has more than {MAX_COSIM_PORTS} ports"
                )));
            }
        }
        Ok(ports)
    }

    /// The ports as kept beside a built block: one `in|out|inout <name> <width>` line each.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (word, list) in [
            ("in", &self.inputs),
            ("out", &self.outputs),
            ("inout", &self.inouts),
        ] {
            for port in list {
                out.push_str(&format!("{word} {} {}\n", port.name, port.width));
            }
        }
        out
    }

    /// Read back what [`CosimPorts::to_text`] wrote.
    ///
    /// # Errors
    /// A line that does not read as a port.
    pub fn from_text(text: &str) -> Result<Self, HdlError> {
        let mut ports = Self::default();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let bad = || HdlError::Run(format!("unreadable kept port line `{line}`"));
            let mut words = line.split_whitespace();
            let (Some(word), Some(name), Some(width), None) =
                (words.next(), words.next(), words.next(), words.next())
            else {
                return Err(bad());
            };
            let width: u32 = width
                .parse()
                .ok()
                .filter(|w| (1..=MAX_COSIM_PORT_WIDTH).contains(w))
                .ok_or_else(bad)?;
            let list = match word {
                "in" => &mut ports.inputs,
                "out" => &mut ports.outputs,
                "inout" => &mut ports.inouts,
                _ => return Err(bad()),
            };
            list.push(CosimPort {
                name: name.to_owned(),
                width,
            });
            if ports.inputs.len() + ports.outputs.len() + ports.inouts.len() > MAX_COSIM_PORTS {
                return Err(bad());
            }
        }
        Ok(ports)
    }
}

/// Time limit of a block's build when its request gives none. Verilator compiles C++ for it, which takes
/// longer than a minute on a small or busy computer.
const BUILD_TIMEOUT_MS: u64 = 10 * 60_000;

/// The simulators that may build a block in `language`, in the order they are tried when `preferred`
/// is asked for. One that cannot build blocks in `language` changes nothing.
#[must_use]
pub fn cosim_candidates(language: HdlLanguage, preferred: Simulator) -> &'static [Simulator] {
    match (language, preferred) {
        (HdlLanguage::Vhdl, _) => &[Simulator::Ghdl],
        (_, Simulator::Verilator) => &[Simulator::Verilator, Simulator::Icarus],
        _ => &[Simulator::Icarus, Simulator::Verilator],
    }
}

/// Build `job` with the first backend among `backends` that can, in [`cosim_candidates`]
/// order. When none can, the error says what each one is missing.
///
/// # Errors
/// No backend can build blocks, or the build failed.
pub fn build_cosim(
    backends: &[Arc<dyn HdlBackend>],
    job: &CosimJob,
    cancel: &AtomicBool,
) -> Result<CosimLibrary, HdlError> {
    let mut missing: Vec<String> = Vec::new();
    for simulator in cosim_candidates(job.language, job.request.simulator) {
        let Some(backend) = backends.iter().find(|b| b.simulator() == *simulator) else {
            missing.push(format!("{} is not set up", simulator.id()));
            continue;
        };
        match backend.cosim_support() {
            Ok(_) => {
                let mut request = job.request.clone();
                request.simulator = *simulator;
                request.top = Some(job.module.clone());
                if request.timeout_ms == 0 {
                    request.timeout_ms = BUILD_TIMEOUT_MS;
                }
                let built = backend.build_cosim(&request, cancel);
                if missing.is_empty() || cancel.load(Ordering::Relaxed) {
                    return built;
                }
                // Why this one is at work, which the user may not have asked for.
                return built.map_err(|e| {
                    HdlError::Run(format!(
                        "{e}\n{} was used for this block, because another simulator cannot build it here: {}",
                        simulator.id(),
                        missing.join("; ")
                    ))
                });
            }
            Err(e) => missing.push(e.to_string()),
        }
    }
    Err(HdlError::NotSupported(format!(
        "no simulator can build `{}` for a mixed analog and digital run: {}",
        job.module,
        missing.join("; ")
    )))
}

#[cfg(test)]
mod tests {
    #[test]
    fn verilator_headers_give_the_binding_order() -> Result<(), HdlError> {
        let text = "/* Generated code: do not edit. */\nVL_DATA(8,fb,0,0)\nVL_DATA(8,up,0,0)\n\
                    VL_DATA(8,code,5,0)\n";
        let ports = CosimPorts::parse_verilator_header(text)?;
        let seen: Vec<(&str, u32)> = ports.iter().map(|p| (p.name.as_str(), p.width)).collect();
        assert_eq!(seen, vec![("fb", 1), ("up", 1), ("code", 6)]);
        assert!(CosimPorts::parse_verilator_header("VL_DATA(8,fb,x,0)").is_err());
        assert!(CosimPorts::parse_verilator_header("VL_DATA(8,fb,0)").is_err());
        Ok(())
    }

    #[test]
    fn kept_ports_read_back_as_written() -> Result<(), HdlError> {
        let port = |name: &str, width| CosimPort {
            name: name.into(),
            width,
        };
        let ports = CosimPorts {
            inputs: vec![port("refclk", 1), port("vco", 1)],
            outputs: vec![port("fb", 1), port("code", 6)],
            inouts: vec![port("pad", 1)],
        };
        assert_eq!(CosimPorts::from_text(&ports.to_text())?, ports);
        assert!(CosimPorts::from_text("in clk 0").is_err());
        assert!(CosimPorts::from_text("sideways clk 1").is_err());
        Ok(())
    }

    use super::*;
    use crate::{HdlOutput, HdlRequest};

    #[derive(Debug)]
    struct Fake(Simulator, bool);

    impl HdlBackend for Fake {
        fn simulator(&self) -> Simulator {
            self.0
        }
        fn version(&self) -> Result<String, HdlError> {
            Ok("1".into())
        }
        fn lint(&self, _: &HdlRequest, _: &AtomicBool) -> Result<HdlOutput, HdlError> {
            Ok(HdlOutput::default())
        }
        fn run(&self, _: &HdlRequest, _: &AtomicBool) -> Result<HdlOutput, HdlError> {
            Ok(HdlOutput::default())
        }
        fn cosim_support(&self) -> Result<String, HdlError> {
            if self.1 {
                Ok("ready".into())
            } else {
                Err(HdlError::NotSupported(format!("{} lacks it", self.0.id())))
            }
        }
        fn build_cosim(
            &self,
            request: &HdlRequest,
            _: &AtomicBool,
        ) -> Result<CosimLibrary, HdlError> {
            Ok(CosimLibrary {
                module: request.top.clone().unwrap_or_default(),
                simulator: request.simulator,
                model_params: String::new(),
                files: Vec::new(),
                cache_hit: false,
                log: String::new(),
                ports: None,
                reversed_bits: [false; 3],
            })
        }
    }

    fn job(language: HdlLanguage) -> CosimJob {
        CosimJob {
            module: "counter".into(),
            language,
            request: HdlRequest::new(Simulator::Icarus),
        }
    }

    #[test]
    fn verilog_tries_the_simulator_asked_for_first() -> Result<(), HdlError> {
        let cancel = AtomicBool::new(false);
        let both: Vec<Arc<dyn HdlBackend>> = vec![
            Arc::new(Fake(Simulator::Icarus, true)),
            Arc::new(Fake(Simulator::Verilator, true)),
        ];
        let built = build_cosim(&both, &job(HdlLanguage::Verilog), &cancel)?;
        assert_eq!(built.simulator, Simulator::Icarus);
        assert_eq!(built.module, "counter");

        let mut asked = job(HdlLanguage::Verilog);
        asked.request.simulator = Simulator::Verilator;
        let built = build_cosim(&both, &asked, &cancel)?;
        assert_eq!(built.simulator, Simulator::Verilator);

        let no_icarus: Vec<Arc<dyn HdlBackend>> = vec![
            Arc::new(Fake(Simulator::Icarus, false)),
            Arc::new(Fake(Simulator::Verilator, true)),
        ];
        let built = build_cosim(&no_icarus, &job(HdlLanguage::Verilog), &cancel)?;
        assert_eq!(built.simulator, Simulator::Verilator);
        Ok(())
    }

    #[test]
    fn a_block_nobody_can_build_says_why() {
        let cancel = AtomicBool::new(false);
        let none: Vec<Arc<dyn HdlBackend>> = vec![Arc::new(Fake(Simulator::Verilator, false))];
        let err = build_cosim(&none, &job(HdlLanguage::Verilog), &cancel)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(err.contains("verilator lacks it"), "{err}");
        assert!(err.contains("icarus is not set up"), "{err}");
        let vhdl = build_cosim(&none, &job(HdlLanguage::Vhdl), &cancel)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(vhdl.contains("ghdl is not set up"), "{vhdl}");
    }
}
