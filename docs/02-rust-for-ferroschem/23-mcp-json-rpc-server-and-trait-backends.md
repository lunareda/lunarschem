# 23. MCP JSON-RPC 2.0 Server and Trait-Abstracted Backends

Milestone M5 Phase 2 introduces [`crates/mcp`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/lib.rs) (`ferroschem-mcp`) and `ferroschem-cli mcp`, letting any MCP-compatible AI client discover and call all 37 `ferroschem-engine` commands over newline-delimited JSON-RPC 2.0 (`stdio`).

---

## 1. EDA & Protocol Mental Model: Why MCP Wraps `command_catalog()`

Instead of hand-maintaining a second list of tool schemas in the MCP layer:
1. **Single source of truth:** [`mcp_tools_from_catalog`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/protocol.rs) maps [`command_catalog()`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/engine/src/registry.rs#L20) dynamically into MCP `tools/list` definitions.
2. **MCP-safe tool names:** Because many MCP clients forbid dots in tool names (`^[a-zA-Z0-9_-]{1,64}$`), `sch.wire.add` maps to `sch_wire_add` (while keeping `[sch.wire.add]` in the description and accepting both forms on dispatch).
3. **Requests vs. notifications:** A JSON-RPC frame with an `"id"` expects one JSON-RPC response; a notification (like `notifications/initialized`, which has no `"id"`) must emit **zero** bytes on `stdout`.
4. **Protocol errors vs. tool errors:** Malformed JSON or unknown methods return JSON-RPC `"error"` (`-32700`, `-32600`, `-32601`, `-32602`). Valid tool calls whose circuit operation fails (e.g. a zero-length wire) return a JSON-RPC `"result"` with `"isError": true` so the agent can read the message and recover.
5. **Multimodal verification:** When `view_render` produces `png_base64`, [`format_tool_result`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/protocol.rs) emits an MCP `"image"` content block (`mimeType: "image/png"`) and replaces the duplicate base64 field in the accompanying `"text"` block with `"png_base64_len"`.

---

## 2. Rust Patterns in This Slice

### A. `CommandBackend` Trait Abstraction & Orphan Rules
[`McpServer<B: CommandBackend>`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/server.rs) is generic over a single method trait:
```rust
pub trait CommandBackend {
    fn execute(&mut self, command_id: &str, params: &Value) -> Result<Value, String>;
}
```
Because `CommandBackend` is defined in `ferroschem-mcp`, Rust's orphan rule allows `crates/mcp` to implement it for `ferroschem_engine::Session` directly—while [`apps/ferroschem-cli/src/mcp.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-cli/src/mcp.rs) wraps `Session` in `CliMcpBackend` to add automatic `--lib` symbol/subcircuit preloading without changing `McpServer` at all. In Phase 3, `ControlClient` will implement the exact same trait!

### B. Bounded NDJSON Line Reading with `BufRead::fill_buf`
Calling `BufRead::read_line` on untrusted input can allocate an unbounded `String` if a client omits `\n`. [`read_bounded_line`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/crates/mcp/src/server.rs) inspects `fill_buf()` directly, caps lines at `MAX_RPC_LINE_BYTES` (4 MiB), and drains any oversized remainder up to the next `\n` so subsequent requests stay cleanly framed.

### C. `L3` Sibling Layering & `wasm32` Cleanliness
[`xtask/src/main.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/xtask/src/main.rs) places `mcp` at layer `L3` alongside `ui-egui`, while forbidding `mcp` from depending on `ui-egui` or UI crates (`egui`, `eframe`, `winit`, `wgpu`, `rfd`). Keeping `protocol` and `server` generic over `BufRead`/`Write` keeps `ferroschem-mcp` compilable for `wasm32-unknown-unknown`.
