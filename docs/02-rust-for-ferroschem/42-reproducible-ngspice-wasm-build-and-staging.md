# 42. Reproducible `ngspice-wasm` Compilation & Web `dist/sim/` Staging

Desktop FerroSchem spawns your system `ngspice` binary directly. Inside a browser, there is no OS process spawning—so **M8 Phase 5A** adds a reproducible build pipeline (`cargo xtask ngspice-wasm` + [`scripts/build-ngspice-wasm.sh`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/scripts/build-ngspice-wasm.sh)) that compiles pinned official BSD-3-Clause `ngspice` C source into WebAssembly (`ngspice.js` + `ngspice.wasm`), smoke-tests it in Node.js, and stages it automatically during `cargo xtask web`.

---

## 1. EDA / Browser Architecture: Batch `ngspice` in Emscripten `MEMFS`

When compiling a classic C simulator with **Emscripten** (`emcc`), four build choices keep the output fast, portable, and compatible with static hosting (such as GitHub Pages):

1. **Disable native OS subsystems (`--without-x --with-readline=no --with-fftw3=no --disable-openmp`):**
   - Browser WebAssembly has no X11 window server or terminal line editor; FerroWave renders plots in Rust.
   - Disabling OpenMP avoids `SharedArrayBuffer` / pthreads, which would require special `COOP`/`COEP` HTTP headers that static hosts often cannot set. Keeping `ngspice` single-threaded inside a **Web Worker** keeps the UI responsive without header restrictions.
2. **Standard SPICE physics without XSPICE dynamic plugins (`--disable-xspice --disable-cider --disable-osdi`):**
   - Standard SPICE already includes passives, dependent/behavioral sources, diodes, BJTs, JFETs, and IC MOSFET models (`BSIM3`, `BSIM4`, `BSIMSOI`, `EKV`, `HiSIM`), while avoiding `dlopen`-style `.cm` plugin complexity in WASM.
3. **`MODULARIZE=1` + `INVOKE_RUN=0` + `EXIT_RUNTIME=0`:**
   - Wraps `ngspice.js` into a reusable `createNgspice()` factory instead of auto-running on load. Each simulation creates a fresh WASM instance, writes `/work/deck.cir` into Emscripten's in-memory **`MEMFS`**, calls `callMain(["-b", "-r", "/work/out.raw", "/work/deck.cir"])`, and reads `/work/out.raw` back out—preventing stale C global state across runs.
4. **Separate `./configure` from Emscripten `-s` link flags (plus upstream `--disable-xspice` fix):**
   - Passing `-sMODULARIZE=1` during `emconfigure ./configure` breaks Autotools compiler probes, and `libtool` strips bare `-s...` flags during linking. [`scripts/build-ngspice-wasm.sh`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/scripts/build-ngspice-wasm.sh) therefore runs `configure` cleanly with `CFLAGS="-O2"`, builds static archives with `emmake make`, and injects a tiny `emcc-link.sh` wrapper via `CCLD=...` for the final `ngspice.js` + `ngspice.wasm` link.
   - Upstream `ngspice-47` also leaves a `#else` `case OPT_ENH_RSHUNT:` branch in `src/spicelib/analysis/cktsopt.c` even though `OPT_ENH_RSHUNT` is only declared under `#ifdef XSPICE` in `optdefs.h`; the build script removes that dead `#else` block deterministically before compiling.

---

## 2. Rust Pattern: Pure Command-Arg Builders & Path Validation in `xtask`

[`xtask/src/ngspice_wasm.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/xtask/src/ngspice_wasm.rs) keeps CLI parsing and Docker command construction pure and unit-tested before spawning any external tool:

- **`NgspiceBuildMode::{Auto, Local, Docker}`:** Automatically picks `emcc` on `PATH` when available, or falls back to `docker run ... emscripten/emsdk:3.1.74` mounted at `/workspace`.
- **`resolve_repo_relative_path`:** Normalizes `Component::CurDir` / `Component::ParentDir` segments and rejects paths outside the repository root so Docker volume mounts never silently miss their output path.
- **Zero `unwrap()` / `panic!`:** Even build scripts in `xtask` inherit `[lints] workspace = true` (`unwrap_used = "deny"`), returning clear `Result<..., String>` diagnostics.
- **Node.js `MEMFS` Smoke Test:** After compilation, `smoke_test_script_source` runs a real 2-node RC `.op` + `.tran` deck through `createNgspice`, handles Emscripten's `ExitStatus { status: 0 }` cleanly, and asserts a valid SPICE `.raw` header (`Title:`, `Plotname:`, `Variables:`).

---

## 3. Integrating `dist/sim/` into `cargo xtask web` Cache Busting

[`xtask/src/web.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/xtask/src/web.rs) stages `dist/sim/` right **before** `compute_bundle_hash(out_dir)`:

- If `target/ngspice-wasm/ngspice.{js,wasm}` exist (or `--ngspice-dir <path>`), both files are copied into `dist/sim/`.
- If they have not been built yet, `cargo xtask web` logs a helpful hint and skips them so regular Rust/UI web builds never block on Emscripten.
- Any change to `ngspice.wasm` automatically changes the 64-bit FNV-1a `CACHE_VERSION` stamped into `sw.js`, guaranteeing offline PWA caches invalidate cleanly.
