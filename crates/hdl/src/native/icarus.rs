// SPDX-License-Identifier: GPL-3.0-or-later
//! Icarus Verilog: `iverilog` compiles to a `.vvp` file, `vvp` runs it.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};

use super::{Job, cocotb, cosim, define_args, probe_version, program, runner_module, stage};
use crate::{
    CosimLibrary, DUMP_STEM, DumpFormat, HdlBackend, HdlError, HdlLanguage, HdlOutput, HdlRequest,
    RUNNER_MODULE, Simulator,
};

/// Command file holding the default time unit: `iverilog` takes `+timescale+` only there.
const COMMAND_FILE: &str = "lunarschem_iverilog.cmd";
const COMPILED: &str = "lunarschem_sim.vvp";
/// Icarus's library, which the system may find by this name when it is not beside the program.
const LIBVVP: &str = "libvvp";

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
            iverilog: program(lunarschem_toolpaths::Tool::Iverilog),
            vvp: program(lunarschem_toolpaths::Tool::Vvp),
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
        self.check_blocks_run(&lib)?;
        Ok(format!(
            "Icarus Verilog {version} with {}",
            lib.to_string_lossy()
        ))
    }

    fn build_cosim(
        &self,
        request: &HdlRequest,
        cancel: &AtomicBool,
    ) -> Result<CosimLibrary, HdlError> {
        self.cosim_support()?;
        self.compile_block(request, cancel)
    }
}

/// Block of the check: its output is high as long as it runs, since its input is held low.
const CHECK_V: &str = "module lunar_check(input i, output o);\n  assign o = ~i;\nendmodule\n";

fn check_deck(model_params: &str) -> String {
    format!(
        "* LunarSchem check that Icarus blocks run in ngspice\n\
vin in 0 0\n\
aadc [in] [i] lunar_adc\n\
.model lunar_adc adc_bridge(in_low=0.4 in_high=0.6)\n\
ablock [i] [o] lunar_block\n\
.model lunar_block d_cosim {model_params}\n\
adac [o] [out] lunar_dac\n\
.model lunar_dac dac_bridge(out_low=0 out_high=1 t_rise=0.1n t_fall=0.1n)\n\
.tran 0.1n 20n\n\
.meas tran lunar_check_out find v(out) at=18n\n\
.end\n"
    )
}

/// Reads the check run's log. A package can hold an `ivlng` built without its code: the run then
/// ends well and the block's output stays at 0. Others lack Icarus's `libvvp`, which stops the run.
fn check_answer(log: &str) -> Result<(), String> {
    let why = match cosim::measured(log, "lunar_check_out") {
        Some(v) if v > 0.5 => return Ok(()),
        _ if log.contains("libvvp") => {
            "ngspice cannot load Icarus's `libvvp` library, which this Icarus Verilog may have been built without. Install Verilator, or an Icarus built with `--enable-libvvp`"
        }
        _ => "a small check block gave no output, so ngspice's `ivlng` library does not work here",
    };
    Err(format!(
        "Verilog blocks inside an analog run cannot use Icarus here: {why}. Verilog testbench runs still work with it"
    ))
}

/// Each `iverilog` and `ivlng` library checked so far.
type Checked = BTreeMap<(PathBuf, PathBuf), Result<(), String>>;

impl IcarusBackend {
    /// Whether a block really runs: builds a small one and runs it in ngspice, once per program and
    /// library.
    fn check_blocks_run(&self, lib: &Path) -> Result<(), HdlError> {
        static SEEN: OnceLock<Mutex<Checked>> = OnceLock::new();
        let seen = SEEN.get_or_init(|| Mutex::new(BTreeMap::new()));
        let key = (self.iverilog.clone(), lib.to_path_buf());
        let known = seen.lock().ok().and_then(|m| m.get(&key).cloned());
        let answer = match known {
            Some(answer) => answer,
            None => {
                let mut request = HdlRequest::new(Simulator::Icarus);
                request.files = vec![crate::HdlFile {
                    path: "lunar_check.v".into(),
                    text: CHECK_V.into(),
                }];
                request.sources = vec!["lunar_check.v".into()];
                request.top = Some("lunar_check".into());
                let block = self.compile_block(&request, &AtomicBool::new(false))?;
                let answer = check_answer(&cosim::run_check(
                    &check_deck(&block.model_params),
                    &block.files,
                )?);
                if let Ok(mut m) = seen.lock() {
                    m.insert(key, answer.clone());
                }
                answer
            }
        };
        answer.map_err(HdlError::NotSupported)
    }

    /// Compile the module to a `.vvp` file that `ivlng` loads.
    fn compile_block(
        &self,
        request: &HdlRequest,
        cancel: &AtomicBool,
    ) -> Result<CosimLibrary, HdlError> {
        let module = cosim::module_of(request)?;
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
        let mut model_params = format!("simulation=\"{lib_text}\" sim_args=[\"{vvp_text}\"]");
        let mut files = vec![lib_text, vvp_text];
        // Without its path, `ivlng` looks for this file where ngspice was built.
        let vpi = lib.with_extension("vpi");
        if vpi.is_file() {
            let mut vpi_text = cosim::model_path(&vpi)?;
            if cfg!(windows) {
                // Icarus takes a name without `/` for one it has to look for.
                vpi_text = vpi_text.replace('\\', "/");
            }
            // On Windows it is a `.dll` in the program's own folder, which is found by name.
            let mut programs = [&self.iverilog, &self.vvp]
                .into_iter()
                .filter(|_| cfg!(unix));
            let beside = programs.find_map(|program| cosim::library_beside(program, LIBVVP));
            let vvp = match beside {
                Some(path) => cosim::model_path(&path)?,
                None => LIBVVP.to_owned(),
            };
            model_params.push_str(&format!(" lib_args=[\"{vvp}\" \"{vpi_text}\"]"));
            files.extend([vvp, vpi_text]);
        }
        Ok(CosimLibrary {
            module,
            simulator: request.simulator,
            model_params,
            files,
            cache_hit,
            log: job.log().to_owned(),
            note: String::new(),
            ports: None,
            reversed_bits: [false; 3],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ubuntu 26.04's packages: ngspice's `ivlng` was empty, so a block's output stayed at 0 without
    /// a word, and Icarus came without `libvvp`. Both were taken for working, instead of Verilator.
    #[test]
    fn icarus_is_refused_when_its_check_block_does_not_run() {
        assert_eq!(
            check_answer("lunar_check_out     =  1.000000e+00\n"),
            Ok(())
        );
        assert!(check_answer("lunar_check_out     =  0.000000e+00\n").is_err());
        let missing = check_answer("cannot open shared library libvvp: no such file\n");
        assert!(missing.is_err_and(|e| e.contains("libvvp")));
    }
}
