// SPDX-License-Identifier: GPL-3.0-or-later
//! Building Verilog and VHDL blocks for ngspice's `d_cosim` model.
//!
//! Verilator and GHDL blocks are built by scripts that ship with ngspice (`vlnggen`,
//! `ghnggen`), run as `ngspice -b <script> <arguments>`; Icarus blocks are compiled to a `.vvp`
//! file that ngspice's `ivlng` library loads. Built files are kept in the compile cache, keyed by
//! the tools' versions, the options and every staged file, and ngspice loads them from there.
//! ngspice reads its own options until the script's name only when `POSIXLY_CORRECT` is set, so
//! every script step sets it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use lunarschem_files::plain_names;

use super::{Job, Limits, RunDir, probe_version, program, run_step, stage};
use crate::{CosimLibrary, CosimPort, CosimPorts, HdlError, HdlRequest};

/// Environment for `ngspice -b <script> ...` steps.
pub(crate) const SCRIPT_ENV: &[(&str, &str)] = &[("POSIXLY_CORRECT", "1")];

/// The ngspice program, as the analog runner finds it.
pub(crate) fn ngspice() -> PathBuf {
    program(lunarschem_toolpaths::Tool::Ngspice)
}

/// ngspice's major version, such as 42.
pub(crate) fn ngspice_major() -> Result<u32, HdlError> {
    let text = probe_version("ngspice", &ngspice(), &["-v"], |line| {
        let at = line.find("ngspice-")?;
        let rest = line.get(at + "ngspice-".len()..)?;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        (!digits.is_empty()).then_some(digits)
    })?;
    text.parse()
        .map_err(|_| HdlError::Run(format!("ngspice reported an unreadable version `{text}`")))
}

pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    lunarschem_toolpaths::search::find_program(name, &lunarschem_toolpaths::extra_dirs())
}

/// Install folders that may hold ngspice's scripts and libraries: those of the ngspice found,
/// then the usual install folders.
fn prefixes() -> Vec<PathBuf> {
    let program = ngspice();
    let found = if program.is_absolute() {
        Some(program)
    } else {
        program.to_str().and_then(on_path)
    };
    let mut out = found.as_deref().map(install_prefixes).unwrap_or_default();
    for fixed in ["/usr", "/usr/local", "/opt/homebrew", "/opt/local"] {
        let p = PathBuf::from(fixed);
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// The install folders (`bin/..`) of `program`: beside it as found, then beside each link it
/// leads through and beside the real file. A link such as `~/.local/bin/ngspice` can have a
/// rebuilt library in `~/.local/lib` while the scripts stay with the real install, so every
/// file is looked for in each folder in turn and taken from the first that has it.
fn install_prefixes(program: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for place in lunarschem_files::link_chain(program) {
        if let Some(prefix) = place.parent().and_then(Path::parent)
            && !out.iter().any(|p| p == prefix)
        {
            out.push(prefix.to_path_buf());
        }
    }
    out
}

/// One of ngspice's scripts, such as `vlnggen`: from `LUNARSCHEM_NGSPICE_SCRIPTS`, else from
/// the `share/ngspice/scripts` folder of the first ngspice install that has it.
pub(crate) fn find_script(name: &str) -> Option<PathBuf> {
    if let Some(dir) = set_by_user(lunarschem_toolpaths::Tool::NgspiceScripts) {
        let p = dir.join(name);
        return p.is_file().then_some(p);
    }
    script_in(&prefixes(), name)
}

/// The folder for `tool` when it was named (a setting, an environment variable) or bundled. A
/// folder found automatically is not used here: each file is looked for in every install in
/// turn instead, since a rebuilt library can sit apart from the code models.
fn set_by_user(tool: lunarschem_toolpaths::Tool) -> Option<PathBuf> {
    lunarschem_toolpaths::resolve(tool)
        .filter(|r| r.source != lunarschem_toolpaths::Source::Auto)
        .map(|r| r.path)
}

fn script_in(prefixes: &[PathBuf], name: &str) -> Option<PathBuf> {
    prefixes
        .iter()
        .map(|p| p.join("share").join("ngspice").join("scripts").join(name))
        .find(|p| p.is_file())
}

/// One of ngspice's libraries, such as `ivlng`: from `LUNARSCHEM_NGSPICE_LIBS`, else from the
/// folders where the first ngspice install that has it keeps its code models.
pub(crate) fn find_library(stem: &str) -> Option<PathBuf> {
    match set_by_user(lunarschem_toolpaths::Tool::NgspiceLibs) {
        Some(dir) => library_in_dirs(&[dir], stem),
        None => library_in(&prefixes(), stem),
    }
}

/// The folders for libraries of each install in `prefixes`.
fn library_dirs(prefixes: &[PathBuf]) -> impl Iterator<Item = PathBuf> + '_ {
    prefixes.iter().flat_map(|p| {
        [
            p.join("lib"),
            p.join("lib64"),
            p.join("lib").join("x86_64-linux-gnu"),
            p.join("lib").join("aarch64-linux-gnu"),
        ]
    })
}

fn library_in(prefixes: &[PathBuf], stem: &str) -> Option<PathBuf> {
    let dirs: Vec<PathBuf> = library_dirs(prefixes).map(|d| d.join("ngspice")).collect();
    library_in_dirs(&dirs, stem)
}

/// The library `stem` in the install that `program` belongs to. The system looks for libraries by their
/// name only in its own folders, which leaves out those of a package manager.
pub(crate) fn library_beside(program: &Path, stem: &str) -> Option<PathBuf> {
    let program = if program.is_absolute() {
        program.to_path_buf()
    } else {
        on_path(program.to_str()?)?
    };
    let dirs: Vec<PathBuf> = library_dirs(&install_prefixes(&program)).collect();
    library_in_dirs(&dirs, stem)
}

fn library_in_dirs(dirs: &[PathBuf], stem: &str) -> Option<PathBuf> {
    let names = [
        format!("{stem}.so"),
        format!("{stem}.dylib"),
        format!("{stem}.dll"),
        format!("{stem}.DLL"),
    ];
    dirs.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

/// The shared library a script left in `dir`.
fn built_library(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .find(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "so" | "dll" | "dylib"))
        })
}

/// This platform's file name for a block's library.
fn library_name(module: &str) -> String {
    if cfg!(windows) {
        format!("{module}.dll")
    } else if cfg!(target_os = "macos") {
        format!("{module}.dylib")
    } else {
        format!("{module}.so")
    }
}

/// Where built blocks are kept.
pub(crate) fn cosim_cache(cache: Option<&Path>) -> PathBuf {
    cache
        .map_or_else(stage::default_cache_dir, Path::to_path_buf)
        .join("cosim")
}

/// `path` as text for a SPICE model line, refused when it would break the line.
pub(crate) fn model_path(path: &Path) -> Result<String, HdlError> {
    let text = path.to_string_lossy().into_owned();
    if text.contains(['"', '\n', '\r', '\0']) {
        return Err(HdlError::Invalid(format!(
            "the compile cache folder `{text}` has characters a SPICE line cannot hold"
        )));
    }
    Ok(text)
}

/// The end of a log, for an error message.
pub(crate) fn log_tail(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    let start = lines.len().saturating_sub(20);
    lines.get(start..).unwrap_or(&[]).join("\n")
}

/// The module a cosim request builds.
pub(crate) fn module_of(request: &HdlRequest) -> Result<String, HdlError> {
    request
        .top
        .clone()
        .filter(|m| !m.is_empty() && m.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .ok_or_else(|| HdlError::Invalid("a block build needs its module's name".into()))
}

/// A program a script calls by a plain name (`ghdl`), standing for another file (`ghdl-llvm`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ToolAlias<'a> {
    pub name: &'a str,
    pub program: &'a Path,
}

/// Where `ngspice` finds its scripts and code models, as the analog runner sets it.
fn own_folders(ngspice: &Path) -> Vec<(OsString, OsString)> {
    lunarschem_toolpaths::ngspice_env(ngspice)
        .into_iter()
        .map(|(name, folder)| (name.into(), folder.into()))
        .collect()
}

/// The environment for a script step: ngspice's own folders, `POSIXLY_CORRECT`, and `PATH` with `tools` in front when
/// an alias was made. The folders where programs were found stay last, for the compiler and `make`.
fn script_env(tools: Option<&Path>) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = SCRIPT_ENV
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect();
    env.extend(own_folders(&ngspice()));
    if let Some(dir) = tools {
        let mut dirs = vec![dir.to_path_buf()];
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        if cfg!(unix) {
            for dir in lunarschem_toolpaths::extra_dirs() {
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
        if let Ok(joined) = std::env::join_paths(dirs) {
            env.push(("PATH".into(), joined));
        }
    }
    env
}

/// Put `alias` in a `lunar_tools` folder inside `run`, so a script that calls it by its plain
/// name finds the program meant. On Unix it is a two-line shell script that runs the program by
/// its full path; a link would not do, since some GHDL builds find their libraries from the name
/// they were started by.
fn make_alias(run: &Path, alias: ToolAlias<'_>) -> Result<PathBuf, HdlError> {
    // A copy of a Windows GHDL cannot find its libraries, so its own folder is used when the
    // program already has the plain name.
    if cfg!(windows)
        && alias
            .program
            .file_stem()
            .is_some_and(|stem| stem.eq_ignore_ascii_case(alias.name))
        && let Some(dir) = alias.program.parent()
        && dir.is_absolute()
    {
        return Ok(dir.to_path_buf());
    }
    let dir = run.join("lunar_tools");
    std::fs::create_dir_all(&dir)
        .map_err(|e| HdlError::Run(format!("cannot make {}: {e}", dir.display())))?;
    write_alias(&dir, alias)?;
    Ok(dir)
}

#[cfg(unix)]
fn write_alias(dir: &Path, alias: ToolAlias<'_>) -> Result<(), HdlError> {
    use std::os::unix::fs::PermissionsExt as _;
    let target = alias.program.to_string_lossy();
    if target.contains(['\'', '\n', '\r', '\0']) {
        return Err(HdlError::Invalid(format!(
            "the path `{target}` cannot be used to call {}",
            alias.name
        )));
    }
    let link = dir.join(alias.name);
    std::fs::write(&link, format!("#!/bin/sh\nexec '{target}' \"$@\"\n"))
        .and_then(|()| std::fs::set_permissions(&link, std::fs::Permissions::from_mode(0o755)))
        .map_err(|e| HdlError::Run(format!("cannot write {}: {e}", link.display())))
}

#[cfg(not(unix))]
fn write_alias(dir: &Path, alias: ToolAlias<'_>) -> Result<(), HdlError> {
    let link = dir.join(format!("{}.exe", alias.name));
    std::fs::copy(alias.program, &link)
        .map(|_| ())
        .map_err(|e| HdlError::Run(format!("cannot copy {}: {e}", alias.program.display())))
}

/// Run a small check circuit, which loads `files`, in ngspice and give back its log in lower case.
pub(crate) fn run_check(deck: &str, files: &[String]) -> Result<String, HdlError> {
    const FILE: &str = "lunar_check.cir";
    let dir = RunDir::create()?;
    let copies = plain_names::copy_plain(files, dir.path())
        .map_err(|e| HdlError::Run(format!("cannot copy a block for its check: {e}")))?;
    std::fs::write(
        dir.path().join(FILE),
        plain_names::name_copies(deck, &copies),
    )
    .map_err(|e| HdlError::Run(format!("cannot write a check circuit: {e}")))?;
    let cancel = AtomicBool::new(false);
    let program = ngspice();
    let limits = Limits {
        deadline: Instant::now() + Duration::from_secs(60),
        timeout_ms: 60_000,
        cancel: &cancel,
        dump_cap: None,
        env: own_folders(&program),
    };
    let mut log = String::new();
    run_step(
        "ngspice",
        &program,
        &["-b".into(), FILE.into()],
        dir.path(),
        &limits,
        &mut log,
        64 * 1024,
    )?;
    Ok(log.to_ascii_lowercase())
}

/// A measured value from ngspice's log, such as `lunar_out_lsb = 1.000000e+00`.
pub(crate) fn measured(log: &str, name: &str) -> Option<f64> {
    log.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(name)?;
        let value = rest.trim_start().strip_prefix('=')?;
        value.split_whitespace().next()?.parse().ok()
    })
}

/// How one ngspice script builds a block.
pub(crate) struct ScriptBuild<'a> {
    /// The name used in messages, such as `GHDL (ghnggen)`.
    pub tool: &'a str,
    pub script: &'a Path,
    pub args: Vec<OsString>,
    /// The tools' versions, part of the cache key.
    pub versions: &'a str,
    pub cache: Option<&'a Path>,
    pub alias: Option<ToolAlias<'a>>,
    /// Helper libraries the script leaves beside the block (`ghdlng.vpi`), kept with it and
    /// passed to the model as `lib_args`.
    pub helpers: &'a [&'a str],
    /// The script leaves Verilator's port headers (`<module>_obj_dir/inputs.h` and the
    /// rest), whose order is the order `d_cosim` binds the ports in.
    pub port_headers: bool,
}

/// Where the port order read from Verilator's headers is kept beside the block.
const PORTS_FILE: &str = "ports.txt";

/// The ports Verilator listed for the block built in `dir`, in binding order.
fn verilator_ports(dir: &Path) -> Result<CosimPorts, HdlError> {
    let obj_dir = std::fs::read_dir(dir)
        .map_err(|e| HdlError::Run(format!("cannot read the build folder: {e}")))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with("_obj_dir"))
        })
        .ok_or_else(|| HdlError::Run("Verilator left no port headers for the block".to_owned()))?;
    let read = |name: &str| -> Result<Vec<CosimPort>, HdlError> {
        let path = obj_dir.join(name);
        if !path.is_file() {
            return Ok(Vec::new());
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| HdlError::Run(format!("cannot read Verilator's `{name}`: {e}")))?;
        CosimPorts::parse_verilator_header(&text)
    };
    Ok(CosimPorts {
        inputs: read("inputs.h")?,
        outputs: read("outputs.h")?,
        inouts: read("inouts.h")?,
    })
}

/// Whether a shell takes `word` as it is. ngspice's scripts put their arguments into a command line as they
/// are, so anything else could be a command of its own, or be split.
fn is_plain_word(word: &str) -> bool {
    let plain = |c: char| c.is_alphanumeric() || "_-./+=:,@".contains(c);
    !word.is_empty() && word.chars().all(plain)
}

/// Put the C sources that belong to `script` into `run`, where the script looks first, when the way
/// to them has a space or another character that the script would split its commands at.
fn copy_script_sources(script: &Path, run: &Path) -> Result<(), HdlError> {
    // A script that was mended for this run lies in `run`, so its name says which one it was.
    let original = match script.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => Some(script.to_path_buf()),
        _ => script.to_str().and_then(find_script),
    };
    let Some(scripts) = original.as_deref().and_then(Path::parent) else {
        return Ok(());
    };
    if is_plain_word(&scripts.to_string_lossy().replace('\\', "/")) {
        return Ok(());
    }
    let mut folders = vec![("src", "src"), ("src/ngspice", "src/ngspice")];
    if cfg!(windows) {
        // There Verilator's sources lie beside the script, and the headers belong with them.
        folders.push(("src/ngspice", "ngspice"));
    }
    for (from, to) in folders {
        copy_files(&scripts.join(from), &run.join(to))
            .map_err(|e| HdlError::Run(format!("cannot copy ngspice's sources: {e}")))?;
    }
    Ok(())
}

/// Copy the files of a folder, not its subfolders. A folder that is not there has none.
fn copy_files(from: &Path, to: &Path) -> std::io::Result<()> {
    let Ok(files) = std::fs::read_dir(from) else {
        return Ok(());
    };
    std::fs::create_dir_all(to)?;
    for file in files {
        let file = file?.path();
        if let Some(name) = file.file_name().filter(|_| file.is_file()) {
            std::fs::copy(&file, to.join(name))?;
        }
    }
    Ok(())
}

/// Build `request.top` with an ngspice script (`vlnggen`, `ghnggen`) and keep the library and
/// its helpers.
pub(crate) fn script_build(
    request: &HdlRequest,
    cancel: &AtomicBool,
    build: ScriptBuild<'_>,
) -> Result<CosimLibrary, HdlError> {
    let module = module_of(request)?;
    let tool = build.tool;
    let arg_text: Vec<String> = build
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    if let Some(bad) = arg_text.iter().find(|arg| !is_plain_word(arg)) {
        return Err(HdlError::Invalid(format!(
            "`{bad}` cannot be given to the script that builds blocks: use letters, digits and `_ - . / + = : , @`"
        )));
    }
    let key = stage::cache_key(request, build.versions, &[tool, &arg_text.join("\u{0}")]);
    let cache_dir = cosim_cache(build.cache);
    let name = library_name(&module);
    let kept_dir = cache_dir.join(&key);
    let finish = |path: PathBuf,
                  cache_hit: bool,
                  log: String,
                  ports: Option<CosimPorts>|
     -> Result<CosimLibrary, HdlError> {
        let text = model_path(&path)?;
        let mut files = vec![text.clone()];
        let mut model_params = format!("simulation=\"{text}\"");
        if !build.helpers.is_empty() {
            let mut quoted: Vec<String> = Vec::new();
            for helper in build.helpers {
                let helper_text = model_path(&kept_dir.join(helper))?;
                quoted.push(format!("\"{helper_text}\""));
                files.push(helper_text);
            }
            model_params.push_str(&format!(" lib_args=[{}]", quoted.join(" ")));
        }
        Ok(CosimLibrary {
            module: module.clone(),
            simulator: request.simulator,
            model_params,
            files,
            cache_hit,
            log,
            note: String::new(),
            ports,
            reversed_bits: [false; 3],
        })
    };
    let helpers_kept = build.helpers.iter().all(|h| kept_dir.join(h).is_file());
    let kept_ports = if build.port_headers {
        std::fs::read_to_string(kept_dir.join(PORTS_FILE))
            .ok()
            .and_then(|text| CosimPorts::from_text(&text).ok())
            .map(Some)
    } else {
        Some(None)
    };
    if helpers_kept
        && let Some(ports) = kept_ports
        && let Some(hit) = stage::cache_get(Some(&cache_dir), &key, &name)
    {
        return finish(hit, true, String::new(), ports);
    }
    let mut job = Job::start(request, cancel, false)?;
    let tools = build.alias.map(|a| make_alias(job.path(), a)).transpose()?;
    job.set_env(script_env(tools.as_deref()));
    copy_script_sources(build.script, job.path())?;
    let mut full: Vec<OsString> = vec!["-b".into(), build.script.as_os_str().to_owned()];
    full.extend(build.args.iter().cloned());
    job.step(tool, &ngspice(), full)?;
    let Some(built) = built_library(job.path()) else {
        return Err(HdlError::Run(format!(
            "{tool} did not build `{module}`:\n{}",
            log_tail(job.log())
        )));
    };
    for helper in build.helpers {
        let made = job.path().join(helper);
        if !made.is_file() {
            return Err(HdlError::Run(format!(
                "{tool} did not leave `{helper}` for `{module}`:\n{}",
                log_tail(job.log())
            )));
        }
        stage::cache_put(Some(&cache_dir), &key, &made, helper);
    }
    let ports = if build.port_headers {
        let ports = verilator_ports(job.path())?;
        let file = job.path().join(PORTS_FILE);
        std::fs::write(&file, ports.to_text())
            .map_err(|e| HdlError::Run(format!("cannot write the block's port order: {e}")))?;
        stage::cache_put(Some(&cache_dir), &key, &file, PORTS_FILE);
        Some(ports)
    } else {
        None
    };
    stage::cache_put(Some(&cache_dir), &key, &built, &name);
    let kept = kept_dir.join(&name);
    if !kept.is_file() || !build.helpers.iter().all(|h| kept_dir.join(h).is_file()) {
        return Err(HdlError::Run(format!(
            "cannot keep the built `{module}` in {}",
            cache_dir.display()
        )));
    }
    finish(kept, false, job.log().to_owned(), ports)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trusted design as well: the scripts of ngspice give the words to a shell.
    #[test]
    fn nothing_a_shell_would_run_reaches_the_build_scripts() {
        for good in ["-DWIDTH=8", "rtl/counter-v2.v", "+incdir+a", "--std=08"] {
            assert!(is_plain_word(good), "{good}");
        }
        for bad in [
            "",
            "-DX=$(id)",
            "a;id",
            "a b.v",
            "a\tb",
            "`id`",
            "a&b",
            "a|b",
            "$HOME",
            "a\\b",
            "x'",
        ] {
            assert!(!is_plain_word(bad), "{bad}");
        }
    }

    #[test]
    fn a_block_needs_a_plain_module_name() {
        let mut request = HdlRequest::new(crate::Simulator::Verilator);
        assert!(module_of(&request).is_err());
        request.top = Some("count er".into());
        assert!(module_of(&request).is_err());
        request.top = Some("counter_4".into());
        assert_eq!(module_of(&request).ok().as_deref(), Some("counter_4"));
    }

    /// The setup that hid the VHDL script: a link in `~/.local/bin` to a package manager's
    /// ngspice, a rebuilt Verilog bridge beside the link and the scripts only in the real install.
    #[cfg(unix)]
    #[test]
    fn a_linked_ngspice_finds_files_beside_the_link_and_the_real_install() -> std::io::Result<()> {
        use std::os::unix::fs::symlink;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!("lunarschem_linked_ngspice_{nanos}"));
        let local = root.join("local");
        let brew = root.join("brew");
        let cellar = brew.join("Cellar").join("ngspice").join("45");
        for dir in [
            local.join("bin"),
            local.join("lib/ngspice"),
            brew.join("bin"),
            cellar.join("bin"),
            cellar.join("lib/ngspice"),
            cellar.join("share/ngspice/scripts"),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(cellar.join("bin/ngspice"), "")?;
        std::fs::write(cellar.join("share/ngspice/scripts/ghnggen"), "")?;
        std::fs::write(cellar.join("lib/ngspice/ivlng.so"), "old")?;
        std::fs::write(cellar.join("lib/libvvp.so"), "")?;
        std::fs::write(local.join("lib/ngspice/ivlng.so"), "rebuilt")?;
        // Two links, the second relative, as a package manager makes them.
        symlink("../Cellar/ngspice/45/bin/ngspice", brew.join("bin/ngspice"))?;
        symlink(brew.join("bin/ngspice"), local.join("bin/ngspice"))?;

        let prefixes = install_prefixes(&local.join("bin/ngspice"));
        let script = script_in(&prefixes, "ghnggen");
        let library = library_in(&prefixes, "ivlng");
        let beside = library_beside(&local.join("bin/ngspice"), "libvvp");
        // Resolved while the folder is there: macOS's temporary folder is itself a link.
        let real = std::fs::canonicalize(&cellar)?;
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(prefixes.first(), Some(&local));
        assert_eq!(
            script,
            Some(real.join("share/ngspice/scripts/ghnggen")),
            "the script is only in the real install"
        );
        assert_eq!(
            library,
            Some(local.join("lib/ngspice/ivlng.so")),
            "the library beside the link wins"
        );
        assert_eq!(beside, Some(real.join("lib/libvvp.so")));
        Ok(())
    }

    #[test]
    fn model_paths_that_break_a_line_are_refused() {
        assert!(model_path(Path::new("/tmp/a\"b/x.so")).is_err());
        assert_eq!(
            model_path(Path::new("/tmp/c/x.so")).ok().as_deref(),
            Some("/tmp/c/x.so")
        );
    }
}
