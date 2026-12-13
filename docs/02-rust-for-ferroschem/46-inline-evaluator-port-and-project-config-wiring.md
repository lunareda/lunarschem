# 46. The `InlineEvaluator` Port, Project Config Wiring & Diagnostics

In **M9 Phase 3A**, we connect [`crates/script`](../../crates/script/src/lib.rs) into [`crates/netlist`](../../crates/netlist/src/lib.rs), [`crates/render`](../../crates/render/src/lib.rs), [`crates/engine`](../../crates/engine/src/lib.rs), and [`apps/ferroschem-cli`](../../apps/ferroschem-cli/src/main.rs) without violating `cargo xtask layers` or dragging scripting dependencies into `L1`.

---

## 1. Dependency Inversion via `L0 core::eval`

`netlist`, `render`, and `script` all sit at layer **`L1`**, and `xtask layers` forbids same-layer dependencies (`L1 -> L1`). Instead of adding another layer or duplicating traits, [`crates/core/src/eval.rs`](../../crates/core/src/eval.rs) defines the language-agnostic port:

- [`EvalContext<'a>`](../../crates/core/src/eval.rs#L6-L13) passes read-only circuit context (`instance`, `symbol`, `schematic_name`, `hier_path`).
- [`InlineEvaluator`](../../crates/core/src/eval.rs#L17-L24) exposes `needs_eval(&str) -> bool` (fast-path skip when no `tcleval(` or future `lua(` exists) and `eval_inline(&mut self, input, ctx)`.

`L1 script` implements this port on [`RuntimeEvaluator`](../../crates/script/src/exec/runtime.rs#L99-L145), bridging `xschem getprop` / `translate` / `sim_sch_path` / `raw value` back into `ScriptHost`. Meanwhile, `L1 netlist` and `L1 render` remain 100% independent of `toml`, `regex-lite`, and future Lua VMs.

---

## 2. Two-Pass Expansion & Multi-Span `tcleval(...)`

In real `xschem` components (for example, `res.sym` or `code.sym`), attributes combine `@token` placeholders with inline Tcl spans:

1. **Pass 1 (`@token` substitution):** `@name`, `@pinlist`, `@value`, `@W`, `@L`, and `@#n:attr` resolve first inside [`format_spice_instance_with_evaluator`](../../crates/netlist/src/spice_out/spice_format.rs#L170-L280) and [`expand_template_with_evaluator`](../../crates/render/src/drawing/template.rs#L121-L145).
2. **Pass 2 (`tcleval(...)` span evaluation):** [`TclInterp::expand_tcleval_spans`](../../crates/script/src/tcl/eval.rs#L106-L124) scans strictly for balanced `tcleval(...)` spans (respecting `{...}`, `"..."`, `\`, and nested `(` `)`), running Tcl `subst` **only** inside each span so adjacent SPICE bus syntax like `BUS[3:0]` or `R1[0]` stays untouched. Each top-level evaluation resets `self.steps = 0` so large schematics with hundreds of instances never exhaust `max_eval_steps`.

Error policy matches each consumer's needs:
- **Canvas (`L1 render`):** Falls back gracefully to the pre-evaluation text so missing simulation vectors (e.g. `display_fet_params` before `.op`) never blank the schematic.
- **SPICE Netlisting (`L1 netlist`):** Records [`ConnectivityDiagnostic::ScriptEvalError`](../../crates/netlist/src/connect/connectivity.rs#L136-L141) and keeps fallback text by default, or fails hard with `NetlistError::ScriptEval` when `strict_scripts: true` (`--strict`).

---

## 3. Bounded Upward Project Discovery & `Session` Wiring

- [`discover_project_files`](../../crates/script/src/config/discover.rs#L21-L55) walks upward at most `DEFAULT_DISCOVERY_MAX_DEPTH = 5` directories from the schematic folder, stopping immediately at the first `ferroschem.toml`/`xschemrc` root, `.git`, or `$HOME` so unrelated ancestor configs never leak in.
- [`crates/engine/src/project.rs`](../../crates/engine/src/documents/project.rs) owns `Session::script_runtime` and exposes `project.config.get`, `project.config.load_toml`, `project.config.load_xschemrc`, and `project.migrate_xschemrc`, while `netlist.spice`, `view.render`, and `sim.prepare` wire `RuntimeEvaluator` and merge `project_config().pdk.vars`.
- [`apps/ferroschem-cli`](../../apps/ferroschem-cli/src/design/netlist.rs) adds `--rcfile`, `--project`, `--no-rcfile`, and `--strict` on `netlist`, and auto-loads `XSCHEM_LIBRARY_PATH` / `[libraries].search_paths` from discovered configs.
