# 24. Localhost Control Channel and Lock-Free UI Bridge

Milestone M5 Phase 3 adds a secure localhost TCP control channel ([`crates/mcp/src/control.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/control.rs) and [`control_server.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/control_server.rs)) so `ferroschem-cli connect` and `ferroschem-cli mcp --connect` can inspect and drive a live running [`ferroschem-desktop`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-desktop/src/main.rs) window in real time.

---

## 1. Security Mental Model: Localhost Without Open Doors

Even on a single-user machine, any local process can connect to `127.0.0.1` unless authenticated:
1. **Loopback-only binding & guard:** [`ControlServer`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/control_server.rs) binds strictly to `127.0.0.1:0` (ephemeral OS port), and [`ControlClient`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/control.rs) refuses any address where `!sock_addr.ip().is_loopback()`.
2. **256-bit `getrandom` token & constant-time check:** Every desktop launch generates 32 cryptographic random bytes via `getrandom::fill`, encodes them as 64 hex chars, and verifies every frame's `"token"` with [`constant_time_eq`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/control.rs) before parsing method names.
3. **`0o600` discovery file & clean drop:** The runtime `session.json` file is created with `0o600` Unix permissions (`0o700` parent dir) and automatically unlinked when `ControlServer` drops.

---

## 2. Rust Patterns in This Slice

### A. Lock-Free UI Bridge (`mpsc::sync_channel` + `request_repaint()`)
Instead of wrapping `Session` in `Arc<Mutex<Session>>` (which risks deadlocks or UI frame stalls), `ControlServer` owns a background accept thread and a bounded `mpsc::sync_channel::<ControlRequest>(64)`:
1. The TCP thread parses and authenticates a request, constructs a one-shot `reply_tx` (`sync_channel(1)`), sends `ControlRequest` into the UI queue, and invokes `ctx.request_repaint()` so `egui` wakes immediately even when idle.
2. [`DesktopApp::pump_control_requests`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-desktop/src/main.rs) drains up to 16 requests per frame on the UI thread, calls `self.ui.session.execute(...)`, autoloads symbols if needed, and replies on the oneshot channel.

### B. Reusing `CommandBackend` for `ControlClient`
Because [`ControlClient`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/control.rs) implements `CommandBackend`, `ferroschem-cli mcp --connect` constructs `McpServer::new(client)` and reuses the entire JSON-RPC 2.0 MCP server unchanged.

### C. Keeping `crates/mcp` `wasm32`-Clean
TCP sockets and `getrandom` live strictly behind `#[cfg(not(target_arch = "wasm32"))]` in [`crates/mcp/Cargo.toml`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/Cargo.toml) and [`lib.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/lib.rs), so `ferroschem-mcp` still compiles cleanly for `wasm32-unknown-unknown`.
