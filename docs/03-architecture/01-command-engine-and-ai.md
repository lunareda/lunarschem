# 1. The Command Engine & AI-First Design

Open [`crates/engine/src/lib.rs`](../../crates/engine/src/lib.rs). Even in our tiny scaffold, you can see the core architectural idea of FerroSchem:

```rust
pub struct Session {
    pub schematic: Schematic,
}

impl Session {
    /// Run a command by id with JSON parameters. Never opens a dialog.
    pub fn execute(&mut self, id: &str, _params: &Value) -> Result<Value, EngineError> {
        match id {
            "sch.wire.count" => Ok(Value::from(self.schematic.wires.len())),
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }
}
```

## Why "Everything is a Command"?

In traditional desktop apps, clicking a toolbar button runs a callback right inside the GUI code that directly mutates the schematic. That makes it almost impossible for an AI agent, a CLI script, or an automated test to do what a human does.

In FerroSchem, **every action is a named command** (like `"sch.wire.add"`, `"sch.instance.place"`, `"netlist.spice"`) that takes a JSON input (`serde_json::Value`) and returns a JSON output (`Result<Value, EngineError>`):

```mermaid
flowchart TD
    UI["Desktop / Web UI<br/>(Buttons, Shortcuts, Canvas)"] -->|JSON Command| Engine["Session::execute(id, params)"]
    CLI["ferroschem-cli<br/>(Headless Scripts & CI)"] -->|JSON Command| Engine
    MCP["External AI Agents<br/>(Claude Code, Antigravity via MCP)"] -->|JSON Command| Engine
    Chat["Built-in Assistant Panel<br/>(With Review-Before-Apply)"] -->|JSON Command| Engine
    Engine --> Core["Schematic Data Model + Undo Stack"]
```

Notice the Rust signature on `execute`:
```rust
pub fn execute(&mut self, id: &str, _params: &Value) -> Result<Value, EngineError>
```
- `&mut self`: A **mutable borrow** of the `Session` (because commands can modify `self.schematic` and the undo history).
- `id: &str`: A **borrowed string slice** naming the command (no memory allocation needed just to pass `"sch.wire.count"`).
- `_params: &Value`: A **shared (read-only) borrow** of the JSON parameters.
- `Result<Value, EngineError>`: Always returns either a JSON result (`Ok(...)`) or a structured error (`Err(...)`)—never a crash and never a blocking pop-up dialog.

## Read-Only Connectivity & Netlisting Commands (M3)

In Milestone M3, `Session::execute` gained three pure, `wasm32`-clean inspection and netlisting commands shared identically by the UI, CLI, and future AI/MCP adapters:
- `"net.list"` — Extracts the active schematic's `ConnectivityGraph` and returns net summaries (`bus_width`, globals, ports, wire/pin counts), port list, `wire_to_net`, `pin_to_net`, and diagnostics.
- `"net.inspect"` (`{ "name": "<net>" }`) — Returns full membership for a single net, including expanded bus signals, `wire_indices`, `device_pins`, and `label_instances`.
- `"netlist.spice"` (`{ "top_is_subckt": ..., "hierarchical": ... }`) — Generates flat or hierarchical SPICE netlists along with discovered `.subckt` names, `.global` nets, and diagnostics.

## Command Registry, Canonical Selection, and Bounded History (M4 Phase 1)

In M4 Phase 1 ([ADR 0005](../../plan/adr/0005-editing-commands-history-and-selection.md)), `crates/engine` is modularized into `lib.rs`, `sheet.rs`, `query.rs`, `selection.rs`, `history.rs`, and `registry.rs`:
- **Self-describing catalog (`cmd.list` / `Session::is_enabled`):** Every command declares a dotted id, label, category, `mutates` flag, JSON parameter schema, and runtime enablement rule.
- **Canonical selection (`sel.get`, `sel.set`, `sel.clear`, `sel.all`, `sel.box`):** `Session::selection` (`SelectionSet`) is the single source of truth across UI, CLI, and agent callers.
- **Unified bounded history (`edit.undo`, `edit.redo`, `edit.history.list`, `edit.history.goto`):** A `VecDeque<HistoryEntry>` capped at `128` entries / `200,000` objects stores `{ label, command_id, is_group, step_count, document, document_name, selection }` per hierarchy sheet, while `Session::revision()` increments monotonically so UI caches refresh automatically.

## Schematic Editing Commands & Atomic Batches (M4 Phase 2)

M4 Phase 2 adds the core schematic editing surface in `edit_wire.rs`, `edit_instance.rs`, and `edit.rs`:
- **Wires (`sch.wire.add`, `sch.wire.move`, `sch.wire.delete`):** Grid snapping, `direct` / `manhattan_h` / `manhattan_v` routing, and default T-junction wire splitting (`split: true`).
- **Instances (`sch.instance.place`, `sch.instance.move`, `sch.instance.rotate`, `sch.instance.flip`, `sch.instance.delete`):** Symbol `template=` seeding, auto-incrementing designators (`R1` → `R2`), and exact D4 world-axis mirroring.
- **Properties, Multi-Object Edits & Export (`sch.prop.{set,remove}`, `edit.{delete,move,batch}`, `doc.{export,grid.set}`):** `edit.batch` executes multi-step edits with `in_batch` history suppression, full state rollback on mid-batch failure, and single grouped undo/redo entries (`is_group: true`, `step_count`).

## Review-Before-Apply Staging & Structural Diffs (M6 Phase 1)

In M6 Phase 1 ([ADR 0007](../../plan/adr/0007-assistant-panel-and-review-before-apply.md)), `crates/engine` adds `diff.rs` and `review.rs` so AI edit safety lives directly in `L2` and applies uniformly across UI, CLI, MCP, and the built-in assistant:
- **Config (`ai.config.get`, `ai.config.set`):** `ai_review_before_apply` defaults to `true`. When enabled, `edit.batch` calls tagged with `"source": "ai" | "assistant" | "agent"` automatically stage a proposal instead of mutating the schematic immediately.
- **Dry-run staging & deterministic diff (`ai.proposal.stage`, `ai.proposal.list`):** Every proposal is dry-run validated with unconditional rollback before entering the bounded queue (`MAX_STAGED_PROPOSALS = 32`), producing a structured `DocumentDiff` of added/removed/modified wires, instances, pins, and document properties.
- **Safe approval & rejection (`ai.proposal.approve`, `ai.proposal.reject`):** Proposals track `base_document_revision` and `base_hier_path`. Cross-sheet approval is always rejected; stale proposals require explicit `force: true`; approved proposals apply atomically as one grouped undo step (`command_id: "ai.proposal.approve"`).

## UI-Independent BYOA Assistant (`crates/assistant`, M6 Phase 2)

In M6 Phase 2, `crates/assistant` (`L3`, zero UI deps, `wasm32`-clean) implements the bring-your-own-agent protocol and tool-calling controller:
- **Redacted secrets & transport traits (`SecretString`, `SecretStore`, `ChatTransport`):** `AssistantConfig` stores only a logical `api_key_slot`, never raw credentials; `SecretString` and auth `HttpHeader`s always redact in `Debug`.
- **Dual wire adapters (`OpenAiCompatible` + `Anthropic`):** Translates one canonical `ChatMessage` history and `command_catalog()` tool list into `/v1/chat/completions` or `/v1/messages` payloads while excluding restricted commands (`ai.config.set`, `ai.proposal.{approve,reject}`, `doc.load`, `edit.{undo,redo,history.goto}`).
- **Sans-I/O controller (`AssistantSession`):** `begin_user_turn` + `handle_http_response -> StepState` supports non-blocking desktop threads and `wasm32` `fetch`, coalescing each turn's mutating tool calls into one atomic `edit.batch` with `"source": "ai"`.

## Built-in Assistant Panel & Inline Diff Review (`L4 ui-egui`, M6 Phase 3)

In M6 Phase 3, `xtask layers` adopts a clean 5-layer stack (`L0 core → L1 {format,netlist,render} → L2 engine → L3 {mcp,assistant} → L4 ui-egui → apps`) so `L4 ui-egui` embeds `AssistantSession` directly while keeping all UI crates strictly forbidden below `L4`:
- **Strict `show_ai_features` gating:** Default `false` renders zero AI controls and emits zero secret/HTTP intents.
- **Floating Assistant Panel & Inline Proposal Diff Cards (`assistant/panel.rs`, `proposal_diff.rs`):** Positioned left of the Inspector card with unoccluded-viewport accounting, BYOA endpoint/key setup (`PlatformRequest::AssistantSecret*`), `Review before apply` toggle (`ai.config.set`), itemized `+`/`-`/`~` diff cards with stale/sheet-mismatch warnings, and one-click `Approve`/`Reject` calling `ai.proposal.{approve,reject}`.

## Host Transports & OS Keychain Wiring (`desktop` + `web`, M6 Phase 4)

In M6 Phase 4, the thin host runners fulfill `PlatformRequest::Assistant*` without blocking the UI loop:
- **Desktop (`apps/ferroschem-desktop/src/hosts/assistant_host.rs`):** `UreqTransport` (`ureq` v3, `http://`/`https://` validation, `4 MiB` response cap, `http_status_as_error(false)`) runs on bounded background worker threads (`MAX_IN_FLIGHT_HTTP = 4`) waking `egui` via `ctx.request_repaint()`, while `KeyringSecretStore` (`keyring` v3 with `apple-native`/`windows-native`/`linux-native`) stores API keys lazily in the OS keychain.
- **Web (`apps/ferroschem-web/src/assistant_web.rs`, `bridge.rs`):** `WebAssistantHost` executes browser `fetch` via `wasm_bindgen_futures::spawn_local` + `web_sys` (`4 MiB` response cap), keeps API keys strictly in ephemeral tab RAM (`MemorySecretStore`), and exposes assistant controls (`set_ai_features`, `set_assistant_panel`, `configure_assistant`, `assistant_send`, `assistant_stop`, `assistant_clear`) on `window.ferroschem`.
- **Web panels (`apps/ferroschem-web/src/commands/panel_bridge.rs`):** `set_panel {panel, open?, placement?, collapsed?}` drives any workspace panel. `panel` is one of `browser`, `inspector`, `script_console`, `netlist`, `waveforms`, `erc`, `find`, `sim_setup`, `assistant`; `placement` is `float`, `right`, `bottom`, `tab` or `window` (a system window of its own; refused as not supported by the web build, which cannot open one). Unknown values, placements a panel does not allow (`find` has no `tab`) and `assistant` while AI features are off are rejected, and a rejected request changes nothing. `browser` and `inspector` take only `left`, `right` and `float`, cannot be closed or pinned (`open: false` is rejected), and `collapsed: true` on a docked one returns it to its floating card; `set_panels {browser_collapsed, inspector_collapsed}` and the snapshot keys of the same names are the same state. The state snapshot's `panels` key holds `{open, shown, placement, collapsed}` for each of them, describing the active document: `open` is what was asked for, `shown` is whether it is on screen now. For `netlist`, `waveforms`, `erc` and `sim_setup`, `tab` and `window` give the active document a tab or window of its own (at most one per document and kind); switching documents opens none.
- **Pinned panels (ADR 0012):** `pin_panel {panel}` pins a copy of `netlist`, `waveforms`, `erc` or `sim_setup` for the active document (at most 16); `set_pinned_panel {key, open?, collapsed?}` collapses one, or closes it with `open: false`. Both check every parameter before changing anything and answer with the state snapshot, whose `pinned_panels` key lists `{key, panel, document, tab_id, collapsed, role}`. `role` is `copy` for a pinned copy, and `tab` or `window` for a document's own panel; `set_pinned_panel` closes any of them, and only a copy collapses. Each stays with its document while others are active, and closes with it.

## SPICE Simulation & Waveform Commands (`L1 sim` + `L2 engine`, M8 Phase 2)

In M8 Phase 2, `crates/sim` (`L1`, `wasm32`-clean except `native.rs`) and `crates/engine` (`sim.rs`, `sim_query.rs`) expose 11 `sim.*` verification commands (`sim.config.{get,set}`, `sim.prepare`, `sim.run`, `sim.load_raw`, `sim.clear`, `sim.signals`, `sim.sample`, `sim.measure`, `sim.plot.render`, `sim.op.summary`):
- **Non-mutating & stale-aware:** Simulation results never mutate the active `Document` or `History`; `is_sim_stale()` compares `sim_document_revision` against `document_revision()`.
- **Unified safety:** `validate_deck_safety` blocks `.control` shell/OS escapes (`shell`, `system`, `!`, `pipe`, `codeload`, `cshell`, backticks) everywhere (`prepare_deck`, `NativeNgspiceBackend`, `ferroschem-cli sim`, and `ferroschem-cli sim-bridge`), while `sim.plot.render` returns MCP `image/png` blocks alongside structured measurements.

## M8 Phase 3A: Layered Component Library, `lib.*` Commands, and Open-Source PDKs

- **28 Built-in Fundamentals (`crates/engine/assets/fundamentals/*.fsym`):** Lazily parsed once per process via `OnceLock` (`builtin_fundamentals()`), giving every desktop, CLI, MCP, and `wasm32` session passives (`res`, `capa`, `ind`), sources (`vsource`, `isource`, `vcvs`, `vccs`, `ccvs`, `cccs`, `bsource`), actives (`diode`, `npn`, `pnp`, `nmos`, `pmos`, `opamp_ideal`), power/ports (`gnd`, `vdd`, `lab_pin`, `ipin`, `opin`, `iopin`, `noconn`), and simulation/netlist helpers (`bus_tap`, `ammeter`, `code_shown`, `code`, `title`) out of the box.
- **Layered `SessionResolver`:** Resolves `Project (Session.library) > External (Session.external_symbols) > Built-in Fundamentals` without duplicating built-ins per tab or polluting user `IndexedDB` symbol caches.
- **Discovery & Commands:** `NativeLibraryProvider` lazily scans `$PDK_ROOT` (`Sky130`, `GF180MCU`, `IHP SG13G2`), `$XSCHEM_LIBRARY_PATH`, and `--lib` directories; `lib.list`, `lib.search`, and `lib.inspect` (with optional `render_png` MCP `image/png` output) share the exact same catalog across UI, CLI (`ferroschem-cli lib`), MCP, and the assistant; and `expand_pdk_model_vars` safely expands PDK `.lib`/`.include` variables before `validate_deck_safety` and `--sandbox-includes`.

## M8 Phase 3B: Component Picker & Web Folder/PDK Import

- **Searchable Component Picker (`L4 crates/ui-egui/src/library/component_picker.rs`):** `[A]` or `Components [A]` opens a floating modal backed by revision-cached `lib.list`, `lib.search`, and `lib.inspect` calls, supporting category/library/Favorites/Recent filters, live `L1 render` (`Scene2d` + `Camera2d`) vector symbol previews, and pre-placement parameter overrides (`PlaceToolState.prop_overrides`) while keeping `[I]` bound to immediate `ActiveTool::Place`.
- **Desktop & Web PDK Folder Import:** `PlatformRequest::ImportLibraryFolder` stays host-agnostic in `L4 ui-egui`. `apps/ferroschem-desktop` fulfills it via `rfd::FileDialog::pick_folder()` + `NativeLibraryProvider::discover`; `apps/ferroschem-web` (`library_web.rs`, `file_io_wasm.rs`) imports folders via `showDirectoryPicker` / `<input webkitdirectory>` into `WebLibraryProvider`, persisting bundles in `IndexedDB` (`libraries_v1`) and picker favorites in `prefs_v1`.

## M8 Phase 4: Interactive Waveform Viewer, Async Desktop Runner & Canvas Probing

- **Non-blocking simulation intent (`PlatformRequest::RunSimulation` / `CancelSimulation`):** `L4 ui-egui` prepares batch SPICE decks via `sim.prepare` and emits `run_id`/`tab_id`-tagged intents, while `DesktopSimHost` (`apps/ferroschem-desktop/src/hosts/sim_host.rs`) executes `NativeNgspiceBackend` on background threads and delivers `.raw` bytes back via `deliver_sim_result` -> `sim.load_raw`.
- **Switchable FerroWave Viewer (`waveform/paint.rs`, `waveform/viewer.rs`):** One `egui::Painter` widget powered by `L0 ferroschem_waveform::build_plot_layout` switches seamlessly between `DockedBottom`, `Floating`, and `FullPage`, supporting linear/log-10 zoom & pan, Shift+drag box-zoom, automatic Bode Mag+Phase splitting, draggable dual A/B cursors, live measurement stats, `.raw` import/export, and SVG/PNG export.
- **Simulate Ribbon, Probe `[P]` & OP Badges (`sim/panel.rs`, `canvas.rs`):** Adds the 4th `Simulate` ribbon tab (`Run [F5]`, mode selector, `Setup & Log` drawer, `Probe [P]`, layout switcher, `OP` toggle, `Import .raw`), whole-net hover/click probing on the canvas (plus Browser/Inspector `Probe` buttons), and SI-formatted DC operating-point voltage badges rendered on `LayerRole::SimAnnotation`.
- **Web Simulation Worker & Local Power Mode (`apps/ferroschem-web/sim/ngspice_worker.js`, `sim_web.rs`, `sim_web_wasm.rs`):** Routes Web `RunSimulation`/`CancelSimulation`/`TestSimBridge` requests to either a lazy `ngspice-wasm` Web Worker (mounting imported `WebLibraryHost` `.lib`/`.mod` files in `MEMFS`) or opt-in `ferroschem-cli sim-bridge` over loopback `fetch` with ephemeral tab-RAM bearer tokens.

## M9 Phases 1–3A: Scripting Core, `compat-xschem` Tcl Runtime, and `InlineEvaluator` Wiring

- **Canonical `ProjectConfig` & Traits (`L1 crates/script`):** Separates `ferroschem.toml` (`ProjectConfig`), `ScriptVfs` (`NativeVfs` / `MemoryVfs`), `ScriptHost`, and `ExprEvaluator` from the feature-gated `compat-xschem` pure-Rust Tcl 8.x runtime (`TclInterp`, `load_xschemrc`, `migrate_xschemrc_to_toml`) and bounded upward project discovery (`discover_project_files`).
- **`L0 core` Port & `L2 engine` Integration (`project.*`, `netlist.spice`, `view.render`, `sim.prepare`):** `crates/core/src/eval.rs` defines `EvalContext` and `InlineEvaluator` so `L1 netlist` and `L1 render` evaluate `tcleval(...)` attributes after `@token` substitution with zero coupling to `crates/script`. `Session` exposes `project.config.{get,load_toml,load_xschemrc}` and `project.migrate_xschemrc`, supports `--strict` / `strict_scripts` diagnostics, and merges `ProjectConfig.pdk.vars` into `sim.prepare` and `ferroschem-cli netlist` (`--rcfile`, `--project`, `--no-rcfile`, `--strict`).
- **Sanitized `.spiceinit` / OSDI Staging & Opt-In `tclsh` Fallback (`M9 Phase 3B`):** `crates/sim/src/spiceinit.rs` allowlist-validates PDK `.spiceinit`/`spinit` (`set`/`setcs`, `option`, `osdi`, `codemodel`), strips `.osdi`/`.cm` from `spiceinit_wasm` with diagnostics, and isolates staged `.spiceinit` execution in `NativeNgspiceBackend` (`HOME`/`SPICE_USERINIT_DIR`), wired across `engine`, `ui-egui`, `desktop`, `web`, and `CLI` (`sim` & `sim-bridge`), alongside opt-in `NativeTclFallbackHost` in `crates/script`.

## M9 Phase 4A: Sandboxed Lua (`piccolo`) & `script.eval`

- **Pure-Rust Sandboxed Lua 5.4 (`crates/script/src/lua/`, feature `lua`):** Embeds stackless, fuel-budgeted `piccolo` (`Lua::core()`, no `io`/`os`/`debug`/`loadfile`/`dofile`) alongside `compat-xschem` Tcl. Supports multi-span `lua(...)` inline expressions (`eval_lua_inline` / `expand_lua_spans` via `RuntimeEvaluator`) and stateful `ferroschem.*` macro scripts (`eval_lua_macro` via a safe `Sequence` + `Rc<RefCell<...>>` trampoline).
- **Atomic `script.eval` Command (`crates/engine/src/script.rs`):** Executes `"lang": "lua"` (or `"tcl"`) through `Session::execute`, blocking forbidden/re-entrant commands, rolling back all partial mutations on error or fuel exhaustion, recording one grouped undo step on success, and automatically staging reviewable `StagedProposal` diffs when `source == "ai"` and `ai_review_before_apply` is enabled.

## M9 Phase 4B: `ferroschem-cli rpc`, `python/ferroschem/` SDK & Opt-In Desktop `.py` Runner

- **Stateful Stdio RPC (`apps/ferroschem-cli/src/rpc.rs`):** Speaks the same `ping` / `execute` JSON-RPC 2.0 protocol as `ControlServer` (plus `shutdown`) over stdin/stdout, reusing `ferroschem_mcp::{read_bounded_line, write_json_line}` and keeping one persistent `Session` with automatic symbol/hierarchy autoloading.
- **Pure-Python 3.9+ Stdlib SDK (`python/ferroschem/`):** Zero required pip dependencies (optional `numpy` for `Waveform.to_numpy()`), offering `ferroschem.connect()` (live Desktop via `session.json`), `ferroschem.headless()` (stateful `ferroschem-cli rpc`), and `with session.atomic(...)` (`BatchBuilder` -> single `edit.batch` undo step).
- **Opt-In Desktop `.py` Runner (`apps/ferroschem-desktop/src/hosts/python_host.rs`):** Fulfils explicit user-triggered `PlatformRequest::RunPythonScript` / `CancelPythonScript` with `FERROSCHEM_SESSION_FILE` + `PYTHONPATH`, bounded pipe readers, and timeout/cancel reaping — never exposed to AI/MCP commands, never auto-run on open, and explicitly rejected on Web in favor of sandboxed Lua.

## M9 Phase 4C: Floating Script Console UI (`L4 ui-egui` + Desktop/Web File Pickers)

- **Resizable & Collapsible Script Console (`crates/ui-egui/src/{script/console,script/console_ui,script/snippets,script/highlight}.rs`):** Adds a Top App Bar `Console` toggle (`` `Ctrl+` ``), `Search commands [S]` (`script.eval`) entry, `Lua`/`Tcl` mode switcher with separate pre-seeded drafts and starter snippets, pure-Rust `LayoutJob` syntax highlighting + line-number gutter + `Tab` indent, `Ctrl/Cmd+Enter` execution, draggable editor/log splitter, full-width scrollable log, `Run File...` (`PlatformRequest::OpenScriptFileDialog` on Desktop and Web), and Desktop-only `Run .py...` + `Cancel` output streaming (`web_sim.is_none()`).

## M9 Phase 5: Dual-Tier Behavioral & Compiled Custom Components

- **Tier 1 Behavioral `B`-Source Commands & Inspector (`sim.behavioral.*`):** Adds built-in multi-pin blocks (`devices/{bsource_diff,comparator_ideal,bsource_limiter}.sym`), [`crates/sim/src/behavioral.rs`](../../crates/sim/src/deck/behavioral.rs) deck & expression validation, [`crates/engine/src/behavioral.rs`](../../crates/engine/src/simulation/behavioral.rs) (`sim.behavioral.{presets,validate,place}`), and the live Context Inspector section in [`crates/ui-egui/src/inspector/behavioral.rs`](../../crates/ui-egui/src/inspector/behavioral.rs).
- **Tier 2 Verilog-A / OpenVAF / OSDI & Tier 3 XSPICE `.cm` (`sim.veriloga.*`, `sim.xspice.compile`):** Keeps `.va` parsing, SHA-256 cache keying, and OSDI `.fsym` generation `wasm32`-clean (`crates/sim/src/{veriloga,osdi_fsym}.rs`), stages `pre_osdi`/`codemodel` via `ProjectConfig.sim`, exposes `POST /v1/veriloga/compile` on `sim-bridge`, and blocks compiler execution (`sim.veriloga.compile`, `sim.xspice.compile`) inside AI assistant, `edit.batch`, and `script.eval` sandboxes.

## M10A Phase 2A: Hierarchical Verilog Netlister (`netlist.verilog`)

- **Shared HDL Foundation & Verilog Netlister (`L1 crates/netlist`):** [`hdl.rs`](../../crates/netlist/src/hdl_out/hdl.rs), [`verilog_format.rs`](../../crates/netlist/src/hdl_out/verilog_format.rs), and [`verilog.rs`](../../crates/netlist/src/hdl_out/verilog.rs) implement Verilog-1995 (default) and ANSI Verilog-2001 (`verilog_2001`) module generation, `bitblast` bus compaction, `verilog_format=` primitive expansion, `verilog_stop` / `verilog_sym_def` / `verilog_extra`, cycle/depth-guarded module recursion, and `wasm32`-clean `split_files` output.
- **Engine, MCP/RPC & CLI Integration:** Registers `netlist.verilog` in `L2 engine` (`query.rs`, `registry.rs`) and exposes `--format spice|verilog`, `--verilog-2001`, `--bitblast`, and `--split-files` in `ferroschem-cli netlist` alongside automatic hierarchy preloading in `mcp.rs` and `rpc.rs`.

## M10A Phase 2B: VHDL Netlister, Raw Blocks & Rich Netlist Preview

- **Lossless Verbatim Directives (`L0 core` + `L1 format` + `L2 diff`):** Adds `Instance.raw_text: Option<String>` across `document.rs`, the `.sch` / `.fsch` (`(raw ...)`) codecs, and `diff.rs` so `use`, `package`, `arch_declarations`, `attributes`, and `port_attributes` blocks round-trip verbatim.
- **VHDL Netlister & `netlist.vhdl` (`L1 netlist` + `L2 engine` + `CLI`):** Adds [`vhdl_format.rs`](../../crates/netlist/src/hdl_out/vhdl_format.rs) and [`vhdl.rs`](../../crates/netlist/src/hdl_out/vhdl.rs) (`std_logic` / `std_logic_vector`, contiguous signal bus collapsing, `generic` / `component` declarations, `vhdl_stop`, `vhdl_sym_def`, `netlist_blocks["vhdl"]`, `split_files`), registers `netlist.vhdl`, and adds `--format vhdl` plus `.vhdl`/`.vhd` extension inference in `ferroschem-cli`.
- **Unified Netlist Preview & `ExportNetlistDialog` (`L4 ui-egui`, Desktop & Web):** Replaces `ExportSpiceDialog`/`spice_preview` with [`NetlistExportFormat`](../../crates/ui-egui/src/app/types.rs), [`netlist/highlight.rs`](../../crates/ui-egui/src/netlist/highlight.rs), and the collapsible/resizable [`netlist/preview.rs`](../../crates/ui-egui/src/netlist/preview.rs) window (`SPICE | Verilog | VHDL`), wired to Desktop `rfd` save filters and Web downloads + `export_netlist` bridge action.
- **Symbol Editor & Make Symbol Commands (`L2 engine` + `CLI`, M10A Phase 3A):** Adds shared `gfx.{line,rect,arc,polygon,text}.{add,update,delete}` across both `Symbol` and `Schematic`, `sym.pin.{add,update,move,delete,reorder}`, `doc.new`, `doc.netlist_block.{set,remove}`, generalized `SelectionSet` / `edit.move` / `edit.delete` / `DocumentDiff`, `sym.generate_from_schematic` (`classic` & `power_tb`), and `ferroschem-cli make-symbol`.
- **Interactive Symbol Editor UI & Live Cross-Tab Sync (`L4 ui-egui` + `Web`, M10A Phase 3B):** Adds `DrawPin`/`DrawLine`/`DrawRect`/`DrawArc`/`DrawPolygon`/`DrawText` tools, `(0, 0)` symbol origin crosshairs, [`inspector/symbol.rs`](../../crates/ui-egui/src/inspector/symbol.rs) (`type`/`format`/`template`/`netlist_blocks` + pin `↑`/`↓` + typed shape editors), `+ New Blank Symbol`, `Make Symbol` (`classic` / `power_tb`), `Edit Symbol` on selected instances, `sync_active_symbol_to_other_tabs()` across open tabs, and `window.ferroschem` `new_symbol`/`make_symbol`/`edit_symbol` bridge commands.
- **Power-User Schematic Editing, Cross-Sheet Highlighting, Find/Replace & ERC (`L1 netlist`, `L2 engine`, `CLI`, `L4 ui-egui`, `Web`, M10A Phase 4):** Adds canonical S-expression clipboard (`edit.copy`/`cut`/`paste`/`duplicate`), rigid multi-object `D4` transforms (`edit.rotate`/`flip`), orthogonal/straight rubberband `edit.move`, multi-net cross-sheet highlighting (`net.highlight.{add,remove,clear,list}` + `hier.descend`/`ascend` propagation), `doc.find`/`doc.replace` across sheet or hierarchy with directional `HistoryEntry::library_deltas` single-undo rollback, `hier.navigate`, 11-rule analog-aware `erc.run` + `ferroschem-cli erc`, interactive `Paste`/`Move [M]`/`R`/`X`/`Y`/`K` UI tools, floating Find & Replace / ERC Diagnostics panels, and `window.ferroschem` Phase 4 bridge commands.
- **Multi-Corner FerroWave Overlays & Streaming `.raw` Loading (`L0 waveform`, `L1 sim`, `L2 engine`, `L4 ui-egui`, Desktop/Web/CLI, M10A Phase 5B):** Extends `sim.load_raw` with `append`, `corner`, `max_points`, and `signals` (plus `Session::load_raw_reader<R: BufRead>` with bounded single-pass online min-max envelope decimation); adds `sim.corners.{list,set,prepare,run}` for safety-checked `.lib`/`.temp`/`.param` PVT corner sweeps (script-sandboxed `set`/`run` mutations disabled in `script.eval`); upgrades `sim.plot.render` (`plots`/`corners`) and `sim.measure` (`all_corners`) for adaptive-grid multi-corner overlays; and wires Quick-Sim `Corners` sequential runner, smart `LineStyle`/color encoding, `Overlay .raw...`, and CLI `--overlay-raw` / `--max-points` / `--signals` / `--corner`.

## AI Model Downloads with Approval ([ADR 0031](../../plan/adr/0031-ai-model-downloads-with-approval.md))
The assistant may ask for a SPICE model file with `model.fetch.request`, but it cannot download it:
the user sees a card in the chat and presses Allow or Refuse, and those two commands are on the
assistant block list. This is the same idea as review-before-apply, used for something that reaches
outside the app. Three Rust patterns carry it:

- **Sans-I/O engine.** `crates/engine/src/library/fetch.rs` keeps the state (awaiting approval,
  downloading, done, failed) and leaves a `HostRequest::ModelFetch` for the app, so the engine
  still builds for `wasm32` with no network.
- **A trait for the network.** `download_model` takes any `Fetcher` (one `get` that returns a
  redirect or a body). The desktop app and the CLI's Local Bridge each pass a small `ureq`
  client; the tests pass a canned one, so every rule (site list, redirects, size limits, web pages
  and programs refused) is tested without the internet.
- **A paused turn.** The chat controller's `StepState::AwaitingDownloads` holds the tool results
  until every card is answered, then sends them to the model with each download's state.

Downloaded files go into a quarantine folder named by their SHA-256. The engine also keeps the
bytes for a while and runs `model.inspect` on them once, so the assistant reads a short summary
(models, pins, license) and never the file's text. The other model commands take
`"download": <id>` in place of a file, which is how the same code serves the desktop app and the
browser; importing stays a step the user takes in the Import Model File dialog.
