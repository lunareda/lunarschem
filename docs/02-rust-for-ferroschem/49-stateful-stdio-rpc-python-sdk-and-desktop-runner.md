# 49. Stateful Stdio RPC (`ferroschem-cli rpc`), the `ferroschem` Python SDK, and the Opt-In Desktop Runner

## Concept & Mental Model

### EDA Context: External Scientific Scripting Without Embedding CPython
IC engineers frequently build parametric circuit generators, corner sweeps, and post-simulation analysis scripts using Python (and optionally `numpy`/`scipy`). Embedding CPython inside FerroSchem's core Rust crates would break `wasm32-unknown-unknown` compilation, bloat distribution binaries, and violate FerroSchem's pure-Rust sandbox guarantees.

Instead, FerroSchem keeps all Rust crates 100% pure Rust and provides a **zero-dependency Python 3.9+ SDK** (`python/ferroschem/`) that speaks **newline-delimited JSON-RPC 2.0** to two symmetric backends:
1. **`ferroschem.connect()` (Live Desktop):** Talks to [`ControlServer`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/mcp/src/control_server.rs) over `127.0.0.1` using the per-launch `0o600` discovery file (`session.json`) and 256-bit bearer token, so a Python script can build or modify a schematic live inside the open Desktop window.
2. **`ferroschem.headless()` (Batch / CI / Generators):** Spawns [`ferroschem-cli rpc`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-cli/src/rpc.rs) over private stdin/stdout pipes, keeping one stateful `Session` (including undo history, loaded symbols, and simulation results) alive across an entire Python script.

### Rust & Python Pattern: Shared Framing + Atomic `BatchBuilder` + Strict Opt-In Runner
- **Shared JSON-RPC framing:** [`crates/mcp/src/server.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/mcp/src/server.rs) exports `read_bounded_line`, `LineRead`, and `write_json_line` (`MAX_RPC_LINE_BYTES = 4 MiB`), so both `McpServer` and `ferroschem-cli rpc` enforce identical line caps and parse-error recovery.
- **Atomic `with s.atomic("...") as b:`:** [`BatchBuilder`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/python/ferroschem/session.py) queues Python edits and commits them as one `edit.batch` on clean `__exit__` (or discards them if a Python exception occurs), giving Python scripts the exact same single-undo guarantee as UI and Lua edits.
- **Security boundary for Desktop `.py` execution:** [`PlatformRequest::RunPythonScript`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/app/tabs.rs) is strictly an explicit user-triggered UI action — it is **never** registered in `command_catalog()`, never exposed to AI/MCP tools, never auto-executed when opening a schematic, and cleanly rejected in [`apps/ferroschem-web/src/bridge.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/bridge.rs) in favor of sandboxed Lua.

---

## Code Walkthrough

### 1. Stateful `ferroschem-cli rpc` (`apps/ferroschem-cli/src/rpc.rs`)
[`serve_rpc_io`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-cli/src/rpc.rs) loops over bounded stdin lines and dispatches `"ping"`, `"execute"`, and `"shutdown"` against one `Session`. Before `"execute"`, it preloads referenced symbols and hierarchical subcircuits from `--lib` / project directories (`preload_symbols_from_commands`, `autoload_hierarchy_for_netlist`), and after mutating commands (`doc.load`, `sch.instance.place`, `edit.batch`, `script.eval`, `hier.descend`) it calls `autoload_referenced_symbols`.

### 2. Pure-Stdlib Python SDK (`python/ferroschem/`)
- [`transport.py`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/python/ferroschem/transport.py): `ControlChannelTransport` (enforcing loopback hosts and `64 KiB` discovery reads) and `HeadlessRpcTransport` (managing `ferroschem-cli rpc` subprocesses with clean `"shutdown"` + terminate/kill teardown).
- [`session.py`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/python/ferroschem/session.py): `Session` (`Client`), `BatchBuilder`, and `Waveform` (with lazy `to_numpy()` requiring optional `numpy` only when called).

### 3. Non-Blocking Desktop `.py` Runner (`apps/ferroschem-desktop/src/python_host.rs`)
[`DesktopPythonHost`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-desktop/src/python_host.rs) spawns `python3 <script>` on a background thread with `FERROSCHEM_SESSION_FILE` and `PYTHONPATH` (pointing at `python/`), drains stdout and stderr on separate `1 MiB`-capped reader threads to avoid pipe deadlocks, polls an `AtomicBool` cancel flag and timeout (`1s`–`300s`) alongside `child.try_wait()`, kills and reaps on cancel/timeout, and wakes `egui::Context` on completion.

---

## Verification

- `cargo test -p ferroschem-cli`: unit tests in `rpc::tests` + [`apps/ferroschem-cli/tests/rpc_cli.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-cli/tests/rpc_cli.rs), which also executes `python3 -m unittest discover -s python/ferroschem/tests -v` against the compiled `ferroschem-cli` binary (including `connect()`, `headless()`, `atomic()` undo/redo, Lua eval, SVG/PNG rendering, and live `ngspice` `.op` + `.tran` `Waveform` sampling).
- `cargo test -p ferroschem-desktop`: verifies `DesktopPythonHost` mutating a live `ControlServer` + `Session` via `ferroschem.connect()`, prompt cancellation of a sleeping script, and clean errors when `--no-control` or missing script paths occur.
- `cargo test -p ferroschem-web`: verifies `PlatformRequest::RunPythonScript` is cleanly rejected on Web with a Lua recommendation.
