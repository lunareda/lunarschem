// SPDX-License-Identifier: GPL-3.0-or-later
//! `cargo xtask web` — reproducible `wasm32` build and PWA asset stager.
//!
//! Builds `apps/lunarschem-web` for `wasm32-unknown-unknown`, runs `wasm-bindgen`,
//! optionally optimizes with `wasm-opt -Os`, generates deterministic PNG icons,
//! and stamps a content-hashed `CACHE_VERSION` into `sw.js`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::icons;
use crate::ngspice_wasm::{DEFAULT_OUT_DIR as DEFAULT_NGSPICE_DIR, has_built_artifacts};

const DEFAULT_WEB_SRC_DIR: &str = "apps/lunarschem-web";
const DEFAULT_OUT_DIR: &str = "apps/lunarschem-web/dist";
/// Where `scripts/build-sky130-pack.py` writes the PDK packs the web app downloads.
const PDK_PACK_DIR: &str = "dist/pdks";
/// The Cargo profile of the published web app: smaller than `release`, and as fast to draw.
const RELEASE_PROFILE: &str = "web";
/// In `index.html`, for the size of the engine: a browser tells how much it has unpacked, and only the
/// packed size of the whole.
const ENGINE_BYTES_PLACEHOLDER: &str = "__LUNARSCHEM_ENGINE_BYTES__";
const CACHE_VERSION_PLACEHOLDER: &str = "__LUNARSCHEM_CACHE_VERSION__";
/// Stands in `sw.js` for the list of the app's own files, which it keeps for offline use.
const APP_FILES_PLACEHOLDER: &str = "\"__LUNARSCHEM_APP_FILES__\"";

/// Parsed CLI options for `cargo xtask web`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebBuildOptions {
    pub release: bool,
    pub stage_only: bool,
    /// Fail without `wasm-opt`, which makes the download smaller, in place of going on without it.
    pub require_wasm_opt: bool,
    pub out_dir: PathBuf,
    pub ngspice_dir: PathBuf,
}

impl Default for WebBuildOptions {
    fn default() -> Self {
        Self {
            release: false,
            stage_only: false,
            require_wasm_opt: false,
            out_dir: PathBuf::from(DEFAULT_OUT_DIR),
            ngspice_dir: PathBuf::from(DEFAULT_NGSPICE_DIR),
        }
    }
}

/// CLI parse result distinguishing normal execution from `--help`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseOutcome {
    Run(WebBuildOptions),
    Help,
}

impl WebBuildOptions {
    /// Parse arguments following `cargo xtask web`.
    pub fn parse(args: &[String]) -> Result<ParseOutcome, String> {
        let mut opts = Self::default();
        let mut idx = 0;
        while let Some(arg) = args.get(idx) {
            match arg.as_str() {
                "-h" | "--help" => return Ok(ParseOutcome::Help),
                "--release" => opts.release = true,
                "--stage-only" => opts.stage_only = true,
                "--require-wasm-opt" => opts.require_wasm_opt = true,
                "--out-dir" => {
                    idx += 1;
                    let Some(dir) = args.get(idx) else {
                        return Err("missing path after `--out-dir`".to_owned());
                    };
                    if dir.is_empty() {
                        return Err("`--out-dir` path cannot be empty".to_owned());
                    }
                    opts.out_dir = PathBuf::from(dir);
                }
                "--ngspice-dir" => {
                    idx += 1;
                    let Some(dir) = args.get(idx) else {
                        return Err("missing path after `--ngspice-dir`".to_owned());
                    };
                    if dir.is_empty() {
                        return Err("`--ngspice-dir` path cannot be empty".to_owned());
                    }
                    opts.ngspice_dir = PathBuf::from(dir);
                }
                other => {
                    return Err(format!("unknown `xtask web` option: `{other}`"));
                }
            }
            idx += 1;
        }
        Ok(ParseOutcome::Run(opts))
    }
}

/// Entry point for `cargo xtask web [options]`.
pub fn run_web(args: &[String]) -> ExitCode {
    match WebBuildOptions::parse(args) {
        Ok(ParseOutcome::Help) => {
            print_usage();
            ExitCode::SUCCESS
        }
        Ok(ParseOutcome::Run(opts)) => match build_and_stage_web(&opts) {
            Ok(version) => {
                println!(
                    "Staged LunarSchem Web IDE PWA in `{}` (cache version: {version})",
                    opts.out_dir.display()
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("xtask web error: {err}");
                ExitCode::FAILURE
            }
        },
        Err(err) => {
            eprintln!("xtask web error: {err}");
            print_usage();
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    eprintln!(
        "usage: cargo xtask web [--release] [--stage-only] [--require-wasm-opt] [--out-dir <path>] [--ngspice-dir <path>]\n\
         \n\
         options:\n\
           --release           Build wasm32-unknown-unknown with --release (and run wasm-opt -Os if installed)\n\
           --stage-only        Stage index.html, manifest, icons, sim/, and stamped sw.js without rebuilding WASM\n\
           --require-wasm-opt  Fail when wasm-opt is not installed, in place of a larger download\n\
           --out-dir PATH      Output directory (default: {DEFAULT_OUT_DIR})\n\
           --ngspice-dir PATH  Directory containing ngspice.js + ngspice.wasm (default: {DEFAULT_NGSPICE_DIR})"
    );
}

/// Build the `wasm32` crate (unless `--stage-only`) and stage all static PWA files.
pub fn build_and_stage_web(opts: &WebBuildOptions) -> Result<String, String> {
    if !opts.stage_only {
        ensure_wasm_bindgen_available()?;
        let optimize = opts.release && wasm_opt_available();
        if opts.require_wasm_opt && !optimize {
            return Err(
                "`--require-wasm-opt` needs `--release` and `wasm-opt` (Binaryen) on PATH".into(),
            );
        }
        run_cargo_wasm_build(opts.release)?;
        let pkg_dir = opts.out_dir.join("pkg");
        run_wasm_bindgen(opts.release, &pkg_dir)?;
        if optimize {
            run_wasm_opt(&pkg_dir.join("lunarschem_web_bg.wasm"))?;
        }
    }
    stage_pdk_packs(Path::new(PDK_PACK_DIR), &opts.out_dir.join("pdks"))?;
    stage_web_assets(
        Path::new(DEFAULT_WEB_SRC_DIR),
        &opts.ngspice_dir,
        &opts.out_dir,
    )
}

/// Copy the built PDK packs, which the app fetches from `./pdks/` when a user installs one.
fn stage_pdk_packs(pack_dir: &Path, out_dir: &Path) -> Result<(), String> {
    let mut staged = 0usize;
    if let Ok(entries) = fs::read_dir(pack_dir) {
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.extension().and_then(|e| e.to_str()) != Some("zip") {
                continue;
            }
            let Some(name) = path.file_name() else {
                continue;
            };
            fs::create_dir_all(out_dir)
                .map_err(|err| format!("failed to create `{}`: {err}", out_dir.display()))?;
            fs::copy(&path, out_dir.join(name))
                .map_err(|err| format!("failed to copy `{}`: {err}", path.display()))?;
            staged += 1;
        }
    }
    if staged == 0 {
        println!(
            "info: no PDK pack in `{}`; Install in Home > Libraries will not work on this site \
             (build one with scripts/build-sky130-pack.py --download)",
            pack_dir.display()
        );
    }
    Ok(())
}

fn ensure_wasm_bindgen_available() -> Result<(), String> {
    let status = Command::new("wasm-bindgen").arg("--version").output();
    match status {
        Ok(out) if out.status.success() => Ok(()),
        _ => Err(
            "`wasm-bindgen` CLI not found on PATH; install with: cargo install wasm-bindgen-cli"
                .to_owned(),
        ),
    }
}

fn run_cargo_wasm_build(release: bool) -> Result<(), String> {
    let mut cmd = Command::new("cargo");
    cmd.args([
        "build",
        "--target",
        "wasm32-unknown-unknown",
        "-p",
        "lunarschem-web",
    ]);
    if release {
        cmd.args(["--profile", RELEASE_PROFILE]);
    }
    let status = cmd
        .status()
        .map_err(|err| format!("failed to run `cargo build`: {err}"))?;
    if !status.success() {
        return Err(format!("`cargo build` exited with status {status}"));
    }
    Ok(())
}

fn run_wasm_bindgen(release: bool, pkg_dir: &Path) -> Result<(), String> {
    if pkg_dir.exists() {
        fs::remove_dir_all(pkg_dir)
            .map_err(|err| format!("failed to clean `{}`: {err}", pkg_dir.display()))?;
    }
    fs::create_dir_all(pkg_dir)
        .map_err(|err| format!("failed to create `{}`: {err}", pkg_dir.display()))?;

    let profile = if release { RELEASE_PROFILE } else { "debug" };
    // Where Cargo has just built it: an older one can wait in `target`.
    let target = std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into());
    let wasm_path = PathBuf::from(target)
        .join("wasm32-unknown-unknown")
        .join(profile)
        .join("lunarschem_web.wasm");
    if !wasm_path.is_file() {
        return Err(format!(
            "missing compiled WASM artifact `{}`",
            wasm_path.display()
        ));
    }

    let status = Command::new("wasm-bindgen")
        .arg(&wasm_path)
        .args(["--target", "web", "--no-typescript", "--out-dir"])
        .arg(pkg_dir)
        .status()
        .map_err(|err| format!("failed to run `wasm-bindgen`: {err}"))?;
    if !status.success() {
        return Err(format!("`wasm-bindgen` exited with status {status}"));
    }
    Ok(())
}

fn wasm_opt_available() -> bool {
    let check = Command::new("wasm-opt").arg("--version").output();
    let found = check.is_ok_and(|out| out.status.success());
    if !found {
        println!("info: `wasm-opt` not found on PATH; skipping WASM size optimization");
    }
    found
}

fn run_wasm_opt(wasm_bg_path: &Path) -> Result<(), String> {
    let status = Command::new("wasm-opt")
        .arg("-Os")
        .args([
            "--enable-bulk-memory",
            "--enable-nontrapping-float-to-int",
            "--enable-sign-ext",
            "--enable-mutable-globals",
            "--enable-multivalue",
            "--enable-reference-types",
        ])
        .arg("--strip-debug")
        .arg("--strip-producers")
        .arg(wasm_bg_path)
        .arg("-o")
        .arg(wasm_bg_path)
        .status()
        .map_err(|err| format!("failed to run `wasm-opt`: {err}"))?;
    if !status.success() {
        return Err(format!("`wasm-opt` exited with status {status}"));
    }
    Ok(())
}

/// Tell the staged page how large the engine is, so that it can say how far the download is.
fn stamp_engine_size(out_dir: &Path) -> Result<(), String> {
    let Ok(engine) = fs::metadata(out_dir.join("pkg/lunarschem_web_bg.wasm")) else {
        return Ok(());
    };
    let page = out_dir.join("index.html");
    let failed = |err: std::io::Error| format!("failed to stamp `{}`: {err}", page.display());
    let text = fs::read_to_string(&page).map_err(failed)?;
    let stamped = text.replace(ENGINE_BYTES_PLACEHOLDER, &engine.len().to_string());
    fs::write(&page, stamped).map_err(failed)
}

/// Stage `index.html`, `manifest.webmanifest`, icons, optional `sim/` assets,
/// and content-hashed `sw.js` from `web_src_dir` + `ngspice_dir` into `out_dir`,
/// returning the stamped 16-hex cache version.
pub fn stage_web_assets(
    web_src_dir: &Path,
    ngspice_dir: &Path,
    out_dir: &Path,
) -> Result<String, String> {
    fs::create_dir_all(out_dir)
        .map_err(|err| format!("failed to create `{}`: {err}", out_dir.display()))?;

    for filename in ["index.html", "manifest.webmanifest"] {
        let src = web_src_dir.join(filename);
        let dst = out_dir.join(filename);
        fs::copy(&src, &dst).map_err(|err| {
            format!(
                "failed to copy `{}` to `{}`: {err}",
                src.display(),
                dst.display()
            )
        })?;
    }

    stamp_engine_size(out_dir)?;
    let mark = web_src_dir.join("icons/icon.svg");
    icons::stage_icons(&mark, &out_dir.join("icons"))?;
    icons::stage_favicon(&mark, out_dir)?;
    stage_sim_assets(web_src_dir, ngspice_dir, out_dir)?;

    remove_compressed_copies(out_dir)?;
    let cache_version = compute_bundle_hash(out_dir)?;

    let sw_src = web_src_dir.join("sw.js");
    let sw_template = fs::read_to_string(&sw_src)
        .map_err(|err| format!("failed to read `{}`: {err}", sw_src.display()))?;
    for placeholder in [CACHE_VERSION_PLACEHOLDER, APP_FILES_PLACEHOLDER] {
        if !sw_template.contains(placeholder) {
            return Err(format!(
                "`{}` is missing placeholder `{placeholder}`",
                sw_src.display()
            ));
        }
    }
    let stamped_sw = sw_template
        .replace(CACHE_VERSION_PLACEHOLDER, &cache_version)
        .replace(APP_FILES_PLACEHOLDER, &app_files(out_dir)?);
    let sw_dst = out_dir.join("sw.js");
    fs::write(&sw_dst, stamped_sw)
        .map_err(|err| format!("failed to write `{}`: {err}", sw_dst.display()))?;

    Ok(cache_version)
}

/// The files under `pkg/` as a list of JavaScript strings.
fn app_files(out_dir: &Path) -> Result<String, String> {
    let pkg = out_dir.join("pkg");
    let mut files = Vec::new();
    if pkg.is_dir() {
        collect_files_sorted(out_dir, &pkg, &mut files)?;
    }
    files.sort();
    let quoted: Vec<String> = files
        .iter()
        .map(|rel| format!("\"./{}\"", normalize_rel_path(rel)))
        .collect();
    Ok(quoted.join(", "))
}

fn stage_sim_assets(web_src_dir: &Path, ngspice_dir: &Path, out_dir: &Path) -> Result<(), String> {
    let sim_out = out_dir.join("sim");
    let sim_src = web_src_dir.join("sim");

    if sim_src.is_dir() {
        fs::create_dir_all(&sim_out)
            .map_err(|err| format!("failed to create `{}`: {err}", sim_out.display()))?;
        let entries = fs::read_dir(&sim_src)
            .map_err(|err| format!("failed to read `{}`: {err}", sim_src.display()))?;
        for entry in entries {
            let entry = entry.map_err(|err| format!("failed to read sim entry: {err}"))?;
            let path = entry.path();
            if path.is_file()
                && path.extension().and_then(|e| e.to_str()) == Some("js")
                && let Some(name) = path.file_name()
            {
                let dst = sim_out.join(name);
                fs::copy(&path, &dst).map_err(|err| {
                    format!(
                        "failed to copy `{}` to `{}`: {err}",
                        path.display(),
                        dst.display()
                    )
                })?;
            }
        }
    }

    if has_built_artifacts(ngspice_dir) {
        fs::create_dir_all(&sim_out)
            .map_err(|err| format!("failed to create `{}`: {err}", sim_out.display()))?;
        for artifact in ["ngspice.js", "ngspice.wasm"] {
            let src = ngspice_dir.join(artifact);
            let dst = sim_out.join(artifact);
            fs::copy(&src, &dst).map_err(|err| {
                format!(
                    "failed to copy `{}` to `{}`: {err}",
                    src.display(),
                    dst.display()
                )
            })?;
        }
        stage_code_models(ngspice_dir, &sim_out)?;
        println!(
            "Staged ngspice-wasm runtime from `{}` into `{}`",
            ngspice_dir.display(),
            sim_out.display()
        );
    } else {
        for stale in ["ngspice.js", "ngspice.wasm"] {
            let dst = sim_out.join(stale);
            if dst.exists() {
                let _ = fs::remove_file(&dst);
            }
        }
        let _ = fs::remove_dir_all(sim_out.join(CODEMODELS_DIR));
        println!(
            "info: ngspice-wasm artifacts not found in `{}`; skipping `dist/sim/ngspice.{{js,wasm}}` (run `cargo xtask ngspice-wasm` to enable in-browser simulation)",
            ngspice_dir.display()
        );
    }
    Ok(())
}

/// Folder of XSPICE code-model side modules (`*.cm`) and their `codemodels.json` index,
/// next to `ngspice.js` in both the build output and `dist/sim/`.
pub const CODEMODELS_DIR: &str = "codemodels";

/// Copy the code-model libraries and their index, replacing whatever an older build staged.
/// A build without XSPICE has no folder, and then none is staged.
fn stage_code_models(ngspice_dir: &Path, sim_out: &Path) -> Result<(), String> {
    let src = ngspice_dir.join(CODEMODELS_DIR);
    let dst = sim_out.join(CODEMODELS_DIR);
    if dst.exists() {
        fs::remove_dir_all(&dst)
            .map_err(|err| format!("failed to clear `{}`: {err}", dst.display()))?;
    }
    if !src.join("codemodels.json").is_file() {
        return Ok(());
    }
    fs::create_dir_all(&dst)
        .map_err(|err| format!("failed to create `{}`: {err}", dst.display()))?;
    let entries =
        fs::read_dir(&src).map_err(|err| format!("failed to read `{}`: {err}", src.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|err| format!("failed to read code-model entry: {err}"))?
            .path();
        let wanted = matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("cm" | "json")
        );
        if path.is_file()
            && wanted
            && let Some(name) = path.file_name()
        {
            let target = dst.join(name);
            fs::copy(&path, &target).map_err(|err| {
                format!(
                    "failed to copy `{}` to `{}`: {err}",
                    path.display(),
                    target.display()
                )
            })?;
        }
    }
    Ok(())
}

/// Remove `.br` and `.gz` copies of staged files. They were made from an earlier build, and a
/// server that prefers them would keep sending the old page and service worker.
fn remove_compressed_copies(out_dir: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    collect_files_sorted(out_dir, out_dir, &mut files)?;
    for rel in files {
        let is_copy = rel
            .extension()
            .is_some_and(|ext| ext == "br" || ext == "gz")
            && out_dir.join(rel.with_extension("")).is_file();
        // `fixtures/` holds files of its own, such as a gzipped layout.
        if is_copy && !rel.starts_with("fixtures") {
            let path = out_dir.join(&rel);
            fs::remove_file(&path)
                .map_err(|err| format!("failed to remove `{}`: {err}", path.display()))?;
        }
    }
    Ok(())
}

fn compute_bundle_hash(out_dir: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    collect_files_sorted(out_dir, out_dir, &mut files)?;
    files.sort();

    // 64-bit FNV-1a over normalized relative path, byte length, and contents.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for rel in files {
        let rel_str = normalize_rel_path(&rel);
        if rel_str == "sw.js" {
            continue;
        }
        let abs = out_dir.join(&rel);
        let bytes = fs::read(&abs)
            .map_err(|err| format!("failed to read `{}` for cache hash: {err}", abs.display()))?;
        hash = fnv1a_update(hash, rel_str.as_bytes());
        hash = fnv1a_update(hash, &[0xff]);
        hash = fnv1a_update(hash, &(bytes.len() as u64).to_le_bytes());
        hash = fnv1a_update(hash, &bytes);
    }
    Ok(format!("{hash:016x}"))
}

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    const FNV_PRIME: u64 = 0x0100_0000_01b3;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn collect_files_sorted(base: &Path, current: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(current)
        .map_err(|err| format!("failed to read directory `{}`: {err}", current.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("failed to read directory entry: {err}"))?;
        let path = entry.path();
        if path.is_dir() {
            collect_files_sorted(base, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|err| format!("failed to compute relative path: {err}"))?;
            out.push(rel.to_path_buf());
        }
    }
    Ok(())
}

fn normalize_rel_path(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Result<Self, String> {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "lunarschem-xtask-test-{prefix}-{}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).map_err(|err| format!("failed to create temp dir: {err}"))?;
            Ok(Self(dir))
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parses_web_build_options() -> Result<(), String> {
        let empty: Vec<String> = Vec::new();
        assert_eq!(
            WebBuildOptions::parse(&empty)?,
            ParseOutcome::Run(WebBuildOptions::default())
        );

        let custom: Vec<String> = [
            "--release",
            "--stage-only",
            "--require-wasm-opt",
            "--out-dir",
            "custom/dist",
            "--ngspice-dir",
            "custom/sim",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(
            WebBuildOptions::parse(&custom)?,
            ParseOutcome::Run(WebBuildOptions {
                release: true,
                stage_only: true,
                require_wasm_opt: true,
                out_dir: PathBuf::from("custom/dist"),
                ngspice_dir: PathBuf::from("custom/sim"),
            })
        );

        let help = vec!["--help".to_owned()];
        assert_eq!(WebBuildOptions::parse(&help)?, ParseOutcome::Help);

        let missing_dir = vec!["--out-dir".to_owned()];
        assert!(WebBuildOptions::parse(&missing_dir).is_err());

        let missing_sim_dir = vec!["--ngspice-dir".to_owned()];
        assert!(WebBuildOptions::parse(&missing_sim_dir).is_err());

        let unknown = vec!["--bogus".to_owned()];
        assert!(WebBuildOptions::parse(&unknown).is_err());
        Ok(())
    }

    #[test]
    fn stage_web_assets_stamps_deterministic_cache_hash_and_busts_on_wasm_change()
    -> Result<(), String> {
        let temp = TempDirGuard::new("stage")?;
        let out_dir = temp.0.join("dist");
        let missing_sim = temp.0.join("missing-sim");
        let pkg_dir = out_dir.join("pkg");
        fs::create_dir_all(&pkg_dir).map_err(|err| err.to_string())?;
        fs::write(
            pkg_dir.join("lunarschem_web.js"),
            b"export default function() {}",
        )
        .map_err(|err| err.to_string())?;
        fs::write(pkg_dir.join("lunarschem_web_bg.wasm"), b"wasm-v1")
            .map_err(|err| err.to_string())?;

        // Tests run with cwd = xtask crate root or workspace root; resolve repo root cleanly.
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let web_src = manifest_dir.join("..").join("apps/lunarschem-web");

        let v1 = stage_web_assets(&web_src, &missing_sim, &out_dir)?;
        assert_eq!(v1.len(), 16);
        assert!(
            v1.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );

        for expected in [
            "index.html",
            "favicon.ico",
            "icons/favicon.svg",
            "icons/favicon-32.png",
            "manifest.webmanifest",
            "sw.js",
            "icons/icon.svg",
            "icons/icon-192.png",
            "icons/icon-512.png",
            "icons/icon-maskable-512.png",
            "icons/apple-touch-icon-180.png",
        ] {
            assert!(
                out_dir.join(expected).is_file(),
                "missing staged file `{expected}`"
            );
        }
        assert!(!out_dir.join("sim/ngspice.wasm").exists());

        let sw_text = fs::read_to_string(out_dir.join("sw.js")).map_err(|err| err.to_string())?;
        assert!(!sw_text.contains(CACHE_VERSION_PLACEHOLDER));
        assert!(sw_text.contains(&v1));

        // Every icon that the page links is there, and kept for use without a network.
        let page = fs::read_to_string(out_dir.join("index.html")).map_err(|err| err.to_string())?;
        let links = page
            .lines()
            .filter(|line| line.contains("<link rel=\"icon\""));
        let icons: Vec<&str> = links
            .filter_map(|line| line.split("href=\"").nth(1)?.split('"').next())
            .collect();
        assert_eq!(icons.len(), 3, "{icons:?}");
        for icon in icons {
            assert!(out_dir.join(icon).is_file(), "{icon}");
            assert!(sw_text.contains(&format!("\"{icon}\"")), "{icon}");
        }

        // Re-running over the exact same staged directory yields the identical hash.
        let v1_repeat = stage_web_assets(&web_src, &missing_sim, &out_dir)?;
        assert_eq!(v1, v1_repeat);

        // The page knows the size of the engine, so that it can say how far the download is.
        let page = fs::read_to_string(out_dir.join("index.html")).map_err(|err| err.to_string())?;
        assert!(!page.contains(ENGINE_BYTES_PLACEHOLDER));
        assert!(page.contains(&format!("Number(\"{}\")", b"wasm-v1".len())));

        // Changing the WASM artifact must bust the stamped Service Worker cache version.
        fs::write(pkg_dir.join("lunarschem_web_bg.wasm"), b"wasm-v2")
            .map_err(|err| err.to_string())?;
        let v2 = stage_web_assets(&web_src, &missing_sim, &out_dir)?;
        assert_ne!(v1, v2);

        // Staging built ngspice-wasm artifacts copies them into `dist/sim/` and busts `sw.js`.
        let sim_dir = temp.0.join("ngspice-wasm");
        fs::create_dir_all(&sim_dir).map_err(|err| err.to_string())?;
        fs::write(sim_dir.join("ngspice.js"), b"function createNgspice(){}")
            .map_err(|err| err.to_string())?;
        fs::write(sim_dir.join("ngspice.wasm"), b"ngspice-v1").map_err(|err| err.to_string())?;
        let v3 = stage_web_assets(&web_src, &sim_dir, &out_dir)?;
        assert!(out_dir.join("sim/ngspice.js").is_file());
        assert!(out_dir.join("sim/ngspice.wasm").is_file());
        assert_ne!(v2, v3);

        fs::write(sim_dir.join("ngspice.wasm"), b"ngspice-v2").map_err(|err| err.to_string())?;
        let v4 = stage_web_assets(&web_src, &sim_dir, &out_dir)?;
        assert_ne!(v3, v4);
        assert!(!out_dir.join("sim/codemodels").exists());

        // An XSPICE build's code models and index are staged and bust the cache; a later
        // build without them leaves none behind.
        let cm_dir = sim_dir.join(CODEMODELS_DIR);
        fs::create_dir_all(&cm_dir).map_err(|err| err.to_string())?;
        fs::write(cm_dir.join("digital.cm"), b"\0asm-digital").map_err(|err| err.to_string())?;
        fs::write(
            cm_dir.join("codemodels.json"),
            br#"{"version":1,"libraries":{}}"#,
        )
        .map_err(|err| err.to_string())?;
        fs::write(cm_dir.join("notes.txt"), b"not staged").map_err(|err| err.to_string())?;
        let v5 = stage_web_assets(&web_src, &sim_dir, &out_dir)?;
        assert!(out_dir.join("sim/codemodels/digital.cm").is_file());
        assert!(out_dir.join("sim/codemodels/codemodels.json").is_file());
        assert!(!out_dir.join("sim/codemodels/notes.txt").exists());
        assert_ne!(v4, v5);
        fs::remove_dir_all(&cm_dir).map_err(|err| err.to_string())?;
        // A compressed copy of an earlier build must not outlive it.
        fs::write(out_dir.join("sw.js.br"), b"old").map_err(|err| err.to_string())?;
        stage_web_assets(&web_src, &sim_dir, &out_dir)?;
        assert!(!out_dir.join("sw.js.br").exists());
        assert!(!out_dir.join("sim/codemodels").exists());
        Ok(())
    }

    /// A first visit loads the app before its service worker is there, and the app did not start
    /// offline after it: the worker has to know the files, and the page has to ask for them.
    #[test]
    fn the_service_worker_knows_the_files_of_the_app() -> Result<(), String> {
        let temp = TempDirGuard::new("app-files")?;
        let out_dir = temp.0.join("dist");
        let snippets = out_dir.join("pkg/snippets/app-1");
        fs::create_dir_all(&snippets).map_err(|err| err.to_string())?;
        fs::write(snippets.join("inline0.js"), b"").map_err(|err| err.to_string())?;
        fs::write(out_dir.join("pkg/app_bg.wasm"), b"").map_err(|err| err.to_string())?;
        let web_src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../apps/lunarschem-web");
        stage_web_assets(&web_src, &temp.0.join("missing-sim"), &out_dir)?;

        let read = |name: &str| fs::read_to_string(out_dir.join(name)).map_err(|e| e.to_string());
        let worker = read("sw.js")?;
        assert!(
            worker.contains(r#"["./pkg/app_bg.wasm", "./pkg/snippets/app-1/inline0.js"]"#),
            "{worker}"
        );
        assert!(
            worker.contains("keep-app-files") && read("index.html")?.contains("keep-app-files")
        );
        Ok(())
    }
}
