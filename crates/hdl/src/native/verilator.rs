// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilator: translates the design to C++, builds a program and runs it. The build is the
//! slow part, so the built program is what the cache keeps.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::{Job, cosim, define_args, probe_version, program, runner_module, stage};
use crate::{
    CosimLibrary, DUMP_STEM, DumpFormat, HdlBackend, HdlError, HdlOutput, HdlRequest,
    RUNNER_MODULE, Simulator,
};

/// The folder Verilator builds in, inside the run folder.
const BUILD_DIR: &str = "ferroschem_obj";
/// The built program's name, from the wrapper module's name.
const PROGRAM: &str = "Vferroschem_dump";

/// Verilator, found as `verilator`. Building needs a C++ compiler and `make` on `PATH`.
#[derive(Debug, Clone)]
pub struct VerilatorBackend {
    pub verilator: PathBuf,
    /// Where built programs are kept; `None` builds every time.
    pub cache: Option<PathBuf>,
}

impl Default for VerilatorBackend {
    fn default() -> Self {
        Self {
            verilator: program(ferroschem_toolpaths::Tool::Verilator),
            cache: None,
        }
    }
}

impl VerilatorBackend {
    /// Options shared by lint and build: the language, the default time unit, include
    /// folders and macros. Warnings are reported but do not stop the build.
    fn common_args(request: &HdlRequest) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            "--timing".into(),
            "--timescale".into(),
            "1ns/1ps".into(),
            "-Wno-fatal".into(),
        ];
        if let Some(language) = match request.standard.as_deref() {
            Some("2001") => Some("1364-2001"),
            Some("2005") => Some("1364-2005"),
            Some("2012") => Some("1800-2012"),
            _ => None,
        } {
            args.push("--default-language".into());
            args.push(language.into());
        }
        for dir in stage::include_dirs(request) {
            args.push(format!("-I{dir}").into());
        }
        for define in define_args(request) {
            args.push(format!("-D{define}").into());
        }
        args
    }
}

impl HdlBackend for VerilatorBackend {
    fn simulator(&self) -> Simulator {
        Simulator::Verilator
    }

    fn version(&self) -> Result<String, HdlError> {
        probe_version("Verilator", &self.verilator, &["--version"], |line| {
            let rest = line.trim().strip_prefix("Verilator ")?;
            rest.split_whitespace().next().map(str::to_owned)
        })
    }

    fn lint(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        let version = self.version().ok();
        let mut job = Job::start(request, cancel, false)?;
        let mut args = Self::common_args(request);
        args.push("--lint-only".into());
        if let Some(top) = &request.top {
            args.push("--top-module".into());
            args.push(top.into());
        }
        args.extend(request.sources.iter().map(OsString::from));
        job.step("Verilator", &self.verilator, args)?;
        job.finish(version, None)
    }

    fn run(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        let top = request
            .top
            .clone()
            .ok_or_else(|| HdlError::Invalid("a run needs a top module".into()))?;
        let version = self.version()?;
        let mut job = Job::start(request, cancel, true)?;
        let dump_file = format!("{DUMP_STEM}.{}", request.dump.id());
        // Verilator takes one top module, so the runner's module wraps the testbench.
        let runner = runner_module(request, &top, &dump_file, true);
        let runner_file = format!("{RUNNER_MODULE}.sv");
        job.run.write(&runner_file, runner.as_bytes())?;

        let trace = match request.dump {
            DumpFormat::Fst => "--trace-fst",
            DumpFormat::Vcd => "--trace",
        };
        let mut args = Self::common_args(request);
        args.extend([
            "--binary".into(),
            "-j".into(),
            "0".into(),
            trace.into(),
            "--top-module".into(),
            RUNNER_MODULE.into(),
            "-Mdir".into(),
            BUILD_DIR.into(),
        ]);
        args.extend(request.sources.iter().map(OsString::from));
        args.push(runner_file.into());

        let arg_text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let key = stage::cache_key(request, &version, &[&arg_text.join("\u{0}"), &runner]);
        let built = job.path().join(BUILD_DIR).join(PROGRAM);
        let restored = stage::cache_get(self.cache.as_deref(), &key, PROGRAM).is_some_and(|from| {
            std::fs::create_dir_all(job.path().join(BUILD_DIR)).is_ok()
                && stage::restore(&from, &job.run, &format!("{BUILD_DIR}/{PROGRAM}"))
        });
        if restored {
            job.cache_hit = true;
        } else {
            if !job.step("Verilator", &self.verilator, args)? {
                return job.finish(Some(version), None);
            }
            stage::cache_put(self.cache.as_deref(), &key, &built, PROGRAM);
        }
        job.step("the Verilator build", &built, Vec::new())?;
        job.finish(Some(version), Some(&dump_file))
    }

    fn cosim_support(&self) -> Result<String, HdlError> {
        let version = self.version()?;
        let script = cosim::find_script("vlnggen").ok_or_else(|| {
            HdlError::NotSupported(
                "Verilator blocks need ngspice's vlnggen script (ngspice 42 or later)".into(),
            )
        })?;
        Ok(format!(
            "Verilator {version} with {}",
            script.to_string_lossy()
        ))
    }

    /// `ngspice -b vlnggen <Verilator options> <sources>`: Verilator translates the module to
    /// C++ and the script builds the library `d_cosim` loads.
    fn build_cosim(
        &self,
        request: &HdlRequest,
        cancel: &AtomicBool,
    ) -> Result<CosimLibrary, HdlError> {
        let module = cosim::module_of(request)?;
        let script = cosim::find_script("vlnggen").ok_or_else(|| {
            HdlError::NotSupported(
                "Verilator blocks need ngspice's vlnggen script (ngspice 42 or later)".into(),
            )
        })?;
        let versions = format!("{} / ngspice {}", self.version()?, cosim::ngspice_major()?);
        let mut args: Vec<OsString> = vec![
            "--top-module".into(),
            module.into(),
            "--timescale".into(),
            "1ns/1ps".into(),
            "-Wno-fatal".into(),
        ];
        let common = Self::common_args(request);
        // `--timing` and the options above are already set; keep the language, includes and macros.
        args.extend(common.into_iter().skip(4));
        args.extend(request.sources.iter().map(OsString::from));
        cosim::script_build(
            request,
            cancel,
            cosim::ScriptBuild {
                tool: "Verilator (vlnggen)",
                script: &script,
                args,
                versions: &versions,
                cache: self.cache.as_deref(),
                alias: None,
                helpers: &[],
                port_headers: true,
            },
        )
    }
}
