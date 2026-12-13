// SPDX-License-Identifier: GPL-3.0-or-later
//! GHDL: imports the VHDL files into a work library, makes the top entity and runs it.
//!
//! GHDL's work library records the absolute paths of the files it analysed, and its `mcode`
//! back end compiles in memory at run time, so there is nothing stable to cache: every run
//! analyses again, which is quick.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use super::{Job, cosim, probe_version, program};
use crate::{
    CosimLibrary, DUMP_STEM, DumpFormat, HdlBackend, HdlError, HdlOutput, HdlRequest, Simulator,
};

/// The work library's folder inside the run folder.
const WORK_DIR: &str = "ferroschem_work";

/// GHDL, found as `ghdl`.
#[derive(Debug, Clone)]
pub struct GhdlBackend {
    pub ghdl: PathBuf,
}

impl Default for GhdlBackend {
    fn default() -> Self {
        Self {
            ghdl: program("GHDL_BIN", "ghdl"),
        }
    }
}

/// `--std=` and `--workdir=`, which every GHDL command needs in the same form.
fn common_args(request: &HdlRequest) -> Vec<OsString> {
    let standard = request.vhdl_standard.as_deref().unwrap_or("08");
    vec![
        format!("--std={standard}").into(),
        format!("--workdir={WORK_DIR}").into(),
    ]
}

fn command(verb: &str, request: &HdlRequest) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![verb.into()];
    args.extend(common_args(request));
    args
}

impl HdlBackend for GhdlBackend {
    fn simulator(&self) -> Simulator {
        Simulator::Ghdl
    }

    fn version(&self) -> Result<String, HdlError> {
        probe_version("GHDL", &self.ghdl, &["--version"], |line| {
            let rest = line.trim().strip_prefix("GHDL ")?;
            rest.split_whitespace().next().map(str::to_owned)
        })
    }

    /// With a top entity, import every file and make the top, which analyses in dependency
    /// order. Without one, analyse the files in the order given.
    fn lint(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        let version = self.version().ok();
        let mut job = Job::start(request, cancel, false)?;
        job.run.write(&format!("{WORK_DIR}/.keep"), b"")?;
        if let Some(top) = &request.top {
            let mut import = command("-i", request);
            import.extend(request.sources.iter().map(OsString::from));
            if job.step("GHDL", &self.ghdl, import)? {
                let mut make = command("-m", request);
                make.push(top.into());
                job.step("GHDL", &self.ghdl, make)?;
            }
        } else {
            let mut analyse = command("-a", request);
            analyse.extend(request.sources.iter().map(OsString::from));
            job.step("GHDL", &self.ghdl, analyse)?;
        }
        job.finish(version, None)
    }

    fn run(&self, request: &HdlRequest, cancel: &AtomicBool) -> Result<HdlOutput, HdlError> {
        let top = request
            .top
            .clone()
            .ok_or_else(|| HdlError::Invalid("a run needs a top entity".into()))?;
        let version = self.version()?;
        let mut job = Job::start(request, cancel, true)?;
        job.run.write(&format!("{WORK_DIR}/.keep"), b"")?;
        let dump_file = format!("{DUMP_STEM}.{}", request.dump.id());

        let mut import = command("-i", request);
        import.extend(request.sources.iter().map(OsString::from));
        if !job.step("GHDL", &self.ghdl, import)? {
            return job.finish(Some(version), None);
        }
        let mut make = command("-m", request);
        make.push(top.clone().into());
        if !job.step("GHDL", &self.ghdl, make)? {
            return job.finish(Some(version), None);
        }
        let mut run = command("-r", request);
        run.push(top.into());
        let flag = match request.dump {
            DumpFormat::Fst => "--fst",
            DumpFormat::Vcd => "--vcd",
        };
        run.push(format!("{flag}={dump_file}").into());
        if let Some(ps) = request.end_time_ps {
            run.push(format!("--stop-time={ps}ps").into());
        }
        job.step("GHDL", &self.ghdl, run)?;
        job.finish(Some(version), Some(&dump_file))
    }

    /// VHDL blocks are built by ngspice's `ghnggen` script (ngspice 44 or later) with a GHDL
    /// that has the LLVM or GCC back end; the `mcode` back end cannot build libraries.
    fn cosim_support(&self) -> Result<String, HdlError> {
        let version = self.version()?;
        let script = cosim::find_script("ghnggen").ok_or_else(|| {
            HdlError::NotSupported(
                "VHDL blocks need ngspice's ghnggen script (ngspice 44 or later)".into(),
            )
        })?;
        Ok(format!("GHDL {version} with {}", script.to_string_lossy()))
    }

    /// `ngspice -b ghnggen -top <entity> <sources>`.
    fn build_cosim(
        &self,
        request: &HdlRequest,
        cancel: &AtomicBool,
    ) -> Result<CosimLibrary, HdlError> {
        let module = cosim::module_of(request)?;
        let script = cosim::find_script("ghnggen").ok_or_else(|| {
            HdlError::NotSupported(
                "VHDL blocks need ngspice's ghnggen script (ngspice 44 or later)".into(),
            )
        })?;
        let versions = format!("{} / ngspice {}", self.version()?, cosim::ngspice_major()?);
        let mut args: Vec<OsString> = vec!["-top".into(), module.into()];
        args.extend(request.sources.iter().map(OsString::from));
        cosim::script_build(
            request,
            cancel,
            "GHDL (ghnggen)",
            &script,
            args,
            &versions,
            None,
        )
    }
}
