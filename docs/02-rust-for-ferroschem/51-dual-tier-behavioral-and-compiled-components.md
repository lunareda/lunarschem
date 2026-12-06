# 51. Dual-Tier Behavioral & Compiled Custom Components (`B`-Source + OpenVAF/OSDI + XSPICE)

## Concept & Mental Model

### Architecture Goals
- **Tier 1 stays `wasm32`-clean and instant:** [`crates/sim/src/behavioral.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/behavioral.rs), [`crates/engine/src/behavioral.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/behavioral.rs), [`crates/engine/assets/fundamentals/{bsource,bsource_diff,comparator_ideal,bsource_limiter}.fsym`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/library/fundamentals.rs), and [`crates/ui-egui/src/behavioral_inspector.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/behavioral_inspector.rs) validate equations, list presets, place blocks (`sim.behavioral.place`), and give live Inspector feedback identically on Desktop and Web.
- **Tier 2 separates parsing from native compilation:**
  - `L1 crates/sim` keeps [`veriloga.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/veriloga.rs) and [`osdi_fsym.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/osdi_fsym.rs) 100% pure Rust and `wasm32`-clean (parsing ANSI and non-ANSI Verilog-A ports/parameters, computing SHA-256 cache keys, and generating `.fsym` `N`-device symbols).
  - Native subprocess wrappers ([`openvaf.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/openvaf.rs) and [`xspice_cm.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/xspice_cm.rs)) sit strictly behind `#[cfg(not(target_arch = "wasm32"))]` with private `0o700` build directories, dedicated stdout/stderr reader threads (`MAX_LOG_BYTES`), bounded timeouts, SHA-256 content caches, and canonical source-directory checks.
- **AI & Script Safety Boundaries:** Compilers (`sim.veriloga.compile`, `sim.xspice.compile`) can read/build host sources and are explicitly blocked inside [`crates/assistant/src/protocol.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/assistant/src/protocol.rs), `edit.batch`/`ai.proposal.stage` (`crates/engine/src/review.rs`), and `script.eval` (`crates/engine/src/script.rs`).

---

## Code Walkthrough

1. **Tier 1 Validation & Built-In Blocks:**
   - [`validate_bsource_expr`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/behavioral.rs) checks length (`MAX_BEHAVIORAL_EXPR_BYTES`), balanced delimiters, operator syntax, quoted parameters (`'{gain}'`), forbidden tokens (`shell`, `.control`, `.include`, backticks), and extracts `referenced_nodes` + `referenced_params`.
   - `prepare_deck` runs [`validate_deck_behavioral_safety_and_lines`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/behavioral.rs) so shell escapes hidden in multi-line `+` `B`-source continuations fail hard with `SimError::UnsafeDeck`.
   - [`crates/engine/src/behavioral.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/behavioral.rs) implements `sim.behavioral.{presets,validate,place}` and validates both `func` and multi-pin parameters before delegating to `cmd_sch_instance_place`.
   - [`crates/ui-egui/src/behavioral_inspector.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/behavioral_inspector.rs) renders the preset `ComboBox`, live diagnostic badge, and clickable `V(<net>)` probe chips inside the right Context Inspector.

2. **Tier 2 Verilog-A / OpenVAF / OSDI & Tier 3 XSPICE `.cm`:**
   - [`parse_veriloga_module`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/veriloga.rs) strips comments while respecting strings, supports ANSI `#(parameter ...) (input ...)` and Verilog-1995/2001 body declarations, and enforces identifier & size limits.
   - [`generate_osdi_fsym`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/sim/src/osdi_fsym.rs) generates a native `.fsym` using `@name @pinlist @model` alongside `(prop "device_model" ".model @model <va_module> ...")`.
   - [`crates/engine/src/compiled_models.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/compiled_models.rs) exposes `sim.veriloga.{inspect,compile}` and `sim.xspice.compile`, appending compiled outputs into `ProjectConfig.sim.{osdi_libs,codemodels}` so [`resolve_spiceinit`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/sim.rs) stages `pre_osdi` and `codemodel` directives cleanly.
   - [`apps/ferroschem-cli/src/{sim_bridge,sim_bridge_veriloga}.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-cli/src/sim_bridge_veriloga.rs) adds `--openvaf`, `--osdi-cache`, `/health` `openvaf_version`, and Bearer-authenticated `POST /v1/veriloga/compile` while extending `sandbox_include_dirs` with the bridge's OSDI cache directory.

---

## Verification

- `cargo test -p ferroschem-sim`: 23 tests covering `B`-source validation/safety, Verilog-A comment/port/param parsing, NIST SHA-256 vectors, `.fsym` generation, mock OpenVAF compilation + caching + timeout/traversal rejection, and mock XSPICE `.cm` compilation + mandatory `allowed_source_dirs`.
- `cargo test -p ferroschem-engine`: Tier 1 preset/place/undo/live-`ngspice` tests plus Tier 2/3 inspect, netlist `.model` emission, `.spiceinit` `pre_osdi`/`codemodel` staging, and script/batch exclusion tests.
- `cargo test -p ferroschem-ui-egui --test behavioral_inspector`: Tier 2 headless `egui::Context` verification of the Behavioral Block Inspector.
- `cargo test -p ferroschem-cli --bin ferroschem-cli` & `cargo test -p ferroschem-web`: `--openvaf`/`--osdi-cache` CLI flags and `sim_bridge_veriloga` request handler tests.
