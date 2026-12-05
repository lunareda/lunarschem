# 48. Sandboxed Lua (`piccolo`), the Stackless Host Trampoline, and `script.eval`

## Concept & Mental Model

### EDA Context: Native Parametric Expressions and Macro Generators
In legacy `xschem`, schematic attributes (`tcleval(...)`) and automation scripts rely on Tcl. FerroSchem supports that workflow cleanly through the `compat-xschem` feature, while giving native `.fsch`/`.fsym` designs and interactive circuit generators a fast, modern, strongly sandboxed language that runs identically on Desktop, CLI, MCP, and `wasm32`: **Lua 5.4** via **`piccolo`** (MIT-licensed, 100% pure Rust, stackless, and fuel-budgeted).

Two surfaces complement each other:
1. **Inline `lua(...)` expressions** inside schematic/symbol properties and labels (e.g., `W=lua(to_eng(W * 1e-6))`, `T {lua(name .. '=' .. to_eng(R_OHM))}`): evaluated alongside `tcleval(...)` through `L0 core::InlineEvaluator`, with `props`, `pdk`, `ctx`, top-level numeric shortcuts, `tonumber`, `to_eng`, and `from_eng`.
2. **Stateful `script.eval` macro scripts**: Lua generator scripts using `ferroschem.place(...)`, `ferroschem.add_wire(...)`, `ferroschem.set_prop(...)`, `ferroschem.list_instances()`, `ferroschem.nets()`, `ferroschem.netlist_spice()`, `ferroschem.get_var(...)`, and `ferroschem.exec(id, params)` — all executing inside a single atomic transaction with **one grouped undo step**, full rollback on error or fuel exhaustion, and automatic AI review-before-apply staging when `source == "ai"`.

### Rust Pattern: Bridging `'static` VM Callbacks to `&mut dyn ScriptHost` Without `unsafe`
A Lua VM (`piccolo::Lua`) enforces `'static` closures on registered callbacks (`Callback::from_fn`), whereas FerroSchem's engine session is a short-lived `&mut dyn ScriptHost` (`&mut Session`). Holding a raw pointer or transmuting lifetimes would violate `#![forbid(unsafe_code)]`.

Because `piccolo` is a **stackless** VM (`Executor::step` + `Fuel`), we solve this safely with a **cooperative trampoline**:

```text
Lua script calls ferroschem.exec(id, params)
   │
   ▼  Callback::from_fn (inside Lua::enter)
Writes HostRequest::Exec{id, params} into Rc<RefCell<BridgeState>>
Calls exec.fuel().interrupt()
Returns CallbackReturn::Sequence(WaitHostSeq)
   │
   ▼  Executor::step returns immediately (paused cleanly!)
Rust outer loop extracts HostRequest, calls host.exec_command(&id, &params)
Writes Result<JsonValue, ScriptError> into BridgeState::Response
Loops to call Executor::step again
   │
   ▼  WaitHostSeq::poll resumes inside Lua::enter
Reads BridgeState::Response:
  - Ok(json) -> json_to_lua -> SequencePoll::Return (Lua receives table/scalar!)
  - Err(msg) -> Lua error (catchable by Lua pcall!)
```

Two details make this completely safe under `unsafe_code = "forbid"`:
- `#[derive(gc_arena::Collect)] #[collect(require_static)]` tells `piccolo`'s garbage collector that `WaitHostSeq` holds only `'static` data (`Rc<RefCell<BridgeState>>`) and no GC-managed `'gc` pointers.
- Every `RefCell::try_borrow_mut()` returns a `ScriptError` / Lua error instead of panicking, and `MAX_SCRIPT_COMMANDS = 2048` is checked in the Rust outer loop so even `while true do pcall(...) end` cannot bypass command caps.

---

## Code Walkthrough

### 1. Feature-Independent Engineering Helpers (`crates/script/src/eng.rs`)
Previously `from_eng` and `format_sig_figs` lived inside `tcl/eng.rs` behind `#[cfg(feature = "compat-xschem")]`. Moving the pure number parser/formatter into [`crates/script/src/eng.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/eng.rs) lets both `compat-xschem` Tcl and `lua` share one canonical implementation even when compiled independently (`--no-default-features --features lua`).

### 2. Bounded JSON ↔ Lua Conversion (`crates/script/src/lua/convert.rs`)
[`lua_to_json`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/lua/convert.rs#L48-L83) enforces `MAX_CONVERT_DEPTH = 32`, `MAX_TABLE_ENTRIES = 8192`, non-finite float rejection (`NaN`/`Inf`), and table cycle detection via an ancestor pointer-identity stack (`Gc::as_ptr(table.into_inner()) as usize`):
- Empty Lua tables `{}` map to JSON `{}` (needed for empty command parameter tables like `ferroschem.exec("net.list", {})`).
- Dense `1..=len` integer tables `{10, 20}` map to JSON arrays `[10, 20]`.
- String-keyed tables map to JSON objects.

### 3. Multi-Span `lua(...)` Inline Evaluation (`crates/script/src/lua/mod.rs`)
[`expand_lua_spans`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/lua/mod.rs#L41-L67) scans for word-boundary `lua(` spans while respecting Lua quotes (`"..."`, `'...'`), long brackets (`[[...]]`, `[=[...]=]`), and `--` comments, preserving adjacent SPICE bus brackets like `BUS[3:0]`. [`eval_lua_inline`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/lua/mod.rs#L71-L154) tries `return ({body})` first so both `lua(W * 2)` and multi-statement `lua(local a = ...; return a)` work seamlessly inside a fresh sandboxed `Lua::core()` (`io`, `os`, `debug`, `loadfile`, and `dofile` are all `nil`), and plugs into [`RuntimeEvaluator`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/runtime.rs#L172-L209).

### 4. Atomic `script.eval` Command (`crates/engine/src/script.rs`)
[`Session::cmd_script_eval`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/script.rs#L78-L102) supports `"lang": "lua"` (default) and `"lang": "tcl"`:
- **Borrow split:** `pdk_vars` and `limits` are copied from `self.script_runtime` before constructing `SessionCommandHost { session: self, ... }`.
- **Forbidden commands:** Blocks re-entrant `script.eval`, `edit.batch`, `edit.{undo,redo,history.goto}`, `doc.load`, `hier.{descend,ascend}`, and `ai.*` mutation commands inside scripts.
- **Atomic rollback & grouped undo:** Snapshots session state before execution and sets `self.in_batch = true` + `self.in_script = true`. Any Lua syntax error, runtime error, or fuel exhaustion restores the exact pre-script document, selection, and history. On success, all mutating steps commit as **one grouped undo step** (or stage as one AI `StagedProposal` when `source` is `"ai"` and `ai_review_before_apply` is enabled).

---

## Verification

- `cargo test -p ferroschem-script` (23 tests): covers multi-span `lua(...)`, SPICE bracket preservation, non-shadowing stdlib shortcuts, fuel exhaustion (`LimitExceeded`), sandbox `nil` checks (`io`, `os`, `debug`, `loadfile`, `dofile`), JSON/table conversion + cycle rejection, `pcall` catching host errors, and `print` capture.
- `cargo test -p ferroschem-engine` (42 unit + 3 integration tests): covers end-to-end Lua resistor-divider generation with inline `lua(...)` netlisting & SVG rendering, 1-step undo/redo, full rollback on error, forbidden command blocking, AI review-before-apply staging + approval, and `lang: "tcl"`.
- Feature-matrix & `wasm32` checks: `--no-default-features`, `--features lua`, `--features compat-xschem`, and `cargo check --target wasm32-unknown-unknown` across `core`, `script`, `netlist`, `render`, `engine`, and `web`.
