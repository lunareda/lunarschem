// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilator: translates the design to C++, builds a program and runs it. The build is the
//! slow part, so the built program is what the cache keeps.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::{Job, cocotb, cosim, define_args, probe_version, program, runner_module, stage};
use crate::{
    CosimLibrary, DUMP_STEM, DumpFormat, HdlBackend, HdlError, HdlFile, HdlOutput, HdlRequest,
    RUNNER_MODULE, Simulator,
};

/// The folder Verilator builds in, inside the run folder.
const BUILD_DIR: &str = "lunarschem_obj";
/// The built program's name, from the wrapper module's name.
const PROGRAM: &str = if cfg!(windows) {
    "Vlunarschem_dump.exe"
} else {
    "Vlunarschem_dump"
};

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
            verilator: program(lunarschem_toolpaths::Tool::Verilator),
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
        if cfg!(windows) {
            // GCC 16 for Windows leaves out part of `std::string` when Verilator's own `-Os` meets
            // C++20, and the program does not link. The last `-O` option counts.
            args.push("-CFLAGS".into());
            args.push("-O2".into());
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
        let program = self.verilator.clone();
        let request = with_build_files(request, &script, &program)?;
        cosim::script_build(
            &request,
            cancel,
            cosim::ScriptBuild {
                tool: "Verilator (vlnggen)",
                script: Path::new(SCRIPT),
                args,
                versions: &versions,
                cache: self.cache.as_deref(),
                // The script calls it by its plain name, which `PATH` need not have: an app opened from a
                // file manager gets a short one, and the settings can name any place.
                alias: Some(cosim::ToolAlias {
                    name: if cfg!(windows) {
                        "verilator_bin"
                    } else {
                        "verilator"
                    },
                    program: &program,
                }),
                helpers: &[],
                port_headers: true,
            },
        )
    }
}

/// ngspice's build script.
const SCRIPT: &str = "vlnggen";
/// The two of ngspice's files that it compiles, as named here. Except on Windows, the script would take this
/// folder for that of ngspice's headers if they had their own names.
const MAIN: &str = if cfg!(windows) {
    "verilator_main.cpp"
} else {
    "block_main.cpp"
};
const SHIM: &str = if cfg!(windows) {
    "verilator_shim.cpp"
} else {
    "block_shim.cpp"
};
/// What a block's library shows to others where libraries share their names (see [`with_own_names`]).
const NAMES: &str = "block_names.map";
/// Where the script names those two files.
const FILES: &str = "$fn_main $fn $argv";

/// `request` with ngspice's build script and the two files it compiles, the faults in them mended.
fn with_build_files(
    request: &HdlRequest,
    script: &Path,
    program: &Path,
) -> Result<HdlRequest, HdlError> {
    let read = |path: &Path| {
        std::fs::read_to_string(path)
            .map_err(|e| HdlError::Run(format!("cannot read {}: {e}", path.display())))
    };
    let source = |name: &str| read(&script.with_file_name("src").join(name));
    let text = read(script)?;
    let text = if cfg!(windows) {
        windows_script(&text, program)?
    } else {
        script_with_own_files(&text)?
    };
    let mut request = request.clone();
    let shared_names = cfg!(all(unix, not(target_os = "macos")));
    let text = if shared_names {
        request.files.push(HdlFile {
            path: NAMES.into(),
            text: "{ global: Cosim_setup; local: *; };\n".into(),
        });
        with_own_names(&text)?
    } else {
        text
    };
    for (path, text) in [
        (SCRIPT, text),
        (MAIN, source("verilator_main.cpp")?),
        (SHIM, mended_shim(&source("verilator_shim.cpp")?)),
    ] {
        request.files.push(HdlFile {
            path: path.into(),
            text,
        });
    }
    Ok(request)
}

/// The script, compiling the files next to it.
fn script_with_own_files(script: &str) -> Result<String, HdlError> {
    if !script.contains(FILES) {
        return Err(HdlError::NotSupported(
            "this ngspice's vlnggen script is not one LunarSchem can run".into(),
        ));
    }
    let object = SHIM.replace(".cpp", ".o");
    Ok(script
        .replace(FILES, &format!("{MAIN} {SHIM} $argv"))
        .replace("shimobj=verilator_shim.o", &format!("shimobj={object}")))
}

/// The script, linking a library that keeps its names to itself. ngspice loads every library with its
/// names open to the others, and all that Verilator makes use the same ones. Where the system looks a
/// name up among all libraries, the second block would run the first one's code: the run ends as if all
/// was well, and the output of the second never changes. ngspice cuts an unquoted option at its comma.
fn with_own_names(script: &str) -> Result<String, HdlError> {
    const LINK: &str = "g++ --shared ";
    if !script.contains(LINK) {
        return Err(HdlError::NotSupported(
            "this ngspice's vlnggen script is not one LunarSchem can run".into(),
        ));
    }
    Ok(script.replace(LINK, &format!("{LINK}\"-Wl,--version-script={NAMES}\" ")))
}

/// What ngspice gives a block, bit by bit, without three faults that lose bits of a bus: up to ngspice
/// 43 a 0 clears all the other bits, a 1 on an `inout` is dropped, and bit 32 and up wrap around.
fn mended_shim(shim: &str) -> String {
    shim.replace("&= (1 <<", "&= ~(1 <<")
        .replace("topp->name | (1 <<", "topp->name |= (1 <<")
        .replace("(1 <<", "(1ULL <<")
}

/// The script for Windows. ngspice there is itself built with another compiler, so its script looks for
/// Verilator in one fixed folder and asks for that compiler. `make` also loses the `\\` of the paths to
/// its two files.
fn windows_script(script: &str, program: &Path) -> Result<String, HdlError> {
    const RUNS: [&str; 2] = [
        "set run_verilator=\"sh -c \\\"verilator\"",
        "set run_verilator=\"perl $vloc\"",
    ];
    const CLOSE: &str = "set run_verilator_close=\"\\\"\"";
    if !RUNS.iter().any(|run| script.contains(run)) {
        return Err(HdlError::NotSupported(
            "this ngspice's vlnggen script is not one LunarSchem can run on Windows".into(),
        ));
    }
    // Its folder is first on `PATH`, so a folder with a space in its name is no problem.
    let name = program
        .file_stem()
        .map_or_else(|| "verilator_bin".into(), |stem| stem.to_string_lossy());
    let run = format!("set run_verilator=\"{name}\"");
    Ok(RUNS
        .iter()
        .fold(script_with_own_files(script)?, |text, old| {
            text.replace(old, &run)
        })
        .replace(CLOSE, "set run_verilator_close=\"\"")
        .replace(" --compiler msvc", ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_faults_that_lose_bits_of_a_bus_are_mended() {
        let old = "topp->name |= (1 << at);\ntopp->name &= (1 << at);\ntopp->name | (1 << at);\n";
        let mended = "topp->name |= (1ULL << at);\ntopp->name &= ~(1ULL << at);\n\
                      topp->name |= (1ULL << at);\n";
        assert_eq!(mended_shim(old), mended);
        let fixed = "topp->name &= ~(1 << at);";
        assert_eq!(mended_shim(fixed), "topp->name &= ~(1ULL << at);");
    }

    #[test]
    fn a_library_can_keep_its_names_to_itself() -> Result<(), HdlError> {
        let named = with_own_names("shell g++ --shared $v_objs -o $soname")?;
        assert!(named.contains(&format!(
            "--shared \"-Wl,--version-script={NAMES}\" $v_objs"
        )));
        assert!(with_own_names("shell ld -o $soname").is_err());
        Ok(())
    }

    #[test]
    fn the_windows_script_runs_the_verilator_that_was_found() -> Result<(), HdlError> {
        let script = "setcs cflags=\"--CFLAGS -fpic --compiler msvc\"\n\
                      set run_verilator=\"perl $vloc\"      // Verilator is a Perl script\n\
                      + $fn_main $fn $argv$run_verilator_close\n";
        assert_eq!(
            windows_script(script, Path::new("tools/verilator_bin.exe"))?,
            format!(
                "setcs cflags=\"--CFLAGS -fpic\"\n\
                 set run_verilator=\"verilator_bin\"      // Verilator is a Perl script\n\
                 + {MAIN} {SHIM} $argv$run_verilator_close\n"
            )
        );
        assert!(windows_script("another script", Path::new("verilator_bin.exe")).is_err());
        Ok(())
    }
}
