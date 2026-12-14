// SPDX-License-Identifier: GPL-3.0-or-later
//! `cargo xtask ngspice-wasm` — reproducible Emscripten build of official
//! BSD-3-Clause `ngspice` into gitignored `target/ngspice-wasm/`.
//!
//! Supports both local `emcc` (`--local`) and containerized Emscripten
//! (`--docker`), plus a Node.js `MEMFS` smoke test verifying `.raw` output.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicU64, Ordering};

pub const DEFAULT_NGSPICE_VERSION: &str = "47";
pub const DEFAULT_NGSPICE_URL: &str =
    "https://downloads.sourceforge.net/project/ngspice/ng-spice-rework/47/ngspice-47.tar.gz";
pub const DEFAULT_NGSPICE_SHA256: &str =
    "894e649651f1838a14095e5a5439e7d3aa63e87ede14d283173fda4fcdef675f";
pub const DEFAULT_EMSDK_IMAGE: &str = "emscripten/emsdk:3.1.74";
pub const DEFAULT_OUT_DIR: &str = "target/ngspice-wasm";

static SMOKE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Execution strategy for compiling `ngspice` to WebAssembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NgspiceBuildMode {
    Auto,
    Local,
    Docker,
}

/// Parsed CLI options for `cargo xtask ngspice-wasm`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NgspiceWasmOptions {
    pub mode: NgspiceBuildMode,
    pub docker_image: String,
    pub out_dir: PathBuf,
    pub skip_smoke_test: bool,
    pub clean: bool,
}

impl Default for NgspiceWasmOptions {
    fn default() -> Self {
        Self {
            mode: NgspiceBuildMode::Auto,
            docker_image: DEFAULT_EMSDK_IMAGE.to_owned(),
            out_dir: PathBuf::from(DEFAULT_OUT_DIR),
            skip_smoke_test: false,
            clean: false,
        }
    }
}

/// CLI parse result distinguishing normal execution from `--help`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NgspiceParseOutcome {
    Run(NgspiceWasmOptions),
    Help,
}

impl NgspiceWasmOptions {
    /// Parse arguments following `cargo xtask ngspice-wasm`.
    pub fn parse(args: &[String]) -> Result<NgspiceParseOutcome, String> {
        let mut opts = Self::default();
        let mut idx = 0;
        while let Some(arg) = args.get(idx) {
            match arg.as_str() {
                "-h" | "--help" => return Ok(NgspiceParseOutcome::Help),
                "--local" => {
                    if opts.mode == NgspiceBuildMode::Docker {
                        return Err("cannot combine `--local` and `--docker`".to_owned());
                    }
                    opts.mode = NgspiceBuildMode::Local;
                }
                "--docker" => {
                    if opts.mode == NgspiceBuildMode::Local {
                        return Err("cannot combine `--local` and `--docker`".to_owned());
                    }
                    opts.mode = NgspiceBuildMode::Docker;
                }
                "--docker-image" => {
                    idx += 1;
                    let Some(image) = args.get(idx) else {
                        return Err("missing image name after `--docker-image`".to_owned());
                    };
                    if image.trim().is_empty() {
                        return Err("`--docker-image` cannot be empty".to_owned());
                    }
                    opts.docker_image = image.clone();
                }
                "--out-dir" => {
                    idx += 1;
                    let Some(dir) = args.get(idx) else {
                        return Err("missing path after `--out-dir`".to_owned());
                    };
                    if dir.trim().is_empty() {
                        return Err("`--out-dir` path cannot be empty".to_owned());
                    }
                    opts.out_dir = PathBuf::from(dir);
                }
                "--no-smoke-test" => opts.skip_smoke_test = true,
                "--clean" => opts.clean = true,
                other => {
                    return Err(format!("unknown `xtask ngspice-wasm` option: `{other}`"));
                }
            }
            idx += 1;
        }
        Ok(NgspiceParseOutcome::Run(opts))
    }
}

/// Entry point for `cargo xtask ngspice-wasm [options]`.
pub fn run_ngspice_wasm(args: &[String]) -> ExitCode {
    match NgspiceWasmOptions::parse(args) {
        Ok(NgspiceParseOutcome::Help) => {
            print_usage();
            ExitCode::SUCCESS
        }
        Ok(NgspiceParseOutcome::Run(opts)) => match execute_build(&opts) {
            Ok(()) => {
                println!(
                    "ngspice-wasm ready in `{}` (run `cargo xtask web` to stage into `dist/sim/`)",
                    opts.out_dir.display()
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("xtask ngspice-wasm error: {err}");
                ExitCode::FAILURE
            }
        },
        Err(err) => {
            eprintln!("xtask ngspice-wasm error: {err}");
            print_usage();
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    eprintln!(
        "usage: cargo xtask ngspice-wasm [options]\n\
         \n\
         options:\n\
           --local                 Build using `emcc` on PATH\n\
           --docker                Build inside Docker ({DEFAULT_EMSDK_IMAGE})\n\
           --docker-image IMAGE    Override the Emscripten Docker image\n\
           --out-dir PATH          Output directory (default: {DEFAULT_OUT_DIR})\n\
           --clean                 Remove extracted source and object dirs before building\n\
           --no-smoke-test         Skip the post-build Node.js MEMFS simulation check"
    );
}

/// Return true when both `ngspice.js` and `ngspice.wasm` exist as non-empty files.
#[must_use]
pub fn has_built_artifacts(dir: &Path) -> bool {
    let js = dir.join("ngspice.js");
    let wasm = dir.join("ngspice.wasm");
    is_non_empty_file(&js) && is_non_empty_file(&wasm)
}

fn is_non_empty_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
}

/// Normalize a path relative to `repo_root` so it maps cleanly inside `/workspace`.
pub fn resolve_repo_relative_path(repo_root: &Path, path: &Path) -> Result<String, String> {
    let joined = if path.is_absolute() {
        path.strip_prefix(repo_root).map_err(|_| {
            format!(
                "path `{}` must live inside repository root `{}` for Docker builds",
                path.display(),
                repo_root.display()
            )
        })?
    } else {
        path
    };

    let mut segments: Vec<String> = Vec::new();
    for comp in joined.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => segments.push(seg.to_string_lossy().into_owned()),
            Component::ParentDir => {
                if segments.pop().is_none() {
                    return Err(format!("path `{}` escapes repository root", path.display()));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "unsupported path `{}` for Docker container mapping",
                    path.display()
                ));
            }
        }
    }

    if segments.is_empty() {
        return Err("output directory cannot be the repository root itself".to_owned());
    }
    Ok(segments.join("/"))
}

/// Build the environment variable pairs passed to `scripts/build-ngspice-wasm.sh`.
#[must_use]
pub fn build_local_command_env(opts: &NgspiceWasmOptions) -> Vec<(&'static str, String)> {
    let out_str = opts.out_dir.to_string_lossy().into_owned();
    let work_str = opts.out_dir.join("build").to_string_lossy().into_owned();
    vec![
        ("NGSPICE_VERSION", DEFAULT_NGSPICE_VERSION.to_owned()),
        ("NGSPICE_URL", DEFAULT_NGSPICE_URL.to_owned()),
        ("NGSPICE_SHA256", DEFAULT_NGSPICE_SHA256.to_owned()),
        ("OUT_DIR", out_str),
        ("WORK_DIR", work_str),
        ("CLEAN_BUILD", if opts.clean { "1" } else { "0" }.to_owned()),
    ]
}

/// Build the `docker run ...` argument vector for reproducible Emscripten builds.
pub fn build_docker_command_args(
    repo_root: &Path,
    opts: &NgspiceWasmOptions,
) -> Result<Vec<String>, String> {
    let rel_out = resolve_repo_relative_path(repo_root, &opts.out_dir)?;
    let rel_work = format!("{rel_out}/build");
    let mount_spec = format!("{}:/workspace", repo_root.display());

    Ok(vec![
        "run".to_owned(),
        "--rm".to_owned(),
        "-v".to_owned(),
        mount_spec,
        "-w".to_owned(),
        "/workspace".to_owned(),
        "-e".to_owned(),
        format!("NGSPICE_VERSION={DEFAULT_NGSPICE_VERSION}"),
        "-e".to_owned(),
        format!("NGSPICE_URL={DEFAULT_NGSPICE_URL}"),
        "-e".to_owned(),
        format!("NGSPICE_SHA256={DEFAULT_NGSPICE_SHA256}"),
        "-e".to_owned(),
        format!("OUT_DIR={rel_out}"),
        "-e".to_owned(),
        format!("WORK_DIR={rel_work}"),
        "-e".to_owned(),
        format!("CLEAN_BUILD={}", if opts.clean { "1" } else { "0" }),
        opts.docker_image.clone(),
        "bash".to_owned(),
        "scripts/build-ngspice-wasm.sh".to_owned(),
    ])
}

fn execute_build(opts: &NgspiceWasmOptions) -> Result<(), String> {
    let repo_root =
        std::env::current_dir().map_err(|err| format!("failed to read current dir: {err}"))?;
    let script_path = repo_root.join("scripts/build-ngspice-wasm.sh");
    if !script_path.is_file() {
        return Err(format!("missing build script `{}`", script_path.display()));
    }

    let use_docker = match opts.mode {
        NgspiceBuildMode::Local => {
            if !command_succeeds("emcc", &["--version"]) {
                return Err(
                    "`emcc` not found on PATH; activate emsdk or pass `--docker`".to_owned(),
                );
            }
            false
        }
        NgspiceBuildMode::Docker => {
            ensure_docker_ready()?;
            true
        }
        NgspiceBuildMode::Auto => {
            if command_succeeds("emcc", &["--version"]) {
                false
            } else {
                ensure_docker_ready()?;
                true
            }
        }
    };

    if use_docker {
        let docker_args = build_docker_command_args(&repo_root, opts)?;
        let status = Command::new("docker")
            .args(&docker_args)
            .status()
            .map_err(|err| format!("failed to launch `docker`: {err}"))?;
        if !status.success() {
            return Err(format!("`docker run` exited with status {status}"));
        }
    } else {
        let mut cmd = Command::new("bash");
        cmd.arg(&script_path);
        for (key, val) in build_local_command_env(opts) {
            cmd.env(key, val);
        }
        let status = cmd
            .status()
            .map_err(|err| format!("failed to launch build script: {err}"))?;
        if !status.success() {
            return Err(format!("build script exited with status {status}"));
        }
    }

    if !has_built_artifacts(&opts.out_dir) {
        return Err(format!(
            "build finished without producing `{}` and `{}`",
            opts.out_dir.join("ngspice.js").display(),
            opts.out_dir.join("ngspice.wasm").display()
        ));
    }

    if !opts.skip_smoke_test {
        run_node_smoke_test(&opts.out_dir)?;
        run_node_worker_test(&repo_root, &opts.out_dir)?;
    }
    Ok(())
}

fn command_succeeds(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .output()
        .is_ok_and(|out| out.status.success())
}

fn ensure_docker_ready() -> Result<(), String> {
    let out = Command::new("docker")
        .args(["info", "--format", "{{.ServerVersion}}"])
        .output()
        .map_err(|err| {
            format!("neither `emcc` nor `docker` is usable ({err}); install emsdk or Docker")
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "`docker` daemon is not reachable ({})",
            stderr.trim()
        ));
    }
    Ok(())
}

/// Generate the Node.js CommonJS smoke-test script verifying `ngspice.js` + `ngspice.wasm`
/// run an RC `.op` + `.tran` deck in `MEMFS` and emit a valid SPICE `.raw` header.
pub fn smoke_test_script_source(ngspice_js_abs: &Path) -> Result<String, String> {
    let path_str = ngspice_js_abs.to_str().ok_or_else(|| {
        format!(
            "non-UTF-8 path cannot be passed to Node smoke test: `{}`",
            ngspice_js_abs.display()
        )
    })?;
    let escaped_path = path_str.replace('\\', "\\\\").replace('\'', "\\'");
    Ok(format!(
        r#"'use strict';
const createNgspice = require('{escaped_path}');

async function main() {{
  let stdout = '';
  let stderr = '';
  const mod = await createNgspice({{
    noInitialRun: true,
    print: (line) => {{ stdout += line + '\n'; }},
    printErr: (line) => {{ stderr += line + '\n'; }},
  }});
  mod.FS.mkdirTree('/work');
  const deck = [
    '* ngspice-wasm smoke test',
    'V1 in 0 DC 5 AC 1 SIN(0 1 1k)',
    'R1 in out 1k',
    'C1 out 0 1u',
    '.option savecurrents',
    '.op',
    '.tran 100u 2m',
    '.end',
    '',
  ].join('\n');
  mod.FS.writeFile('/work/deck.cir', deck);

  let exitStatus = 0;
  try {{
    const rc = mod.callMain(['-b', '-r', '/work/out.raw', '/work/deck.cir']);
    if (typeof rc === 'number') exitStatus = rc;
  }} catch (err) {{
    if (err && err.name === 'ExitStatus' && typeof err.status === 'number') {{
      exitStatus = err.status;
    }} else {{
      throw err;
    }}
  }}
  if (exitStatus !== 0) {{
    throw new Error('ngspice exited with status ' + exitStatus + '\n' + stderr + '\n' + stdout);
  }}
  const raw = mod.FS.readFile('/work/out.raw');
  if (!raw || raw.length === 0) {{
    throw new Error('ngspice produced empty /work/out.raw');
  }}
  const head = Buffer.from(raw.slice(0, Math.min(raw.length, 512))).toString('utf8');
  if (!head.includes('Title:') || !head.includes('Plotname:') || !head.includes('Variables:')) {{
    throw new Error('unexpected .raw header:\n' + head);
  }}
  console.log('ngspice-wasm smoke test OK: ' + raw.length + ' raw bytes');
}}

main().catch((err) => {{
  console.error(err);
  process.exit(1);
}});
"#
    ))
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn run_node_smoke_test(out_dir: &Path) -> Result<(), String> {
    if !command_succeeds("node", &["--version"]) {
        return Err(
            "`node` not found on PATH for post-build smoke test (pass `--no-smoke-test` to skip)"
                .to_owned(),
        );
    }
    let js_path = fs::canonicalize(out_dir.join("ngspice.js"))
        .map_err(|err| format!("failed to canonicalize `ngspice.js`: {err}"))?;
    let source = smoke_test_script_source(&js_path)?;

    let seq = SMOKE_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp_path = std::env::temp_dir().join(format!(
        "ferroschem-ngspice-smoke-{}-{seq}.cjs",
        std::process::id()
    ));
    let _guard = TempFileGuard(temp_path.clone());
    fs::write(&temp_path, source)
        .map_err(|err| format!("failed to write Node smoke test script: {err}"))?;

    let output = Command::new("node")
        .arg(&temp_path)
        .output()
        .map_err(|err| format!("failed to run `node` smoke test: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "ngspice-wasm smoke test failed ({}):\n{}\n{}",
            output.status,
            stdout.trim(),
            stderr.trim()
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !stdout.trim().is_empty() {
        println!("{}", stdout.trim());
    }
    Ok(())
}

/// Script that drives the browser worker under Node, relative to the repository root.
pub const WORKER_TEST_SCRIPT: &str = "scripts/ngspice-wasm-worker-test.cjs";
/// The browser worker that loads code models and returns `.raw` and VCD bytes.
pub const WORKER_SCRIPT: &str = "apps/ferroschem-web/sim/ngspice_worker.js";

/// Arguments for the Node worker test, or `None` when the build has no XSPICE code models
/// (an older analog-only build), in which case only the plain smoke test applies.
pub fn worker_test_args(repo_root: &Path, out_dir: &Path) -> Option<Vec<PathBuf>> {
    if !out_dir.join("codemodels").join("codemodels.json").is_file() {
        return None;
    }
    Some(vec![
        repo_root.join(WORKER_TEST_SCRIPT),
        out_dir.to_path_buf(),
        repo_root.join(WORKER_SCRIPT),
    ])
}

/// Run the browser worker against the build with a mixed-signal deck: the digital code
/// models must load on demand, and the run must return both `.raw` data and a VCD.
fn run_node_worker_test(repo_root: &Path, out_dir: &Path) -> Result<(), String> {
    let Some(args) = worker_test_args(repo_root, out_dir) else {
        println!("ngspice-wasm worker test skipped: build has no XSPICE code models");
        return Ok(());
    };
    let output = Command::new("node")
        .args(&args)
        .output()
        .map_err(|err| format!("failed to run `node` worker test: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(40).collect();
        return Err(format!(
            "ngspice-wasm worker test failed ({}):\n{}",
            output.status,
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(line) = stdout
        .lines()
        .find(|line| line.starts_with("ngspice-wasm worker test OK"))
    {
        println!("{line}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Result<Self, String> {
            let seq = SMOKE_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "ferroschem-ngspice-test-{prefix}-{}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
            Ok(Self(dir))
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parses_ngspice_wasm_options() -> Result<(), String> {
        let empty: Vec<String> = Vec::new();
        assert_eq!(
            NgspiceWasmOptions::parse(&empty)?,
            NgspiceParseOutcome::Run(NgspiceWasmOptions::default())
        );

        let custom: Vec<String> = [
            "--docker",
            "--docker-image",
            "emscripten/emsdk:3.1.73",
            "--out-dir",
            "target/custom-sim",
            "--clean",
            "--no-smoke-test",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(
            NgspiceWasmOptions::parse(&custom)?,
            NgspiceParseOutcome::Run(NgspiceWasmOptions {
                mode: NgspiceBuildMode::Docker,
                docker_image: "emscripten/emsdk:3.1.73".to_owned(),
                out_dir: PathBuf::from("target/custom-sim"),
                skip_smoke_test: true,
                clean: true,
            })
        );

        assert_eq!(
            NgspiceWasmOptions::parse(&["--help".to_owned()])?,
            NgspiceParseOutcome::Help
        );
        assert!(NgspiceWasmOptions::parse(&["--local".to_owned(), "--docker".to_owned()]).is_err());
        assert!(NgspiceWasmOptions::parse(&["--out-dir".to_owned()]).is_err());
        assert!(NgspiceWasmOptions::parse(&["--bogus".to_owned()]).is_err());
        Ok(())
    }

    #[test]
    fn builds_docker_command_args_and_rejects_escaping_paths() -> Result<(), String> {
        let repo_root = Path::new("/tmp/ferroschem-repo");
        let opts = NgspiceWasmOptions {
            mode: NgspiceBuildMode::Docker,
            clean: true,
            ..NgspiceWasmOptions::default()
        };
        let args = build_docker_command_args(repo_root, &opts)?;
        assert!(args.contains(&"/tmp/ferroschem-repo:/workspace".to_owned()));
        assert!(args.contains(&"OUT_DIR=target/ngspice-wasm".to_owned()));
        assert!(args.contains(&"WORK_DIR=target/ngspice-wasm/build".to_owned()));
        assert!(args.contains(&"CLEAN_BUILD=1".to_owned()));
        assert!(args.contains(&"scripts/build-ngspice-wasm.sh".to_owned()));

        let escaping = NgspiceWasmOptions {
            out_dir: PathBuf::from("../outside"),
            ..NgspiceWasmOptions::default()
        };
        assert!(build_docker_command_args(repo_root, &escaping).is_err());

        let external_abs = NgspiceWasmOptions {
            out_dir: PathBuf::from("/var/tmp/outside"),
            ..NgspiceWasmOptions::default()
        };
        assert!(build_docker_command_args(repo_root, &external_abs).is_err());
        Ok(())
    }

    #[test]
    fn has_built_artifacts_requires_both_non_empty_files() -> Result<(), String> {
        let temp = TempDirGuard::new("artifacts")?;
        assert!(!has_built_artifacts(&temp.0));

        fs::write(temp.0.join("ngspice.js"), b"export default 1;").map_err(|e| e.to_string())?;
        assert!(!has_built_artifacts(&temp.0));

        fs::write(temp.0.join("ngspice.wasm"), b"").map_err(|e| e.to_string())?;
        assert!(!has_built_artifacts(&temp.0));

        fs::write(temp.0.join("ngspice.wasm"), b"\0asm").map_err(|e| e.to_string())?;
        assert!(has_built_artifacts(&temp.0));
        Ok(())
    }

    #[test]
    fn worker_test_runs_only_for_builds_with_code_models() -> Result<(), String> {
        let dir = TempDirGuard::new("worker-test")?;
        let repo = Path::new("/repo");
        assert!(worker_test_args(repo, &dir.0).is_none());
        fs::create_dir_all(dir.0.join("codemodels")).map_err(|e| e.to_string())?;
        fs::write(dir.0.join("codemodels/codemodels.json"), "{}").map_err(|e| e.to_string())?;
        let args = worker_test_args(repo, &dir.0).ok_or("expected worker test args")?;
        assert_eq!(args.first(), Some(&repo.join(WORKER_TEST_SCRIPT)));
        assert_eq!(args.get(1), Some(&dir.0));
        assert_eq!(args.get(2), Some(&repo.join(WORKER_SCRIPT)));
        Ok(())
    }

    #[test]
    fn smoke_test_script_source_embeds_rc_deck_and_raw_assertions() -> Result<(), String> {
        let script = smoke_test_script_source(Path::new("/tmp/ngspice's/ngspice.js"))?;
        assert!(script.contains("/tmp/ngspice\\'s/ngspice.js"));
        assert!(script.contains("callMain(['-b', '-r', '/work/out.raw', '/work/deck.cir'])"));
        assert!(script.contains("Title:"));
        assert!(script.contains("Plotname:"));
        assert!(script.contains("Variables:"));
        Ok(())
    }
}
