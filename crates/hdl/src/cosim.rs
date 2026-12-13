// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL blocks inside an analog run.
//!
//! ngspice's `d_cosim` model loads a compiled design and steps it with the analog solution.
//! A [`CosimJob`] says which module to compile and from which files; a backend that can build
//! one returns a [`CosimLibrary`] whose `model_params` go into the `d_cosim` model line. Which
//! simulator builds a block follows [`cosim_candidates`]: for Verilog, Icarus through ngspice's
//! `ivlng` library (the project's default simulator), then Verilator through ngspice's
//! `vlnggen` script; for VHDL, GHDL through ngspice's `ghnggen` script.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use crate::{HdlBackend, HdlError, HdlLanguage, HdlRequest, Simulator};

/// One block to build for a mixed-signal run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CosimJob {
    pub module: String,
    pub language: HdlLanguage,
    /// The files and options; `top` is the module, `simulator` is replaced by the one chosen.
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
}

/// The simulators that may build a block in `language`, in the order they are tried.
#[must_use]
pub fn cosim_candidates(language: HdlLanguage) -> &'static [Simulator] {
    match language {
        HdlLanguage::Vhdl => &[Simulator::Ghdl],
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
    for simulator in cosim_candidates(job.language) {
        let Some(backend) = backends.iter().find(|b| b.simulator() == *simulator) else {
            missing.push(format!("{} is not set up", simulator.id()));
            continue;
        };
        match backend.cosim_support() {
            Ok(_) => {
                let mut request = job.request.clone();
                request.simulator = *simulator;
                request.top = Some(job.module.clone());
                return backend.build_cosim(&request, cancel);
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
    fn verilog_tries_icarus_then_verilator() -> Result<(), HdlError> {
        let cancel = AtomicBool::new(false);
        let both: Vec<Arc<dyn HdlBackend>> = vec![
            Arc::new(Fake(Simulator::Icarus, true)),
            Arc::new(Fake(Simulator::Verilator, true)),
        ];
        let built = build_cosim(&both, &job(HdlLanguage::Verilog), &cancel)?;
        assert_eq!(built.simulator, Simulator::Icarus);
        assert_eq!(built.module, "counter");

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
