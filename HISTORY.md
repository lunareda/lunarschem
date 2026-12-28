<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# LunarSchem history

This file records the private development of LunarSchem, first called SchemCraft and then
FerroSchem, from 24 October to 28 December 2026, before the repository went public. It is not
updated; the public git history continues from here. Dates are the dates of the commits in the
private repository (445 commits on `main` by 28 December). Paths are
relative to the repository root and point at files that exist at the public start.

## Overview

LunarSchem is a pure-Rust schematic capture and netlisting application that reads and writes xschem
`.sch` / `.sym` files losslessly and also has its own S-expression format (`.lsch` / `.lsym`,
earlier `.fsch` / `.fsym`). It has an egui desktop app, a WebAssembly web app (installable as a PWA,
with a phone layout), a command-line tool, an MCP server, scripting hosts (Tcl, Lua, Python) and a
bring-your-own AI assistant. It simulates with ngspice, plots with the LunarWave viewer, edits
layouts with LunarLayout, and runs digital, mixed-signal and layout verification flows through
open-source tools. The license is GPL-3.0-or-later.

The code is layered, and the layers are enforced by `cargo xtask layers`:

| Layer | Crates | Role |
|---|---|---|
| L0 | `crates/core`, `crates/files`, `crates/toolpaths` | Data model (documents, symbols, geometry), safe file replacement, one lookup for external tools |
| L1 | `crates/format`, `crates/netlist`, `crates/render`, `crates/sim`, `crates/script`, `crates/verify`, `crates/hdl`, `crates/update` | File codecs, netlisters, scene building and SVG/PNG output, simulation, scripting, DRC/LVS/extraction runs, Verilog/VHDL, signed app updates |
| L2 | `crates/engine` | `Session`, the command registry, history, hierarchy, review queue |
| L3 | `crates/mcp`, `crates/assistant` | Headless adapters over the engine: MCP server and control channel, AI assistant |
| L4 | `crates/ui-egui` | The UI. Only this layer and the apps use egui, eframe, winit, wgpu or rfd |
| Apps | `apps/lunarschem-desktop`, `apps/lunarschem-web`, `apps/lunarschem-cli` | Thin hosts |

Also in the repository: `xtask/` (layer check, brand check, UI-component guard, web build,
ngspice WebAssembly build, icons, update key and manifest tools), `python/` (the Python SDK),
`scripts/` and `plan/` (status, plans, reports and the decision records). The `tutorial/`
workspace was removed on 28 December 2026, and `books/` moved to its own public repository,
`lunareda/books`.

Two rules shaped most of the work. First, everything is a command: every operation is an engine
command `<area>.<thing>` with a JSON schema, and the UI, the CLI, MCP, scripts and the assistant
all call `Session::execute(id, json)`. Second, a crash loses a user's design, so production code
has no `unwrap`, `expect`, `panic!` or `unsafe`, and input-derived numbers and files are treated as
hostile.

## How the work was organised

- **Milestones.** The execution plan (`plan/execution-plan.md`) names milestones M0 to M12:
  scaffold, format codecs, viewer, netlister, editing, CLI/MCP, assistant, web IDE, simulation and
  waveforms, scripting, xschem parity and real-PDK hardening, layout verification, digital and
  mixed-signal simulation, and the release gate.
- **Built alongside a learning handbook (24 October to 16 December).** Until 16 December each
  milestone was built in small steps, and each step added chapters to the `docs/` handbook
  (`docs/01-eda-and-xschem`, `docs/02-rust-for-ferroschem`, `docs/03-architecture`) that
  explained the concepts and the code just written. On 16 December the step-by-step pauses were
  turned off in favour of working a whole phase at a time, and on 18 December that was made
  permanent. The handbook was frozen after chapter 97 and is not part of the public repository;
  the "Handbook coverage" section below summarises what it covered.
- **Slices and branches.** From 12 December the work moved to feature branches merged into
  `main` (`refactor/ui-components`, `feat/m11-layout-verification`, `plan/digital-sim`,
  `feat/workspace`, `feat/external-models`, and others), with `plan/STATUS.md` recording the last
  completed slice and the next one.
- **Checks.** Before finishing a task: `cargo fmt --check`, `cargo clippy --workspace
  --all-targets`, `cargo test --workspace`, `cargo xtask layers`, `cargo xtask brand-check` and
  `cargo xtask ui-components`. The brand check (introduced 4 December, extended to commit messages
  on 12 December) keeps names of commercial products out of the repository.
- **Reference code.** xschem (GPL-2.0-or-later) was read and parts were ported, with every ported
  area recorded in `ATTRIBUTION.md`. Other reference material was used only for permissively
  licensed architectural conventions.

## Timeline

### 24 October 2026: scaffold (M0)

- Initial scaffold of a project then named SchemCraft: Cargo workspace, `AGENTS.md`, the layer
  check in `xtask`, CI.
- Same day: workflow rules (work step by step with the handbook, no automatic commits), a public
  work-in-progress notice, the first handbook chapters, and a continuity file (`plan/STATUS.md`)
  that every working session reads first and updates last.
- ADR 0001 fixed the license (GPL-3.0-or-later), egui/eframe/wgpu isolated in one swappable UI
  crate, a bring-your-own-agent assistant, and the web as a first-class target.

### 27 October to 15 November: domain model and file formats (M1)

- 27 October: the canonical domain model in `crates/core` (documents, schematics, symbols, pins,
  semantic layers, graphics, insertion-ordered properties), ADR 0002.
- 8 November: the project was renamed from SchemCraft to FerroSchem under the `ferro-eda`
  organisation (ADR 0003).
- 12 to 14 November: core made format-agnostic; the xschem tokenizer, parser and writer in
  `crates/format` with round-trip tests against the xschem library files.
- 14 to 15 November: a zero-dependency S-expression parser and printer and the native `.fsch` /
  `.fsym` codec, with cross-format equivalence tests. M2 architecture notes written.

### 28 November: viewer, netlister and editing in one day (M2 to M4)

The repository was quiet for two weeks and then 14 commits landed on 28 November.

- **Rendering (M2).** New L1 `crates/render`: bounding boxes, `Camera2d`, layer palettes, symbol
  resolution with eight-way (D4) transforms, `@prop` templates, hierarchy, a `Scene2d` display
  list, and SVG and PNG output (`tiny-skia`). `view.render` and a CLI `render` command allowed
  checking drawings without a UI (ADR 0004: three tiers of visual verification).
- **UI shell.** `crates/ui-egui` with a CAD-style shell, several chrome themes separate from the
  schematic canvas palettes, and headless egui tests. Thin desktop and `wasm32` runners
  (`apps/ferroschem-desktop`, `apps/ferroschem-web`) with a bridge for live checks.
- **Connectivity and netlisting (M3).** `crates/netlist`: union-find connectivity (wire ends,
  T-junctions, labels, ports, globals), bounded bus expansion and `bus_tap`, vectorised pin
  mapping, and a flat and hierarchical SPICE netlister with the xschem format expansion
  (`@name`, `@pinlist`, `@savecurrent`). Netlists were diffed against xschem output in tests.
  Commands `net.list`, `net.inspect`, `netlist.spice`, a CLI `netlist` command and an inspector.
- **Editing (M4).** The command registry, canonical selection, bounded history, schematic editing
  commands with atomic batches, selection, live undo, icons and a command palette in the UI,
  interactive canvas tools, magnetic wiring and navigation presets (ADR 0005).

### 29 November: automation and the assistant (M5, M6)

- **M5.** The CLI was split into modules with headless `exec` and export pipelines. New L3
  `crates/mcp`: a JSON-RPC 2.0 MCP server and a localhost control channel with a per-launch token,
  plus a live bridge so an agent can drive the running UI. Multi-document tabs, a File menu and
  `PlatformRequest` intents; native file dialogs on desktop and browser I/O on web (ADR 0006).
- **M6.** Review-before-apply: AI edits are staged, shown as a structural diff and applied as one
  undo step only on approval. New L3 `crates/assistant`: bring-your-own-agent connectors for two
  AI provider wire formats, a sans-I/O tool loop, secret redaction, keys in the system keychain.
  An assistant panel with inline proposal review, gated by a switch that removes all AI UI
  (ADR 0007).

### 30 November to 1 December: web IDE (M7)

- Progressive-enhancement browser file I/O, IndexedDB offline storage with debounced autosave,
  recent files, PWA packaging (manifest, icons, service worker, unload guard) and
  `cargo xtask web` to build and stage the web app (ADR 0008).
- Web hosts, status badges and `window.ferroschem` hooks for live testing; a round of QA fixes.

### 2 to 5 December: simulation and waveforms (M8)

- **2 December.** ADR 0009 and the first FerroWave core (waveform dataset, measurements, plot
  layout, SVG/PNG renderer) as an extract-ready crate. New L1 `crates/sim` with ngspice runs and
  a `sim-bridge`, `sim.*` engine commands, 28 fundamental components, a layered symbol library
  with open-source PDK discovery, and ready-to-simulate samples. A searchable component picker and
  web PDK bundle import.
- **3 to 4 December.** An interactive waveform viewer with async runs, canvas probing and
  operating-point badges; adaptive grids, trace expressions, dual-axis Bode overlays; docking,
  context menus and an operating-point table; `.option savecurrents` and multimodal probing from
  the schematic.
- **4 December.** A reproducible `cargo xtask ngspice-wasm` build staged under `dist/sim/`, a web
  worker with an in-memory file system, and a local `sim-bridge` for desktop-grade runs from the
  browser. A baseline audit of three open PDKs (SKY130, GF180, IHP) and ADR 0010, the roadmap for
  M9 to M12 (a baseline audit). The hashed brand check was added.

### 4 to 6 December: scripting (M9)

- New L1 `crates/script`: a project configuration (`ferroschem.toml`), pluggable script-host and
  virtual-file-system traits, a pure-Rust sandboxed Tcl with an `expr` engine for xschem
  `xschemrc` and `tcleval(...)` compatibility, and an `InlineEvaluator` port in core so netlist,
  render and engine can expand inline scripts.
- Allowlist-sanitised PDK `.spiceinit` and OSDI staging; an opt-in native `tclsh` fallback.
- A sandboxed Lua 5.4 runtime in pure Rust (`piccolo`) with a `script.eval` command; a stateful
  `ferroschem-cli rpc` mode; the Python SDK in `python/ferroschem/`; a floating Script Console
  with syntax highlighting; a Lua/Tcl/Python runner on desktop.
- 6 December: hardening of the script runtimes (depth, memory and fuel caps) and dual-tier custom
  components: portable SPICE behavioural `B`-source blocks, Verilog-A through OpenVAF and OSDI, and
  XSPICE code models.

### 6 to 9 December: xschem parity and real-PDK hardening (M10A, M10B)

- **M10A, 6 to 8 December.** xschem format and SPICE netlist parity (the seven gaps from the
  baseline audit); a shared HDL helper module and hierarchical Verilog netlisting; VHDL
  netlisting, lossless raw blocks and a netlist preview with several formats; a symbol editor
  (commands, shared graphics, drawing tools, inspector, live sync between tabs, make-symbol from a
  schematic); power-user editing (clipboard, rubber-band wires, rigid group transforms,
  cross-sheet highlighting, hierarchical find and replace, an analog-aware ERC); a spatial BVH
  index with viewport culling and level of detail for large circuits; multi-corner waveform
  overlays and streaming `.raw` loading with downsampling.
- **M10B, 8 to 9 December.** Three batches of fixes found by running real designs from three PDKs
  against xschem and ngspice: PDK flattening and WebAssembly boundary fixes, SPICE parity and Tcl
  generators, cycle guards, corner outputs, and a UX, visual and SDK batch ending in a 263-design
  PDK release gate. Browser end-to-end QA passes found and fixed further issues.

### 10 to 13 December: UI overhaul

- 10 December: semantic typography and bundled open-licensed UI fonts with persisted preferences.
- 12 December: a home dashboard with host environment telemetry; a shared UI component library and
  panel host (ADR 0011) with a guard (`cargo xtask ui-components`) that rejects raw `egui::Window`,
  `egui::Area` and hard-coded colours; pinned panels and OS windows (ADR 0012); Browser and
  Inspector on the panel host (ADR 0013); saved panel layout (ADR 0014); schematic windows
  (ADR 0016); the toolbar as a card with menus and a quick bar (ADR 0017); a start page with
  recents; a warm default theme whose canvas palette follows it; text roles and a waveform viewer
  with measurements, spectrum, notes and saved views; Reset Layout as an agent-callable command.
  The UI sources were grouped into feature folders (`crates/ui-egui/src/`) and long files split.
  The plan is in `plan/ui-components-plan.md`.
- **Data-loss bug, 12 December.** Saving a subcircuit used to overwrite its parent's file. The fix
  was made in two steps: first stop the overwrite, then save each subcircuit sheet to its own
  file (ADR 0015). The CLI output was also moved onto the safe save in `crates/files`.
- 13 December: a centred toolbar card and macOS system menu bar, an optional status bar and a
  Startup layout setting, the remaining waveform extras, and about 30 numbered bug fixes from two
  browser retests of the UI branch (command palette, waveform and simulation messages, saving,
  wiring, panels). Merged into `main` the same day.

### 12 to 14 December: layout and physical verification (M11)

Built on `feat/m11-layout-verification` from a five-step plan (summarised below).

1. Step 1 (13 December): read and draw GDSII and Magic layouts (ADR 0020).
2. Step 2: DRC through KLayout and Magic.
3. Step 3: LVS through Magic and Netgen; later also the PDK's own KLayout LVS deck, IHP layouts on
   the newer PDK, and comparing a schematic with a layout cell of another name.
4. Step 4: parasitic extraction, and simulation before and after layout.
5. Step 5: netlist fixes (model names, value lists, PDK cells reaching the netlist) and a stress
   report.

New L1 crate `crates/verify` runs each tool through a `ToolHost` trait. xschem's file lookup
order was adopted for files a design names (ADR 0021, `AssetSearch` in `crates/files`). On
14 December the layout checks became panels in the app together with a standalone layout viewer
crate (ADR 0025), and checks can run in steps so an app can run a tool on a worker.

### 13 December: phone layout and repository clean-up

- **Phone browsers, phases 1 to 7.** A size class that separates layout from target size, touch
  mode, canvas gestures, a tool dock and selection bar, a Part button with ghost placing and a
  wire lens, pages and page tabs, the waveform viewer on a phone, and sideways phones with side
  sheets (ADR 0022, plan `plan/mobile-browser-layout.md`). From then on every UI change has to work
  on desktop, on the web and on a phone PWA.
- **Source folders.** All crates were reorganised into feature folders with tests moved out of
  `src` (`netlist`, `render`, `script`, `verify`, `format`, `mcp`, `core`, `assistant`, `files`,
  `engine`, `sim`, the UI crate, the CLI and both apps).
- **Books.** Two standalone books were written under `books/`: one on 2D graphics foundations and
  one on going from a drawing to a netlist, both under open licenses. On 28 December 2026 they
  moved to their own public repository, `lunareda/books`.
- **FerroWave split (see below).**

### 13 to 14 December: digital and mixed-signal simulation (M11B)

Decisions are in ADR 0024; built on `plan/digital-sim` and merged into `main` on 14 December.

- Phase 0 and 1: tool detection and Verilog/VHDL header readers (`crates/hdl`); ngspice digital
  (XSPICE) models in the browser build.
- Phase 2: digital runs with Icarus Verilog, Verilator and GHDL, with a retry when a program's file
  is still busy.
- Phase 3 and 4: a Digital tab for Verilog and VHDL sources; Verilog and VHDL modules as schematic
  blocks.
- Phase 5: HDL blocks inside analog runs, connect rules, pre-run checks and GHDL blocks in mixed
  runs (VHDL blocks need GHDL 5.0 or newer; bus bit order follows what each GHDL takes).
- Phase 6: Verilog and VHDL in the browser through the Local Bridge.
- Phase 7: validation against runs done by hand, Verilator port order, a converter report, one-way
  runs.
- Also: opening VCD and FST files (`wave.load`), PDK checks in CI (a smoke test on every push, the
  full suite weekly), and a release readiness plan written on 13 December (`plan/release-readiness.md`).

### 14 to 15 December: AI tools, workspaces and external models

- **Local AI tools.** The app finds model runners installed on the computer and points the
  assistant at one; it talks to coding assistants found on the machine over ACP and keeps every
  permission question they ask, in order; AI settings moved to Preferences; the chat panel got a
  clean layout, Markdown answers, saved chats and a History list; model lists with context and
  answer limits. Edits by an AI were made more tolerant (lenient batches, free placement, wires on
  pins, no wires shorting parts).
- **Workspaces (ADR 0026).** A new L0 crate `crates/toolpaths` names every program and folder the
  app runs and resolves each through layers (found automatically, environment variable,
  Preferences, workspace file, local file, command line), and records where each answer came from.
  Workspaces use TOML or YAML settings, have CLI commands, open in the desktop and web apps, and
  show a file tree with search and live reload.
- **External component models (ADR 0027).** Pure text work in `crates/sim/src/extmodel/`: read,
  safety-check, convert, test and import model files, with symbols, license classes, PDK mixing
  and test circuits; an Import Model File dialog; follows `.include` through workspace folders; a
  starter library of general models with reference circuit tests.
- **AI model downloads (ADR 0031).** The AI can ask for a SPICE model download by address; the user
  approves it, the file goes to a quarantine, is checked and handed to model import.
- ngspice was found through symbolic links on every platform; the ngspice WebAssembly build uses
  position-independent code; the web build was made smaller and its service worker made resilient
  to dropped downloads.

### 15 to 16 December: release builds

- ADR 0032: version 0.1.0, one release workflow (`.github/workflows/release.yml`) building
  installers (macOS `.dmg`, Windows `.msi` and a portable zip, Linux AppImage, `.deb` and tar.gz)
  and the web app, with brand icons. Every installer was built on hosted runners and opened by
  hand on 15 December.
- 16 December: CI budget changes (narrower triggers, short artifact retention, an arm64 runner,
  platforms chosen by hand for a release run); a dockable multi-root workspace explorer with a
  switcher and quick open, including on a phone; built-in default models and quick-place
  shortcuts; Inspector expansion on canvas double-click and drilling into subcircuits with
  Cmd/Ctrl double-click.

### 17 to 18 December: polish and release preparation

- 17 December: Inspector source editing, text scaling, a SPICE directive editor, double-click
  component popups, and an overhauled History panel with a timeline scrubber and undo/redo recovery.
- 18 December: launch on Home with a blank tab, a quick-start overlay on an empty canvas, empty
  Script Console defaults. The release preparation commit expanded the fundamental symbol
  library to 55 symbols, the clean-room starter model library to 30 models, and the examples
  to 17 (Basic, Intermediate, Advanced; analog, IC, digital, mixed-signal, symbol); bundled
  ngspice 47 for the desktop app with a build script (`scripts/build-ngspice-native.sh`); an
  opt-in SKY130A analog core pack installed on demand (`scripts/build-sky130-pack.py`); netlist
  warnings for a non-default `bus_replacement_char` and for unsupported `@lab` generator scripts;
  `README.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md` and issue templates.
- Hosted CI was blocked on the private repository (the organisation's private-repository
  allowance was used up), so the release workflow is rehearsed on the fresh public repository
  instead (`plan/release-readiness.md`).

### 19 to 20 December: hardware pass and last features

- **Desktop issue pass (19 to 20 December).** A hand test on several machines found issues that
  were fixed in one pass: a macOS abort when a file dialog
  opens, ngspice folder and PDK root discovery with ngspice resolved per run, PDK corner symbols
  edited as components, pin currents of PDK subcircuit transistors, a New Workspace dialog with an
  optional subfolder, switching to the Probe view when a simulation finishes, waveform legend and
  cursor wording, hiding parameter labels, and the macOS icon on the system's icon grid. Three
  more bugs came from a full SKY130 flow test: corners without a model section, `exec --new`
  ignoring workspace libraries, and KLayout LVS with differently named top cells.
- **Per-label visibility** (`Instance.hidden_labels`, command `sch.instance.set_label_visibility`)
  and compact helper blocks, a display-only view of large pinless helper symbols (ADR 0033).
- **One property-row layout** for the Inspector and the Edit Component dialog, with confirmation
  before a property is removed (`crates/ui-egui/src/components/prop_rows.rs`).
- **FerroLayout** (see below): a viewer with technology profiles, display modes, net tracing,
  gates and cross sections, and Start page entries to open layouts and waveforms.
- **Unsaved work recovery and undo history kept between sessions (ADR 0035).** The desktop app keeps
  a recovery file for unsaved tabs, the history can be exported and imported against the exact
  file text, and Preferences has a switch to keep history after closing.
- **In-app updates (ADR 0036).** New L1 crate `crates/update`: a minisign-signed `latest.json` per
  release, SHA-256 checks, install detection per installer kind, an update notice, a
  Preferences > Updates page, and `app.update.*` commands. `cargo xtask update-keygen` and
  `cargo xtask update-manifest` make the key and the manifest; the release job signs with the
  `FERROSCHEM_UPDATE_KEY` secret. It was tried on every installer kind in a throwaway repository,
  which found a Windows `.msi` path detection bug, an Intel-under-translation update to the Apple
  silicon build, and a disk image reported damaged until the bundle was ad-hoc signed.
- A tutorial workspace for a SKY130A buck converter (`tutorial/sky130-buck-converter`) and macOS
  setup notes, later carried into the install and toolchain pages of docs.ferroeda.org.

### 21 to 22 December: layout editing and pre-release fixes

- 21 December: waveforms stay fresh when moving through the hierarchy, workspace symbols load in
  child sheets, `.meas` results can be used in test limits, a tab menu with close actions and a
  list of tabs that overflow, and schematic text size as a view setting.
- 22 December: layouts and waveform files open in their own tabs, and layouts are edited there
  with FerroLayout's editor, its layout tools and its PDK rules. Layout checks run through
  FerroLayout's verify crate, also in the web app, and dock beside layout and waveform tabs.
  Export for xschem, the SKY130 pack built by the release workflow and usable beside another
  `PDK_ROOT`, FerroWave 0.4.3, and the fixes from a pre-release live test.

### 23 December: layout beside the schematic

- Layouts are edited beside the schematic, and the two show each other's selection; cells are
  placed from the PDK's libraries and from other files; subcircuits are made from a selection.
- The app asks before quitting with unsaved work and before replacing files that another program
  changed, and keeps unsaved layouts in the browser. Nets and parts are named right for every
  element of a flat netlist. FerroLayout pinned to its `v0.2.0` tag.

### 24 December: Verilog to layout, and Windows

- Verilog and VHDL open in tabs with a full editor; testbenches report pass or fail; tabs can sit
  side by side; a schematic can be drawn from Verilog; digital sources are found in nested
  workspaces.
- Verilog to layout with LibreLane in digital workspaces, and a finished digital block placed in
  an analog chip. Links between source, waveform and layout, and DEF and LEF files.
- Assistants can check and test Verilog in the app and edit sources, and their changes can be
  undone. The app runs on Windows with every tool, with the integration method chosen in the
  settings; Verilog blocks, OpenVAF, Stop and the window icon work on Linux.
- FerroLayout `v0.4.1` to `v0.4.3`: tools stop with everything they started, LVS supply
  mismatches are explained, LEF and DEF are read.

### 25 December: release candidate for three systems

- The release was set to version 0.1.0 for three tested systems: macOS on Apple silicon,
  Windows x64 and Linux x64.
- Fixes from working through everything on Linux and from a first design, a review before
  v0.1.0 (lost work, wrong circuits, what other people's files may do, ADR 0043), four
  first-round UX issues, and the Mac app simulating digital blocks in a fresh install.
- Run simulates with the layout's wires (ADR 0044) and follows the file in front; workspace files
  are one click away; a top bar with room for the open files; bright icons.
- The family was renamed from FerroEDA to FerroMicro, and FerroWave to FerroSignal (ADR 0045).

### 26 December: LunarEDA, and faster simulation

- The family was renamed again, to LunarEDA: FerroSchem became LunarSchem, FerroSignal became
  LunarWave and FerroLayout became LunarLayout, under the `lunareda` organisation (ADR 0046).
- Waveforms show while a simulation runs, corners run side by side, and only the devices a
  circuit uses are loaded, on the desktop and in the browser. Every PDK cell is checked, PDK
  testbenches run as written, and transistor power and source current are right for every model.
- `lunarschem-cli serve` serves the web app with the files and tools of the computer (ADR 0047).
  Releases shrink the web app with `wasm-opt`; downloads of the web app and PDK packs show their
  progress and retry.

### 27 December: tests of everything

- Fixes from testing every command line option, the examples in the app, a new user on Linux, and
  outside agents on macOS; agents get 20 MCP tools and a skill file in place of every command
  (ADR 0048).
- Layout checks: GDSII layouts are compared cell by cell before flat, small SKY130 cells get no
  false DRC violations, high-voltage devices survive extraction, and a switch reads GDSII
  connections a second way. The PDK cell checks were compared with the tools run by themselves.
- Simulation with the workspace's PDK and corner; a run that breaks off is not a success; close
  values are told apart at the cursors.
- A new readme with a recorded demo, links from the app to the documentation, `LICENSE` and
  `NOTICE` in every installer. LunarWave `v0.6.1` to `v0.6.3` and LunarLayout `v0.5.1` and
  `v0.5.2`.

### 28 December: freeze

- Fixes from a full Windows test, live waveforms with ngspice's Windows package, the final PDK
  reruns, the last test run before the freeze, and LunarLayout `v0.5.3`. The LVS of the IHP SRAM
  macros is listed as a known issue. The code was frozen for the release.

## Related repositories split out

| Date | Repository | What moved | How LunarSchem uses it |
|---|---|---|---|
| 2 December to 13 December | `lunareda/lunarwave` (first `ferro-eda/ferrowave`) | The waveform core, the SPICE `.raw` reader and the viewer widget started as `crates/waveform` and related crates (ADR 0009, ADR 0023) and were moved on 13 December | Git dependencies pinned to a tag: `lunarwave`, `lunarwave-raw`, `lunarwave-vcd`, `lunarwave-fst`, `lunarwave-egui` (tag `v0.6.3` at the public start). Any layer may use the first four; only L4 may use the widget |
| 20 December | `lunareda/lunarlayout` (first `ferro-eda/ferrolayout`) | The layout reader and viewer crates (`crates/layout-view`, begun 13 December as ADR 0020, and `crates/layout-view-egui`, ADR 0025) moved after the viewer upgrade (ADR 0034); the editor and the layout checks followed from 22 December | Git dependencies `lunarlayout`, `lunarlayout-engine`, `lunarlayout-verify` and `lunarlayout-egui` (tag `v0.5.3` at the public start). Only L4 may use the widget |

Both repositories are public, so the build fetches them without a token. Their own history files
list their versions.

## Decision records

All records are in `plan/adr/`. The numbers 0018, 0019 and 0028 to 0030 are not used in the
repository. Dates below are the date in the record or the date of the commit that added it.

| ADR | Title | Decision in one line |
|---|---|---|
| [0001](plan/adr/0001-license-name-ui.md) | License, name, UI stack | GPL-3.0-or-later; egui/eframe/wgpu in one swappable crate; bring-your-own-agent assistant; web is first-class (24 October) |
| [0002](plan/adr/0002-canonical-core-and-format-codecs.md) | Canonical core model and pluggable format codecs | A format-agnostic L0 model; xschem and native S-expression formats are codecs in L1 (27 October) |
| [0003](plan/adr/0003-rename-to-ferroschem.md) | Project renamed to FerroSchem under FerroEDA | New name and organisation (8 November) |
| [0004](plan/adr/0004-render-layer-visual-verification-and-ui-design.md) | L1 render layer, visual verification, UI design | Rendering is its own L1 crate; check drawings by offscreen PNG/SVG, headless egui tests and live web checks (15 November) |
| [0005](plan/adr/0005-editing-commands-history-and-selection.md) | Editing commands, history and selection (M4) | Bounded document-snapshot history in the engine, canonical selection, every edit a command (28 November) |
| [0006](plan/adr/0006-cli-mcp-control-channel-and-platform-io.md) | CLI, MCP, control channel, platform I/O (M5) | MCP and control channel as an L3 crate with no UI dependencies; file I/O through platform requests (29 November) |
| [0007](plan/adr/0007-assistant-panel-and-review-before-apply.md) | Assistant panel and review-before-apply (M6) | Staged AI edits with a structural diff; assistant protocol adapters as an L3 crate (29 November) |
| [0008](plan/adr/0008-full-web-ide-file-io-storage-and-pwa.md) | Full web IDE: file I/O, storage, PWA (M7) | Progressive browser file access, IndexedDB storage, PWA packaging (29 November) |
| [0009](plan/adr/0009-ngspice-simulation-waveform-viewer-and-component-library.md) | ngspice, waveform viewer, component library (M8) | ngspice native and in WebAssembly; an extract-ready waveform crate (later FerroWave); layered component library with open PDKs (2 December) |
| [0010](plan/adr/0010-scripting-pdk-parity-and-signoff-roadmap.md) | Scripting, xschem parity, signoff roadmap (M9 to M12) | Pure-Rust Tcl and Lua hosts, Python SDK, behavioural components, PDK parity, then signoff integration (4 December) |
| [0011](plan/adr/0011-ui-component-library-and-panel-host.md) | UI component library and panel host | Reusable UI patterns live in `components/`; they never call the engine (12 December) |
| [0012](plan/adr/0012-pinned-panels-and-os-windows.md) | Pinned panels and separate OS windows | Document-bound panels can be pinned copies and can move to OS windows (12 December) |
| [0013](plan/adr/0013-side-panels-on-the-panel-host.md) | Browser and Inspector on the panel host | Side panels cannot be closed and are never the front floating panel (12 December) |
| [0014](plan/adr/0014-saved-panel-layout.md) | Saved panel layout | One saved-layout type for desktop and web preferences, keyed by panel id (12 December) |
| [0015](plan/adr/0015-each-subcircuit-sheet-saved-to-its-own-file.md) | Each subcircuit sheet saved to its own file | A tab's file holds the top sheet; each child sheet has its own file and saved mark (12 December) |
| [0016](plan/adr/0016-schematic-windows.md) | Schematic windows | A document, not a view, moves to its own OS window (12 December) |
| [0017](plan/adr/0017-toolbar-card-with-menus-and-a-quick-bar.md) | Toolbar card with menus and a quick bar | One tool table drives menus, quick bar, overflow list and customisation (12 December) |
| [0020](plan/adr/0020-layout-view-and-verify-crates.md) | Layout reader and verification crates | A layout reader crate at L0 and a verify crate at L1 for DRC, LVS and extraction (13 December) |
| [0021](plan/adr/0021-xschem-file-lookup-order.md) | Files a design names are found in xschem's order | One asset search shared by the CLI and the desktop; changes point 4 of ADR 0015 (13 December) |
| [0022](plan/adr/0022-size-classes-and-the-sheet-component.md) | Size classes and the sheet component | Layout (Phone or Regular) is decided separately from target size; a Sheet component for phones (13 December) |
| [0023](plan/adr/0023-ferrowave-repository-widget-and-readers.md) | FerroWave repository, viewer widget and readers | Move the waveform crates to their own repository, consumed as pinned git dependencies (13 December) |
| [0024](plan/adr/0024-digital-and-mixed-signal-simulation.md) | Digital and mixed-signal simulation | Icarus Verilog by default, Verilator for large runs, GHDL for VHDL, ngspice XSPICE for glue logic (13 December) |
| [0025](plan/adr/0025-layout-viewer-crate-and-check-panels.md) | Standalone layout viewer crate and check panels | The viewer is its own crate and the layout checks get panels in the app (14 December) |
| [0026](plan/adr/0026-workspaces-and-one-tool-lookup.md) | Workspaces and one tool lookup | One layered lookup for every external program and folder, plus workspace files (14 December) |
| [0027](plan/adr/0027-external-component-models.md) | External component models and a starter library | Text-only reading, checking and conversion of model files, no running or fetching in that code (14 December) |
| [0031](plan/adr/0031-ai-model-downloads-with-approval.md) | AI model downloads with approval | The app never searches the web; it downloads only addresses the AI submits and the user approves, into a quarantine (14 December) |
| [0032](plan/adr/0032-release-builds-installers-and-icons.md) | Release builds, installers, icons | Version 0.1.0, one release workflow triggered by a `v<version>` tag or by hand, installers per platform (15 December) |
| [0033](plan/adr/0033-display-view-of-helper-symbols.md) | Display-only view of large helper symbols | A compact badge is a derived symbol used only for drawing; netlists and files keep the real symbol (20 December) |
| [0034](plan/adr/0034-ferrolayout-architecture.md) | FerroLayout architecture, viewer upgrade, repository split | Move the layout crates to `ferro-eda/ferrolayout`; add technology profiles and viewer modes (20 December) |
| [0035](plan/adr/0035-unsaved-work-recovery-and-saved-history.md) | Unsaved work recovery and saved history | Recovery file first; history imports only against the exact file text (20 December) |
| [0036](plan/adr/0036-in-app-updates.md) | In-app updates for the desktop app | A signed manifest per release, hash-checked installers, per-installer-kind update paths (20 December) |

## Handbook coverage

The handbook in `docs/` has 97 numbered chapters in three groups. It is not carried into the
public repository; the work it described is in the timeline above.

- **EDA and xschem (7 chapters).** What schematic capture is (symbols, instances, wires, nets,
  hierarchy); the xschem `.sch` and `.sym` record format; connectivity extraction and netlisting;
  SPICE analyses and waveforms; behavioural and compiled models (SPICE `B` sources, Verilog-A with
  OSDI, XSPICE code models); layout and physical verification; external component models.
- **Rust for FerroSchem (chapters 1 to 97, with gaps).** Chapters 1 to 11 followed M1 and M2:
  workspaces and layers, structs, enums and errors, lexing and recursive descent, round-trip
  writers, S-expression codecs, traits and camera math, display lists and offscreen rendering,
  symbol transforms and templates. Chapters 12 to 21 covered egui and the desktop and
  WebAssembly runners, union-find connectivity, bus expansion, the SPICE netlister, the command
  registry, history, editing and interactive canvas tools. Chapters 22 to 33 covered M5 to M7: CLI
  pipelines, the MCP server and control channel, tabs and file I/O, structural diffs, the
  assistant, keychain and fetch bridges, IndexedDB storage, PWA packaging. Chapters 34 to 43
  covered M8: the waveform core, `.raw` parsing and the ngspice runner, layered libraries,
  the component picker, the interactive viewer, expressions and dual axes, savecurrents probing,
  the ngspice WebAssembly build and the web simulation worker. Chapters 44 to 54 covered M9 and
  M10A: the Tcl parser and `expr`, the pluggable script host, the inline evaluator, sanitised
  `.spiceinit` and OSDI staging, sandboxed Lua, the Python SDK, the Script Console, behavioural
  components, format and netlist parity, Verilog and VHDL netlisting. Chapters 55 to 63 covered the
  symbol editor, power-user editing, the spatial index, multi-corner overlays and the M10B fixes.
  Chapters 64 to 77 covered typography, the home dashboard, pinned panels, the component library,
  the toolbar, start page, themes, waveform analysis, status bar and phone layouts. Chapters 77 to
  97 covered FerroWave as a pinned dependency, reading layout files safely, VCD and FST, HDL
  header readers, XSPICE in WebAssembly, running digital simulators safely, the Source tab, HDL
  blocks in schematics and analog runs, the Local Bridge, layout check panels, finding AI tools,
  ACP, AI providers in Preferences, saved chats, workspaces and external model files.
- **Architecture (1 chapter).** The command engine and how AI agents use it.

## Plans and reports not carried into the public repository

These working documents were removed at the public start; their outcomes are in the code, the
ADRs and the timeline above.

- **Baseline PDK audit (4 December).** `ferroschem-cli netlist` over 263 real schematics from three
  PDKs (96 SKY130A, 108 IHP SG13G2, 59 GF180MCU), each diffed against xschem's own netlist. It
  found eight root causes of difference; by 8 December all 263 netlisted cleanly by default.
- **M10B release-gate QA (8 December).** All 263 PDK schematics again (netlist, xschem diff,
  native round trip), large reference designs (`rom8k`, `xTAG`, `logic`, `binto7seg`) as SPICE,
  Verilog and VHDL, live ngspice runs over corners with large `.raw` files, and the web app. One
  crash was found and fixed: a malformed call into the web app's script bridge stopped the
  WebAssembly module.
- **Web end-to-end QA (9 December).** Eleven phases in a browser driven by an automation tool:
  file formats, canvas editing, the assistant against scripted providers, browser file storage
  and offline start, simulation, FerroWave, scripting, the symbol editor, PDK bundles, narrow
  screens and hostile input. Every phase passed; a few checks stayed partial because synthetic
  gestures could not drive them.
- **M11 layout verification plan and stress test (12 to 13 December).** Five steps: layout files,
  DRC, LVS, extraction, then a stress test on real designs on macOS and Linux. It found eleven
  netlist faults that gave a wrong circuit without an error (among them nets shorted by a stale
  `lab=` on wires, bus widths taken from the widest pin, port order of included cells,
  `sim_pinnumber` ignored, a repeated key's last value winning, and inductor couplings dropped)
  and one crash on a hostile design; all were fixed with tests. Planted LVS faults were all found.
- **FerroWave split plan (13 December)** and **FerroLayout plans (20 December).** See "Related
  repositories" below and ADRs 0023 and 0034; the FerroLayout viewer upgrade and its visual
  proposal now live in `lunareda/lunarlayout` (`plan/`).
- **Compact helper symbols** (ADR 0033) and **unsaved work recovery and saved history**
  (ADR 0035), both 20 December.
- **Overnight desktop QA (19 to 20 December).** Fifteen reported issues fixed one commit each, FerroWave
  v0.4.1 fixes, and a SKY130 design run end to end through the command line and the desktop app.

## State on 20 December 2026

- Planned first release: version 0.1.0, targeted for 29 December 2026, for desktop (macOS,
  Linux, Windows), the web (GitHub Pages) and a phone PWA. The release workflow, installers and
  signed update manifest are in place and have been tried on hosted runners. The release job needs
  the `FERROSCHEM_UPDATE_KEY` secret before the first tag.
- The workspace has 15 crates under `crates/`, three apps, `xtask/`, a Python SDK, and four CI
  workflows (`check.yml`, `pdk-smoke.yml`, `pdk-full.yml`, `release.yml`). External crates from
  `ferro-eda/ferrowave` (tag `v0.4.3`) and `ferro-eda/ferrolayout` (tag `v0.1.0`) are git
  dependencies.
- Libraries and examples: 55 fundamental symbols, 30 starter models, 17 examples, and an opt-in
  SKY130A core pack. A local `$PDK_ROOT` or `$XSCHEM_LIBRARY_PATH` is found automatically.
- Simulation and verification: ngspice 47 bundled on desktop and built for WebAssembly;
  Icarus Verilog, Verilator and GHDL runs; Magic, KLayout and Netgen for DRC, LVS and extraction;
  waveform and layout viewers from the two sibling repositories.
- Open items at the start: the docs site and install pages, wording for FerroLayout, a name and
  documentation clean-up pass, the multi-machine hand-check pass, a quit prompt for unsaved tabs
  and histories that span several sheet files, a flaky macOS file dialog that ignored clicks once
  (probable cause: dialogs started off the main thread), Windows ARM installers (the
  installer tool cannot build an ARM64 `.msi`), a Linux arm64 build that is too new for older
  Raspberry Pi OS releases, and a few FerroLayout follow-ups (stippled export, 2.5D and 3D views).
- Planning documents in `plan/` (`STATUS.md`, `release-readiness.md`, `architecture.md`, the ADRs
  and the plans) describe the state on the last private day; after the public start, git is
  the record.

## Before the public start

The history was tidied before the repository went public. Branches, tags, dates and commit
messages were kept. Commit ids changed, so a commit id quoted in an older file is not in the
public repository.

## State at the public start (28 December 2026)

- First release: version 0.1.0 on 29 December 2026, for macOS on Apple silicon, Windows x64 and
  Linux x64, and the web app on GitHub Pages. The installers are not signed yet. The release job
  needs the `LUNARSCHEM_UPDATE_KEY` secret.
- LunarWave (tag `v0.6.3`) and LunarLayout (tag `v0.5.3`) are git dependencies from their own
  public repositories.
- Known issue at the release: the LVS of the 30 IHP SG13G2 SRAM macros is not confirmed to match;
  the docs list it. Planned after
  the release: stimulus files, user-compiled Verilog-A in a testbench, and an installer that
  brings the tools.
