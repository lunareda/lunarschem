# Thin Command Adapters: `L2` Engine Errors, CLI Subcommands, and Decoupled `ui-egui`

Milestone M3 Phase 4 wired `crates/netlist` (`L1`) into `crates/engine` (`L2`), `apps/ferroschem-cli`,
and `crates/ui-egui` (`L3`) **without** letting the UI or CLI bypass the command boundary.

---

## 1. Ergonomic Error Propagation with `#[from]` (`crates/engine/src/lib.rs`)

Because `crates/engine` sits at `L2`, it integrates `L1` crates (`format`, `netlist`, `render`)
behind `Session::execute(id, json) -> Result<Value, EngineError>`. Adding:

```rust
#[error("netlist error: {0}")]
Netlist(#[from] ferroschem_netlist::NetlistError),
```

lets every command handler (`cmd_net_list`, `cmd_net_inspect`, `cmd_netlist_spice`) propagate
`NetlistError` automatically using `?`.

---

## 2. Keeping `L3 ui-egui` Decoupled from `L1 netlist`

Notice `crates/ui-egui/Cargo.toml`: it still has **no dependency** on `ferroschem-netlist`!
Instead, `FerroSchemUi` calls:
- `self.session.execute("net.list", &Value::Null)` whenever a document loads or hierarchy changes,
  deserializing the JSON summary into lightweight UI structs (`UiConnectivityCache`).
- `self.session.execute("net.inspect", &json!({ "name": net }))` only when a user clicks a net in
  the Browser (caching `inspected_net` instead of re-running connectivity every 60 fps frame).
- `self.session.execute("netlist.spice", &json!({}))` when the user opens the SPICE Netlist card.

Because everything flows through `Session::execute`, the headless CLI (`ferroschem-cli netlist`),
native desktop, `wasm32` web build, and future MCP agents all observe the exact same net names,
diagnostics, and SPICE output.
