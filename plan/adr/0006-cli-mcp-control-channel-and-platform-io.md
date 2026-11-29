# ADR 0006: CLI Pipelines, MCP Server, Control Channel, and Platform File I/O (M5)

Status: Accepted
Date: 2026-11-29

## Context

Milestone M5 connects FerroSchem's headless `L2 ferroschem-engine` (`Session::execute`) to external tools, AI agents, and live desktop sessions without compromising `wasm32` portability, layering, or crash safety. Before implementing M5, we locked down four architectural boundaries covering the MCP server crate, the localhost control channel, the modularized CLI, and platform-abstracted file dialogs.

## Decisions

### 1. `crates/mcp` (`ferroschem-mcp`) at Layer `L3` (Sibling to `ui-egui`)
- Registered in `xtask/src/main.rs` at layer `3` and strictly forbidden from depending on `ferroschem-ui-egui` or UI crates (`egui`, `eframe`, `winit`, `wgpu`, `rfd`).
- **Protocol core (`wasm32`-clean):** `McpServer<B: CommandBackend>` speaks JSON-RPC 2.0 over generic `BufRead`/`Write` (stdout carries protocol frames only; diagnostics go to stderr).
- **Dynamic tool projection:** `tools/list` projects `ferroschem_engine::command_catalog()` directly into MCP tool definitions using underscore-mapped names (`sch.wire.add` ↔ `sch_wire_add`) with `[sch.wire.add]` included in each tool description and bidirectional lookup.
- **Visual verification:** `tools/call` dispatches through `CommandBackend::execute` and returns `view.render` PNGs as MCP `image` content blocks alongside JSON metadata.

### 2. Localhost Control Channel (`crates/mcp::control`, Native-Only)
- Binds strictly to `127.0.0.1:0` (ephemeral loopback port, never `0.0.0.0`).
- Authenticates every request with a per-launch 256-bit `getrandom` bearer token verified in constant time.
- Writes a runtime discovery JSON file (`pid`, `addr`, `token`, `version`) with `0o600` permissions on Unix and removes it cleanly on drop.
- Caps incoming/outgoing frame sizes at 4 MiB and bridges requests onto `DesktopApp::update` via `std::sync::mpsc::SyncSender` + `egui::Context::request_repaint()` so edits execute on the UI thread with zero mutex deadlocks.

### 3. Modularized Headless CLI (`apps/ferroschem-cli`)
- Split `apps/ferroschem-cli/src/` into focused modules (`assets.rs`, `render.rs`, `netlist.rs`, `export.rs`, `exec.rs`, plus `connect.rs` and `mcp.rs` in Phases 2–3).
- `exec` and `export` never open dialogs, cap batch/stdin reads at 4 MiB, preload referenced symbols before executing batches, validate before writing outputs, and support deterministic `--json` summaries.

### 4. Platform-Abstracted File I/O & Multi-Doc Tabs (Phase 4)
- `crates/ui-egui` introduces `WorkspaceTab` (owning per-tab `Session`, `source_path`, `saved_cursor` dirty tracking, `Camera2d`, and connectivity cache), a Top App Bar `File` menu, and multi-document tabs.
- `FerroSchemUi` emits platform-agnostic `PlatformRequest` intents (`OpenFileDialog`, `SaveFile`, `SaveFileAsDialog`, `ExportSpiceDialog`) so `L0`–`L3` remain 100% `wasm32`-clean.
- Native file dialogs use `rfd` (MIT) strictly inside `apps/ferroschem-desktop` only. Phases 1–3 add zero new external dependencies (`getrandom` is already in `Cargo.lock`).

## Consequences

- `McpServer` works identically headless (backed by a local `Session`) and live-attached (backed by `ControlClient` forwarding to a running `ferroschem-desktop` window).
- Agents can create, edit, netlist, export, and visually inspect circuits end-to-end from either `ferroschem-cli` or MCP without duplicating engine logic or breaking `wasm32`.
