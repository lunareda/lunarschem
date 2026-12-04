# 47. Sanitized `.spiceinit`/OSDI Staging & Opt-In `tclsh` Fallback

In **M9 Phase 3B**, we complete the PDK execution story across [`crates/sim`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/spiceinit.rs) and [`crates/script`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/host.rs) while preserving FerroSchem's sandbox guarantees on both Desktop and `wasm32`.

---

## 1. Allowlist-Sanitized `.spiceinit` / `spinit` & OSDI Staging

Real open-source PDKs rely on simulator startup files before any netlist runs:
- **Sky130 (`spinit`):** sets `ngbehavior=hsa`, `skywaterpdk`, `ng_nomodcheck`, `option klu`, and inline `;` comments.
- **IHP SG13G2 (`.spiceinit`):** configures `setcs sourcepath = ( $sourcepath $PDK_ROOT/$PDK/... )` and pre-loads six compiled Verilog-A models (`osdi '$PDK_ROOT/$PDK/libs.tech/ngspice/osdi/*.osdi'`).

Because `ngspice` init scripts can execute OS commands (`shell`, `!`, backticks) if left unvalidated, [`sanitize_spiceinit`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/spiceinit.rs#L65-L157) enforces a strict allowlist:
- Strips inline `;` comments outside quotes and rejects shell metacharacters (`` ` ``, `$(`, `&&`, `||`, `|`, `!`).
- Permits only safe `set`/`setcs`/`unset` variables, `option`/`options`, `.osdi` (`osdi`/`pre_osdi`), and `.cm` (`codemodel`) directives, expanding trusted PDK variables (`$PDK_ROOT`, `$PDK`) while keeping `$sourcepath` intact.
- Emits two outputs:
  1. `text` — complete native `.spiceinit` staged into `TempRunDir` (`HOME` + `SPICE_USERINIT_DIR` isolated; plain runs with no `.spiceinit` keep `-n`). If `working_dir` itself contains an untrusted `.spiceinit`, `NativeNgspiceBackend` executes inside `run_dir` instead so it can never be picked up accidentally.
  2. `wasm_text` — `wasm32`-safe subset omitting native `.osdi`/`.cm` loads and attaching clear diagnostics explaining that native OSDI models require Desktop or `sim-bridge`.

---

## 2. Opt-In Desktop `NativeTclFallbackHost` (`tclsh`)

Inside [`crates/script/src/host.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/host.rs#L189-L315), [`NativeTclFallbackHost`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/host.rs#L191-L295) implements `TclFallbackHost` with bounded stdout/stderr reader threads and timeout enforcement. [`ScriptRuntime::eval_tcl_with_fallback`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/runtime.rs#L116-L143) always runs the pure-Rust sandboxed `TclInterp` first and delegates to `tclsh` **only** when `ProjectConfig.scripts.allow_tcl_fallback` is explicitly `true` and pure-Rust fails with `ScriptError::Eval` (never bypassing `LimitExceeded` or `InputTooLarge`).
