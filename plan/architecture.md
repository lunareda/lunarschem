# Architecture

```
L0 core      canonical domain model (Document, Schematic, Symbol, Pin, LayerRole, Graphics)
L1 format    pluggable codecs: format::xschem (.sch/.sym), format::native (.fsch/.fsym S-expr)
L1 netlist   connectivity, SPICE/Verilog/VHDL netlisters operating on L0 core
L1 render    Camera2d, LayerPalette, symbol expansion, Scene2d, SVG/PNG offscreen rasterizer
L1 sim       deck prep & sanitization, SimBackend trait (+ native runner, OSDI/OpenVAF); re-exports ferrosignal-raw with SimError
L1 script    pure-Rust sandboxed Tcl (xschemrc/tcleval) & Lua (piccolo, lua(...) + ferroschem.*) + VFS/host traits
L1 verify    DRC, LVS and extraction through Magic, KLayout and Netgen behind the ToolHost trait (ADR 0020)
L1 hdl       Verilog/VHDL header readers, simulator diagnostics; later the Icarus/Verilator/GHDL runners (ADR 0024)
L1 update    signed release manifests, install detection, download and swap-in of app updates (ADR 0036; desktop only)
L2 engine    command registry, session, undo, AI-edit grouping + review queue
L3 mcp       MCP JSON-RPC 2.0 server & localhost control channel (headless, zero UI deps)
L3 assistant BYOA LLM protocol adapters, SecretStore trait & Sans-I/O tool loop (zero UI deps)
L4 ui-egui   egui/eframe/wgpu shell (Home, floating Browser/Inspector/Assistant, canvas, History)
apps         ferroschem (desktop), ferroschem-cli (headless + MCP), ferroschem-web (wasm)
python       ferroschem pure-Python 3.9+ SDK (connect() over control channel, headless() over ferroschem-cli rpc)

from FerroSignal (ferromicro/ferrosignal, git dependency pinned to a tag):
ferrosignal       format-agnostic waveform dataset, measurements, plot layout, SVG/PNG renderer
ferrosignal-raw   bounded Binary+ASCII SPICE .raw reader with streaming and min-max downsampling
ferrosignal-egui  the waveform viewer widget: state, plot specs, painting, interaction, saved views (only L4 uses it)

from FerroLayout (ferromicro/ferrolayout, git dependency pinned to a tag):
ferrolayout      GDSII / Magic / .lyp / .lyrdb readers, GDSII writer, bounded display list, technology profiles, net/gates/section (engine, verify, ui-egui)
ferrolayout-engine the layout editor: `layout.*` commands, selection, undo (engine, ui-egui; ADR 0039)
ferrolayout-egui the layout widget: viewing and drawing tools, canvas, display modes, tools, layer list, cell tree (only L4 uses it)
```

The two FerroLayout crates moved to `ferromicro/ferrolayout` the same way (ADR 0034); `cargo xtask
layers` treats `ferrolayout-egui` as a UI crate.

The three FerroSignal crates live in their own repository, `ferromicro/ferrosignal` (ADR 0023), and FerroSchem depends on them through git dependencies
pinned to a release tag; `Cargo.lock` records the exact commit. FerroSignal keeps its own layer and
brand checks. Here, `cargo xtask layers` treats `ferrosignal-egui` as a UI crate, so only L4 may use
it. FerroSchem's `ui-egui` hosts the widget: it maps its theme and canvas
palette to plot colours, its view modes to the widget's `Placement`, and registers the widget's
controls in its layout snapshot through `ControlSink`.

## Canonical Model + Pluggable Format Codecs ([ADR 0002](./adr/0002-canonical-core-and-format-codecs.md), [ADR 0003](./adr/0003-rename-to-ferroschem.md))
- `L0 core` defines FerroSchem's format-agnostic domain model: semantic layers (`LayerRole`),
  first-class `Pin`s, and distinct `Symbol` and `Schematic` structs wrapped in `Document`.
- `L1 format` houses modular format codecs (`xschem` for `.sch`/`.sym`, `native` for
  `.fsch`/`.fsym` S-expressions, and future industry formats) that translate into `L0 core`.

## Agent interface
`Session::execute(id, json) -> json` is the only mutation path. MCP, control channel (localhost,
per-launch token), CLI and assistant are thin adapters over it.

## AI edit safety
- Agent edits arrive as a batch → one undo group.
- Setting `ai.review_before_apply`: batch is staged, shown as diff, applied on approval.
- Read commands: list instances, get net, run ERC, render image.

## Web
Core crates stay wasm-clean. Platform services (file access, ngspice, agent transport) are traits
with desktop and web implementations.

## Rendering & Three-Tier Visual Verification ([ADR 0004](./adr/0004-render-layer-visual-verification-and-ui-design.md))
- **`L1 render` (`crates/render`):** Framework-agnostic (`wasm32`-clean, zero `egui`/`wgpu`) scene
  builder holding `Camera2d`, `BoundingBox`, `LayerPalette`, symbol expansion & `@prop` text
  substitution, resolved `Scene2d`, and pure-Rust offscreen SVG/PNG (`tiny-skia` + `png`) outputs.
- **Verification Loop:**
  1. Offscreen PNG + SVG via `view.render` / `ferroschem-cli render` for fast sandboxed inspection.
  2. Headless `egui::Context` frame, `FullOutput.shapes`, and widget-ID tests in `crates/ui-egui`.
  3. Live `apps/ferroschem-web` (`wasm32` + `window.ferroschem`) inspected via a browser automation MCP server.

## UI Shell Blueprint (Iterative Baseline, [ADR 0004](./adr/0004-render-layer-visual-verification-and-ui-design.md))
- **Decoupled Multi-Theme:** Original UI chrome tokens (*Ferro Dark* default, *Ferro Light*,
  *Gruvbox*, *Solarized*, custom themes) independent from schematic canvas palettes (*Dark IC*,
  *Light CAD*, *Paper*).
- **Start / Home Page:** Navigation sidebar + `New` action tiles, `Recent` files with
  auto-rendered circuit thumbnails, and `Samples` gallery from `xschem_library`.
- **Full-Bleed Workspace:** Top App Bar (`Home`, `File`, Save, Undo/Redo, multi-doc tabs, AI chat,
  Settings), Floating Ribbon (`Schematic`/`Symbol` switcher, command tabs, `Search commands [S]`),
  collapsible Left Floating `Browser` (Document Settings, Hierarchy, Instances, Pins/Nets, drag-eye
  Layers), collapsible non-focus-stealing Right Context `Inspector`, Bottom 2D Navigation Pill (Fit
  `F` inside unoccluded canvas rect), and Read-Only `History` command state scrubber (later paired
  with `f(x)` electrical `.param` / corner tables in `Configure`).
