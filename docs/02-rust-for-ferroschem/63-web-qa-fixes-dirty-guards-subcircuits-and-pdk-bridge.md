# Web E2E QA Fixes: Dirty-Tab Guards, Lazy Subcircuit Loading, and Real-PDK Bridge Sync

> **Where in the repo:**
> - [`crates/ui-egui/src/{app/tabs,app/open,app/mod,home/mod,shell/mod,app/actions}.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/app/tabs.rs) — `PendingTabClose`, `open_document`, `open_sample`, `request_close_tab`, and `show_pending_tab_close_modal`
> - [`crates/engine/src/{lib,sheet,library/catalog,library/fundamentals}.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/engine/src/library/catalog.rs) — built-in `devices/launcher.sym`, `LibraryProvider::load_schematic`, `SessionResolver::resolve_subcircuit`, and iterative lazy hierarchy expansion
> - [`apps/ferroschem-cli/src/sim_bridge.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-cli/src/sim_bridge.rs) & [`apps/ferroschem-web/src/{library_web,file_io,sim_web,sim_web_wasm,bridge,lib}.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/library_web.rs) — `pdk_vars` + `.spiceinit` auto-staging, `.sch`/`.tcl`/`xschemrc` bundle support, companion subcircuit caching, and `register_schematic`
> - [`crates/ui-egui/src/{waveform/state,sim/panel}.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/waveform/state.rs) — trace re-seeding on disjoint datasets, multi-plot status formatting, and bounded Sim drawer log/deck scroll areas

---

## 1. Non-Destructive Tab Lifecycle (`PendingTabClose` + one open rule)

In browser IDEs, `beforeunload` protects against closing the *browser tab*, not against in-app tab destruction. Two gaps surfaced in live Web QA:

- **Opening never replaces another document (`WQA-004`):** Home examples, Recents, the Open dialog, drag and drop, web file open and web storage recents all follow one rule in `app/open.rs`. Something already open (same `source_path`, or a sample tab with no user path) is switched to and not read again, so unsaved edits survive. Anything else gets a new tab; only an untouched blank "Untitled" tab is reused. Desktop compares canonical paths. A browser gives only a file name, so the web host also compares the picked file with the tab's last saved document (`tab_holds_text`) and reports a different file of the same name instead of showing the open one as if it were that file. The bridge commands `load_sample` / `load_document` still replace the active tab, because the caller asked for that.
- **Dirty tab closing (`WQA-005`):** Tab `x`, `File -> Close Tab`, and `Cmd/Ctrl+W` now route through `request_close_tab(index)`. Clean tabs close immediately; dirty tabs populate `PendingTabClose { index, tab_id, title }`, opening a centered modal (`Cancel`, `Save`, `Discard Changes`). Confirming discard resolves the tab by its stable `tab_id` (`find_tab_index_by_id`) so concurrent tab switches cannot close the wrong document.

---

## 2. Trait-Based Subcircuit & PDK Parity Across Desktop and Web

Desktop CLI netlisting scans PDK directories on disk, whereas the Web IDE runs inside a browser sandbox with no direct filesystem access. Rather than duplicating resolution logic in `ferroschem-web`, we extended the shared `L2` abstractions:

1. **`LibraryProvider::load_schematic` (`WQA-002`):** External providers (`WebLibraryProvider` on Web, custom providers in tests) can now supply subcircuit `.sch`/`.fsch` sheets alongside symbols, and `SessionResolver::resolve_subcircuit` falls back from `project` to `external`.
2. **Bounded iterative lazy loading:** `Session::ensure_all_sheet_symbols_loaded` walks up to 16 hierarchy passes (capped at `4,096` items and deduplicated via `BTreeSet`s of attempted refs) so nested subcircuits and their symbols materialize on demand before `netlist.*`, `erc.run`, and `hier.descend`.
3. **Built-in `devices/launcher.sym` & `WebLibraryProvider` scripts (`WQA-006`):** Adding `launcher.fsym` eliminates `UnresolvedSymbol` diagnostics on PDK showcase sheets without external `devices/`. `WebLibraryHost` now indexes `.sch`/`.fsch`, `.tcl` generators, `xschemrc`, and `ferroschem.toml` in `PersistedLibraryBundle` (with `#[serde(default)]` for backward-compatible `IndexedDB` deserialization).
4. **Live `sim-bridge` PDK Environment Sync:** `ferroschem-cli sim-bridge` derives PDK variables (`PDK_ROOT`, `SKYWATER_MODELS`, `GF180MCU_MODELS`, `IHP_MODELS`, `MODELS_NGSPICE`) from its `--sandbox-includes` directories, returns them on `GET /health`, and auto-stages sanitized PDK `spinit`/`.spiceinit` files for matching PDK decks on `POST /v1/sim/run`. When the Web IDE tests bridge health, `WebSimHost` pushes those host paths into every open and future tab via `FerroSchemUi::sync_pdk_vars`.

---

## 3. Immediate-Mode FerroWave & Sim Drawer Ergonomics

- **Disjoint dataset re-seeding (`WRQ-010`):** When loading a dataset whose signal names differ from the prior plot, `reconcile_dataset` pruned all old traces, leaving `panes` holding empty `WaveformPaneConfig` structs (`!panes.is_empty()`), which skipped `seed_default_traces`. Checking `self.panes.is_empty() || self.total_trace_count() == 0` in both `reconcile_dataset` and `select_plot` guarantees plots always show traces immediately.
- **Multi-plot status & bounded drawer scroll (`WRQ-003`, `WRQ-004`):** `format_dataset_status` reports all plots when `ngspice` emits multiple analyses (e.g. `.ac` + `.tran`), and wrapping the `ngspice Log` and `Prepared Deck` `TextEdit::multiline` views in bounded `130 px` inner `ScrollArea`s keeps setup controls accessible after simulation runs.

## 4. One Tab Strip and Readable Selection

- **One strip (`shell/top_tabs.rs`):** document tabs, then one tab for each panel open as a full tab, in a single scrolling row with `+` at its right end. Exactly one tab looks selected. `Ctrl/Cmd+W` closes a panel tab when one is shown (`close_active_tab`), and closing it keeps the panel's data. Unread probes are counted beside `Waveforms` in the Simulate ribbon.
- **Selected items use `text_primary`:** `UiButton` picks the text colour for any selected button, so call sites cannot put accent text on an accent tint. A test computes the WCAG contrast (at least 4.5:1) for every theme; a theme that fails gets a weaker fill, not different text.
