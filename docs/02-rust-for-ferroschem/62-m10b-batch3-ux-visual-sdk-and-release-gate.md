# 62. Batch 3 UX, Visual Polish, Python SDK Ergonomics & 263-PDK Release Gate (M10B)

**M10B Batch 3** resolved all nine `P3` UX, visual, CLI, SDK, desktop, and web polish items (`M10B-011`, `013`, `014`, `017`, `018`, `019`, `021`, `022`, `024`) plus open retest items (`RQ-006`, `RQ-010`, `RQ-011`), followed by a full 263-schematic release audit across `sky130A`, `ihp-sg13g2`, and `gf180mcuD`.

---

## 1. Clean HDL Float Formatting (`M10B-011`)
Binary floating-point multiplication (such as `5.0 * 1e-6`) produces artifacts like `4.9999999999999996e-6`. In `crates/netlist/src/hdl_out/hdl.rs`, `format_clean_hdl_float` now formats through a 12-significant-digit scientific buffer (`format!("{val:.11e}")`), re-parses to `f64` for exact integer/fixed-point detection inside `(1e-4..1e9)`, and trims trailing zeros outside that range (`"5u"` -> `"5e-6"`, `"0.18u"` -> `"1.8e-7"`).

---

## 2. Actionable `ngspice` Diagnostics & Bridge Control-Loop Guard (`M10B-014`, `M10B-024`)
- **Failure log surfacing (`crates/sim/src/native.rs`):** `format_ngspice_failure_log` strips empty lines so blank lines never consume the error excerpt budget, prioritizes `stderr` and `stdout` lines matching SPICE diagnostic keywords (`undefined`, `cannot`, `error`, `fatal`, `singular`, etc.), and appends the non-empty tail up to 30 lines.
- **Unbounded `.control` loop rejection (`crates/sim/src/config.rs`, `apps/ferroschem-cli/src/sim_bridge.rs`):** `validate_deck_safety` rejects unconditionally infinite loops/jumps (`while true`, `dowhile 1`, `repeat` with empty/non-positive count, `goto`), while `validate_bridge_control_safety` rejects all `.control` control-flow loops (`while`, `dowhile`, `repeat`, `foreach`, `goto`) at `POST /v1/sim/run` with HTTP `400 Bad Request` in sub-millisecond time before acquiring or pinning `ngspice`.

---

## 3. Name-Based Command Targets & Strict Python SDK Options (`M10B-018`)
- **Engine (`crates/engine/src/edit.rs`, `edit_instance.rs`, `registry.rs`):** `resolve_prop_target` now resolves `{ "kind": "instance" | "pin", "name": "..." }` directly by designator or pin name (returning an explicit `InvalidParams` ambiguity or not-found error when matches != 1), and `sch.instance.place` accepts top-level `"name"` as a convenience alias for `props.name` (rejecting mismatches).
- **Python SDK (`python/ferroschem/session.py`):** `Session.place` and `BatchBuilder.place` validate keyword options against `_ALLOWED_PLACE_OPTS` (`name`, `props`, `rot`, `flip`, `snap`, `auto_name`), raising `TypeError` on typos instead of silently ignoring them. `BatchBuilder.set_prop` and `Session.set_prop` share `_resolve_prop_target` so `int`, `str`, and `dict` targets resolve natively inside both single calls and `with session.atomic(...)` batches.

---

## 4. Clean Desktop Discovery Cleanup (`M10B-019`)
`apps/ferroschem-desktop/src/main.rs` implements `eframe::App::on_exit` and `Drop` on `DesktopApp` to set `self.control_server = None`, dropping `ControlServer` deterministically so the control listener thread joins and `session.json` is deleted on clean exit.

---

## 5. Text Spacing, Stroke Glyphs, Legend Overflow & Measured Trace Priority (`M10B-013`, `M10B-017`, `RQ-006`)
- **Schematic renderers (`crates/render/src/{style/stroke_font,output/svg}.rs`):** Increased multi-line advance from `1.15` to `1.45` so dense multi-line annotations (`xTAG.sch` GPL headers) stay crisp and non-overlapping, emitted `<tspan x="..." dy="1.45em">` in SVG text output, and added stroke glyphs for `'—'`, `'–'`, `'•'`, `'·'`, `'…'`, `'°'`, `'±'`, `'µ'`, `'μ'`, `'Ω'`.
- **FerroWave offscreen plots (`crates/waveform/src/{stroke_text,render}.rs`, `apps/ferroschem-cli/src/sim.rs`):** Added matching Unicode stroke glyphs to `stroke_text.rs`, added an explicit `+{remaining} more` overflow indicator in SVG and PNG legends instead of silent clipping, and prioritized `--measure` signals when `--plot` is used without `--signal`.

---

## 6. Web Overlay Bridge & Responsive 640 px Top Bar (`M10B-021`, `M10B-022`, `RQ-010`, `RQ-011`)
- **Bridge multi-corner control (`crates/ui-egui/src/waveform/state.rs`, `apps/ferroschem-web/src/commands/bridge.rs`):** Added `WaveformUiState::select_plot` and `set_overlay_plots`, exposed `waveform_active_plot` and `waveform_overlay_plots` on `WebStateSnapshot`, and wired `"set_waveform_plot"` and `"set_waveform_overlays"` (`all`, `plots`, `toggle`).
- **Overlap-free narrow top bar (`crates/ui-egui/src/shell/mod.rs`, `home.rs`):** Split the top bar at responsive breakpoints (`< 840 px` compact icon buttons + omitted theme label, `< 760 px` dot-only persistence pill with full hover tooltip + icon-only `Home`), bounded the document tabs + `+` button in a clipped horizontal `ScrollArea`, and verified zero control overlap at `640 × 740` in `narrow_640x740_top_bar_controls_and_tabs_do_not_overlap`.

---

## 7. Release Gate (263-Schematic 3-PDK Audit)
Re-running `./target/release/ferroschem-cli netlist` across all 263 PDK schematics after Batch 3:
- **`sky130A`**: `96 / 96` (100.0%) default (`fail=0`, 2 fixtures with GUI-only `$IGNORE` warnings), `94 / 96` (97.9%) `--strict` (`test_short_option.sch` & `top.sch` which instantiates it).
- **`ihp-sg13g2`**: `108 / 108` (100.0%) default and `--strict` (`fail=0`, 2 gallery sheets cleanly reporting missing `sg13g2_Corner.sym` subcircuits).
- **`gf180mcuD`**: `59 / 59` (100.0%) default and `--strict` (`fail=0`, `0` diagnostics).
