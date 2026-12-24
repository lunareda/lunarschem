// SPDX-License-Identifier: GPL-3.0-or-later
//! Icarus Verilog: `iverilog` compiles to a `.vvp` file, `vvp` runs it.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::{Job, cocotb, cosim, define_args, probe_version, program, runner_module, stage};
use crate::{
    CosimLibrary, DUMP_STEM, DumpFormat, HdlBackend, HdlError, HdlLanguage, HdlOutput, HdlRequest,
    RUNNER_MODULE, Simulator,
};

/// Command file holding the default time unit: `iverilog` takes `+timescale+` only there.
const COMMAND_FILE: &str = "ferroschem_iverilog.cmd";
const COMPILED: &str = "ferroschem_sim.vvp";

/// Icarus Verilog, found as `iverilog` and `vvp`.
#[derive(Debug, Clone)]
pub struct IcarusBackend {
    pub iverilog: PathBuf,
    pub vvp: PathBuf,
    /// Where compiled designs are kept; `None` compiles every time.
    pub cache: Option<PathBuf>,
}

impl Default for IcarusBackend {
    fn default() -> Self {
        Self {
            iverilog: program(ferroschem_toolpaths::Tool::Iverilog),
            vvp: program(ferroschem_toolpaths::Tool::Vvp),
            cache: None,
        }
    }
}

impl IcarusBackend {
    /// Options shared by lint and compile: the standard, the default time unit (phase 0:
    /// without one, delays count in seconds), include folders and macros.
    fn common_args(job: &Job<'_>) -> Result<Vec<OsString>, HdlError> {
        let request = job.request;
        job.run.write(COMMAND_FILE, b"+timescale+1ns/1ps\n")?;
        let any_sv = request
            .sources
            .iter()
            .any(|s| HdlLanguage::from_path(s) == Some(HdlLanguage::SystemVerilog));
        let standard = match request.standard.as_deref() {
            Some("2001") => "-g2001",
            Some("2005") if !any_sv => "-g2005",
            None if !any_sv => "-g2005",
            _ => "-g2012",
        };
        let mut args: Vec<OsString> = vec![standard.into(), "-c".into(), COMMAND_FILE.into()];
        for dir in stage::include_dirs(request) {
            args.push("-I".into());
            args.push(dir.into());
        }
        for define in define_args(request) {
            args.push(format!("-D{define}").into());
        }
        Ok(args)
    }
}

impl HdlBackend for IcarusBackend {
    fn simulator(&self) -> Simulator {
        Simulator::Icarus
    }

    fn version(&self) -> Result<String, HdlError> {
        probe_version("Icarus Verilog", &self.iverilog, &["-V"], |line| {
            let rest = line.trim().strip_prefix("Icarus Verilog version ")?;
            rest.split_whitespace().next().map(str::to_owned)
        })
    }

    fn lint(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        let version = self.version().ok();
        let mut job = Job::start(request, cancel, false)?;
        let mut args = Self::common_args(&job)?;
        args.extend(["-t".into(), "null".into()]);
        if let Some(top) = &request.top {
            args.extend(["-s".into(), top.into()]);
        }
        args.extend(request.sources.iter().map(OsString::from));
        job.step("Icarus Verilog", &self.iverilog, args)?;
        job.finish(version, None)
    }

    fn run(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        if request.python_test.is_some() {
            return cocotb::run(request, cancel);
        }
        let top = request
            .top
            .clone()
            .ok_or_else(|| HdlError::Invalid("a run needs a top module".into()))?;
        let version = self.version()?;
        let mut job = Job::start(request, cancel, true)?;
        let dump_file = format!("{DUMP_STEM}.{}", request.dump.id());
        let runner = runner_module(request, &top, &dump_file, false);
        let runner_file = format!("{RUNNER_MODULE}.v");
        job.run.write(&runner_file, runner.as_bytes())?;

        let mut args = Self::common_args(&job)?;
        args.extend([
            "-o".into(),
            COMPILED.into(),
            "-s".into(),
            top.clone().into(),
            "-s".into(),
            RUNNER_MODULE.into(),
        ]);
        args.extend(request.sources.iter().map(OsString::from));
        args.push(runner_file.into());

        let arg_text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let key = stage::cache_key(request, &version, &[&arg_text.join("\u{0}"), &runner]);
        let restored = stage::cache_get(self.cache.as_deref(), &key, COMPILED)
            .is_some_and(|from| stage::restore(&from, &job.run, COMPILED));
        if restored {
            job.cache_hit = true;
        } else {
            if !job.step("Icarus Verilog", &self.iverilog, args)? {
                return job.finish(Some(version), None);
            }
            stage::cache_put(
                self.cache.as_deref(),
                &key,
                &job.path().join(COMPILED),
                COMPILED,
            );
        }

        let format_flag = match request.dump {
            DumpFormat::Fst => "-fst",
            DumpFormat::Vcd => "-vcd",
        };
        // `-n`: `$stop` ends the run instead of waiting for keyboard input.
        let run_args: Vec<OsString> = vec!["-n".into(), COMPILED.into(), format_flag.into()];
        job.step("Icarus Verilog (vvp)", &self.vvp, run_args)?;
        job.finish(Some(version), Some(&dump_file))
    }

    /// Icarus blocks run inside ngspice through its `ivlng` library, which needs ngspice 43
    /// or later (for the model's `sim_args`).
    fn cosim_support(&self) -> Result<String, HdlError> {
        let version = self.version()?;
        let lib = cosim::find_library("ivlng").ok_or_else(|| {
            HdlError::NotSupported(
                "Icarus blocks need ngspice's ivlng library (ngspice 43 or later, built with Icarus support)"
                    .into(),
            )
        })?;
        let major = cosim::ngspice_major()?;
        if major < 43 {
            return Err(HdlError::NotSupported(format!(
                "Icarus blocks need ngspice 43 or later; this is ngspice {major}"
            )));
        }
        Ok(format!(
            "Icarus Verilog {version} with {}",
            lib.to_string_lossy()
        ))
    }

    /// Compile the module to a `.vvp` file that `ivlng` loads.
    fn build_cosim(
        &self,
        request: &HdlRequest,
        cancel: &AtomicBool,
    ) -> Result<CosimLibrary, HdlError> {
        let module = cosim::module_of(request)?;
        self.cosim_support()?;
        let lib = cosim::find_library("ivlng").ok_or_else(|| {
            HdlError::NotSupported("ngspice's ivlng library was not found".into())
        })?;
        let lib_text = cosim::model_path(&lib)?;
        let version = self.version()?;
        let name = format!("{module}.vvp");
        let mut job = Job::start(request, cancel, false)?;
        let mut args = Self::common_args(&job)?;
        args.extend([
            "-o".into(),
            name.clone().into(),
            "-s".into(),
            module.clone().into(),
        ]);
        args.extend(request.sources.iter().map(OsString::from));
        let arg_text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let key = stage::cache_key(request, &version, &["cosim", &arg_text.join("\u{0}")]);
        let cache_dir = cosim::cosim_cache(self.cache.as_deref());
        let (path, cache_hit) = match stage::cache_get(Some(&cache_dir), &key, &name) {
            Some(hit) => (hit, true),
            None => {
                if !job.step("Icarus Verilog", &self.iverilog, args)? {
                    return Err(HdlError::Run(format!(
                        "Icarus Verilog could not compile `{module}`:\n{}",
                        job.log()
                    )));
                }
                stage::cache_put(Some(&cache_dir), &key, &job.path().join(&name), &name);
                (cache_dir.join(&key).join(&name), false)
            }
        };
        if !path.is_file() {
            return Err(HdlError::Run(format!(
                "cannot keep the compiled `{module}` in {}",
                cache_dir.display()
            )));
        }
        let vvp_text = cosim::model_path(&path)?;
        Ok(CosimLibrary {
            module,
            simulator: request.simulator,
            model_params: format!("simulation=\"{lib_text}\" sim_args=[\"{vvp_text}\"]"),
            files: vec![lib_text, vvp_text],
            cache_hit,
            log: job.log().to_owned(),
            ports: None,
            reversed_bits: [false; 3],
        })
    }
}
