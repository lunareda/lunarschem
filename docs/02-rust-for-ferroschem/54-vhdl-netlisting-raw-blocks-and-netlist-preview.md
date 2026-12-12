<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 54. VHDL Netlisting, Lossless Raw Blocks, and the Rich Netlist Preview

M10A Phase 2B completes FerroSchem's multi-format netlisting triad (**SPICE**, **Verilog**, and
**VHDL**) alongside a generalized floating **Netlist Preview** window (`SPICE | Verilog | VHDL`)
and cross-platform `ExportNetlistDialog` across Desktop and Web.

---

## 1. EDA Concept: How VHDL Netlists Differ From Verilog & SPICE

SPICE describes analog nodes and components (`.subckt`, `R1`, `M1`), and Verilog describes module
ports and structural wires (`module`, `wire`, `assign`). VHDL separates a circuit block into three
structured regions:

1. **Context clauses (`library` / `use`):** Package imports emitted before an entity (for example
   `library ieee; use ieee.std_logic_1164.all;`).
2. **Entity declaration (`entity <name> is ... end <name>;`):** Declares `generic (...)` parameters
   and typed `port (...)` directions (`in`, `out`, `inout`) using `std_logic` or
   `std_logic_vector (MSB downto LSB)`.
3. **Architecture body (`architecture arch_<name> of <name> is ... begin ... end arch_<name>;`):**
   - Declarative region: `component` declarations for instantiated subcircuits, verbatim
     `arch_declarations`, and contiguous bus-collapsed `signal` declarations.
   - Concurrent statement region (`begin ... end`): positional/named `generic map (...)` +
     `port map (...)` subcircuit instances, RTL `vhdl_format=` expressions, `attributes` /
     `netlist_commands`, and `-- noconn` annotations for open nets.

---

## 2. Rust Pattern: First-Class `Instance.raw_text` for Verbatim Directive Blocks

In `xschem` schematics, special directive symbols such as `use.sym`, `package.sym`,
`arch_declarations.sym`, `attributes.sym`, and `port_attributes.sym` embed verbatim multi-line HDL
or control statements inside the fourth braced field of a component record:

```text
C {devices/use.sym} -200 -200 0 0 {
library ieee;
        use ieee.std_logic_1164.all;
}
```

Unlike normal instance attributes (`name=R1 value=10k`), those blocks contain semicolons, keywords,
quotes, and indentation that must **not** be tokenized as `key=value` `Properties` (otherwise
re-serialization would insert `=` or alter whitespace and quotes).

In [`crates/core/src/document.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/core/src/document.rs),
we model this cleanly as an explicit optional field on `Instance`:

```rust
#[serde(default, skip_serializing_if = "Option::is_none")]
pub raw_text: Option<String>,
```

- **`.sch` codec (`crates/format/src/xschem/`):** `is_raw_instance_block` recognizes directive
  symbols (or multi-line non-`key=value` blocks on symbols with empty templates) and captures the
  exact unescaped text into `inst.raw_text`; the writer emits `{...}` verbatim on round-trip.
- **`.fsch` S-expression codec (`crates/format/src/native/`):** Emits and parses an optional
  `(raw "...")` clause on `(inst ...)` records so `xschem -> native -> xschem` stays lossless.
- **`L2 engine` Structural Diff (`crates/engine/src/diff.rs`):** Compares `raw_text` alongside
  `props` when computing AI review diffs.

---

## 3. VHDL Formatter & Generator (`L1 crates/netlist`)

Extending Phase 2A's shared `L1 netlist::hdl` helpers, VHDL netlisting is cleanly split into two
cohesive modules under [`crates/netlist/src/`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/netlist/src/):

- **`vhdl_format.rs`:**
  - `to_vhdl_round_brackets` maps `Q[7:0]` bus slices to VHDL round indexing `Q(7 downto 0)` or
    single-bit `Q(3)`.
  - `collapse_vhdl_bus` & `collect_vhdl_signals` sort and merge single-bit connectivity nets into
    compact `signal DIN : std_logic_vector (15 downto 0);` declarations while respecting `sig_type`
    and `class` attributes extracted by `hdl::extract_net_hdl_attrs`.
  - `extract_vhdl_generics`, `emit_vhdl_header`, and `format_vhdl_instance` format entities,
    components, named `generic map`, named `port map`, and `vhdl_format=` RTL primitives.
- **`vhdl.rs` (`generate_vhdl`, `generate_vhdl_with_evaluator`):**
  - Emits top-level + recursive subcircuit entities (cycle/depth-guarded via `active_stack` and
    `MAX_SUBCKT_DEPTH`), supporting `vhdl_stop`, `vhdl_sym_def`, per-sheet `netlist_blocks["vhdl"]`,
    and `wasm32`-clean `VhdlNetlist { text, entities, files, diagnostics }` for `--split-files`.
- **`L2 engine` + CLI:** Exposes [`netlist.vhdl`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/query.rs)
  and `ferroschem-cli netlist --format vhdl` (with automatic `.vhdl` / `.vhd` extension inference).

---

## 4. Generalized Rich Netlist Preview & `ExportNetlistDialog` (`L4 ui-egui`, Desktop & Web)

Instead of keeping a separate SPICE-only card, Phase 2B replaces `ExportSpiceDialog` and
`spice_preview` across `ui-egui`, Desktop, and Web with one unified design:

- **`NetlistExportFormat` & `NetlistPreviewState` (`crates/ui-egui/src/app/types.rs`):** One enum
  (`Spice | Verilog | VHDL`) provides each format's label, extension (`.cir` / `.v` / `.vhdl`),
  command ID, JSON payload key, unit noun, and comment prefix.
- **Pure-Rust Syntax Highlighting (`crates/ui-egui/src/netlist/highlight.rs`):** Builds a
  theme-aware `egui::text::LayoutJob` for SPICE directives/devices/numbers, Verilog keywords/types/
  macros, and case-insensitive VHDL keywords/`std_logic*` types, paired with a monospace line-number
  gutter (`format_line_numbers`). Exact string identity (`job.text == input`) is guaranteed and
  verified by unit tests.
- **Floating Resizable/Collapsible Window (`crates/ui-egui/src/netlist/preview.rs`):** Mirrors the
  floating Script Console (`Collapse` to single-line card, `Copy`, `Export .{ext}`, `Esc` to close),
  auto-clears Browser, Inspector, and Assistant Panel on narrow viewports, offers one-click
  `SPICE | Verilog | VHDL` switching + inline `LVS` / `V2001` toggles, and displays a compact
  `{top} · {lines} · {units}` footer.
- **Cross-Platform `PlatformRequest::ExportNetlistDialog`:** `apps/ferroschem-desktop` opens native
  format-filtered `rfd` save dialogs (`File -> Export SPICE / Verilog / VHDL...`), and
  `apps/ferroschem-web` dispatches browser downloads and exposes both `export_spice` and
  `export_netlist` (`{ "format": "spice" | "verilog" | "vhdl" }`) on the JS bridge.
