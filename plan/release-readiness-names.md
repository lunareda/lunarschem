# Product names left in the repository

Companion to [release-readiness.md](./release-readiness.md), item 5. Every line below names a
product that is not open source, or an open font whose licence reserves its name. The names
themselves are left out on purpose; open each line to see it. Built on 2026-12-14 from `main` at
`a794196` with a word scan, so a few lines may use a word in its ordinary sense: check each one
during the cleanup.

The two lines that keep a simulator's name as an xschem file format key stay, as before:
`crates/format/src/xschem/parser.rs:339` and `crates/format/src/xschem/writer.rs:60`.

## AI providers and assistants

Includes references to the agent instruction file named after an AI product.

- `AGENTS.md`: 74
- `CLAUDE.md`: 1, 3
- `README.md`: 63
- `apps/ferroschem-web/src/commands/bridge.rs`: 894, 897
- `apps/ferroschem-web/tests/bridge.rs`: 208, 209, 210
- `books/graphics-foundations/chapters/00_preface.html`: 15
- `books/schematic-to-netlist/chapters/00_preface.html`: 15
- `crates/assistant/src/config.rs`: 35, 38, 39, 46, 47, 55
- `crates/assistant/src/protocol.rs`: 3, 4, 15, 180, 198, 305, 317, 322, 330, 391, 482, 494, 499
- `crates/assistant/tests/controller.rs`: 177, 178, 179
- `crates/assistant/tests/protocol.rs`: 98, 99, 100, 148, 158
- `crates/ui-egui/src/assistant/panel.rs`: 483, 694, 695
- `crates/ui-egui/src/home/status.rs`: 511, 512
- `docs/02-rust-for-ferroschem/27-byoa-assistant-sans-io-and-secret-redaction.md`: 24, 28, 29, 52
- `docs/02-rust-for-ferroschem/28-assistant-panel-and-inline-diff-review.md`: 66
- `docs/02-rust-for-ferroschem/29-desktop-http-keychain-and-web-fetch-bridge.md`: 5
- `docs/02-rust-for-ferroschem/32-pwa-packaging-service-worker-and-xtask-web.md`: 41
- `docs/02-rust-for-ferroschem/76-size-classes-sheets-and-a-phone-layout.md`: 214
- `docs/03-architecture/01-command-engine-and-ai.md`: 31, 77
- `docs/README.md`: 48
- `plan/STATUS.md`: 69, 436
- `plan/adr/0001-license-name-ui.md`: 9
- `plan/adr/0007-assistant-panel-and-review-before-apply.md`: 10, 39, 64
- `plan/ferrowave-split.md`: 15, 148
- `plan/mobile-browser-layout.md`: 414
- `plan/ui-components-qa-handover.md`: 105
- `plan/web-e2e-qa-handover-prompt.md`: 35
- `plan/web-e2e-qa-plan.md`: 51, 83, 164, 168, 174, 178
- `xtask/src/brand.rs`: 98

## Web browsers

Only lines that name a browser product. Code that uses the same word for the app's own window
frame is left out.

- `docs/02-rust-for-ferroschem/12-egui-immediate-mode-and-headless-ui-testing.md`: 34, 38
- `docs/02-rust-for-ferroschem/13-cross-platform-eframe-desktop-and-wasm-runners.md`: 33, 35
- `docs/02-rust-for-ferroschem/30-wasm-browser-file-io-and-async-channels.md`: 12, 14
- `docs/02-rust-for-ferroschem/64-semantic-typography-bundled-ofl-fonts-and-persistence.md`: 42
- `docs/02-rust-for-ferroschem/65-home-dashboard-host-telemetry-and-ui-polish.md`: 27, 29, 40
- `docs/README.md`: 34, 85, 86
- `plan/STATUS.md`: 24, 55, 155, 159, 183, 282, 283, 286, 459
- `plan/adr/0004-render-layer-visual-verification-and-ui-design.md`: 59
- `plan/adr/0008-full-web-ide-file-io-storage-and-pwa.md`: 35, 38
- `plan/architecture.md`: 59
- `plan/m10b-qa-handover-prompt.md`: 1, 3, 20, 22, 26, 55
- `plan/m10b-qa-report.md`: 67, 296, 297, 303, 305, 317, 320, 324, 396, 513
- `plan/web-e2e-qa-handover-prompt.md`: 1, 3, 10, 19, 21
- `plan/web-e2e-qa-plan.md`: 3, 24, 28, 78, 85, 93, 105, 204, 321, 324, 348, 384, 430
- `plan/web-e2e-qa-retest-prompt.md`: 3, 10, 24

## Fonts

`ATTRIBUTION.md`, the licence texts and the font file names must keep the names their licences
reserve. The book figures name fonts in their SVG `font-family` lists.

- `ATTRIBUTION.md`: 22, 23, 24
- `apps/ferroschem-desktop/src/settings/prefs/tests.rs`: 117, 123
- `apps/ferroschem-web/index.html`: 31
- `books/common/figures.py`: 35
- `books/common/kepub.py`: 49, 140, 177, 226
- `books/graphics-foundations/images/fig01_vector_vs_raster.svg`: 4, 11, 23, 25, 27, 29, 39, 41, 43, 45, 47, 49, 57, 59, 61, 63, 65, 67, 69, 76, 78, 80, 82, 84, 86, 93, 95, 97, 99, 101, 103, 105, 113, 115, 117, 119, 121, 123, 133, 135, 137, 139
- `books/graphics-foundations/images/fig02_render_pipeline.svg`: 4, 5, 9, 10, 11, 15, 16, 20, 21, 25, 26
- `books/graphics-foundations/images/fig03_coord_spaces.svg`: 4, 14, 16, 29, 31, 38
- `books/graphics-foundations/images/fig04_bbox_sentinel_bug.svg`: 4, 8, 10, 12, 16, 18
- `books/graphics-foundations/images/fig06_cursor_zoom.svg`: 4, 11, 18, 22, 26, 27, 35, 36
- `books/graphics-foundations/images/fig07_unoccluded_fit.svg`: 7, 11, 20, 27, 38, 39
- `books/graphics-foundations/images/fig08_basis_vectors.svg`: 4, 14, 15, 16, 18, 28, 29, 30
- `books/graphics-foundations/images/fig09_flip_and_rotate.svg`: 4, 31
- `books/graphics-foundations/images/fig10_arc_cardinal_bbox.svg`: 4, 12, 13, 15, 23, 24, 26
- `books/graphics-foundations/images/fig11_point_to_segment.svg`: 4, 5, 9, 13, 17, 18
- `books/graphics-foundations/images/fig11b_arc_tessellation.svg`: 4, 10, 13
- `books/graphics-foundations/images/fig12_layer_palettes.svg`: 44, 45, 46, 88, 89, 90, 132, 133, 134
- `books/graphics-foundations/images/fig13_nested_placement.svg`: 4, 16
- `books/graphics-foundations/images/fig13b_text_unflip.svg`: 4, 12, 20, 28, 30, 38, 46, 54
- `books/graphics-foundations/images/fig14_adaptive_grid.svg`: 4, 6, 15, 24, 33, 37, 39, 44, 49, 54, 59, 64, 69, 73, 75, 80, 85, 90, 95, 100, 105
- `books/graphics-foundations/images/fig16_stroke_to_pixels.svg`: 4, 9, 15, 25, 27, 29, 31, 39, 41, 43, 45, 47, 49, 51, 55, 57, 59, 61, 63, 65, 67, 69, 71, 73, 75, 79, 81, 83, 85, 87, 89, 91, 99, 101, 103, 105
- `books/graphics-foundations/images/fig17_frame_loop.svg`: 4, 5, 7, 8, 10, 11, 13, 14, 23
- `books/graphics-foundations/images/fig18_tessellated_line.svg`: 17, 18
- `books/graphics-foundations/images/fig19_window_layouts.svg`: 4, 7, 9, 11, 13, 14, 15, 17, 21, 22, 26, 27
- `books/graphics-foundations/images/fig20_bounding_tree.svg`: 22
- `books/schematic-to-netlist/cover.svg`: 75, 76, 77, 78, 120
- `books/schematic-to-netlist/images/ch01_inverter_nets.svg`: 32, 33, 34, 35, 36, 37
- `books/schematic-to-netlist/images/ch01_steps.svg`: 4, 5, 7, 8, 9, 13, 14, 15, 19, 20, 21, 25, 26, 27, 31, 32, 33
- `books/schematic-to-netlist/images/ch02_inverter.svg`: 32, 33, 34, 35, 36, 37
- `books/schematic-to-netlist/images/ch02_sweep.svg`: 11, 12, 14, 16, 18
- `books/schematic-to-netlist/images/ch02_touch_cases.svg`: 4, 11, 13, 21, 23, 30, 32, 43, 45, 52, 54, 61
- `books/schematic-to-netlist/images/ch03_groups.svg`: 3, 7, 11, 15, 17, 18, 22, 26, 30, 32, 33, 37, 39, 40, 44, 46
- `books/schematic-to-netlist/images/ch03_halving.svg`: 4, 6, 10, 14, 18, 22, 24, 34, 36, 38, 40, 42
- `books/schematic-to-netlist/images/ch04_label_joins.svg`: 6, 10, 11, 12
- `books/schematic-to-netlist/images/ch04_two_names.svg`: 36, 38, 39
- `books/schematic-to-netlist/images/ch05_fill_template.svg`: 3, 4, 38, 40, 42, 44
- `books/schematic-to-netlist/images/ch06_array.svg`: 4, 9, 10, 11, 13, 20, 27, 34, 41
- `books/schematic-to-netlist/images/ch06_bits.svg`: 4, 6, 8, 10
- `books/schematic-to-netlist/images/ch06_tap.svg`: 4, 6, 9, 11
- `books/schematic-to-netlist/images/ch07_block.svg`: 4, 10, 12, 14, 27, 38, 40
- `books/schematic-to-netlist/images/ch07_tree.svg`: 6, 9, 11, 15, 18, 20, 24, 27, 29, 31
- `books/schematic-to-netlist/images/ch08_ring.svg`: 9, 10, 11, 15, 16, 17
- `books/schematic-to-netlist/images/ch08_wave.svg`: 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 31
- `books/schematic-to-netlist/images/ch09_buf4.svg`: 8, 10, 12, 13, 14
- `books/schematic-to-netlist/images/ch10_drivers.svg`: 4, 7, 9, 13, 15, 18, 20, 24, 26, 29, 31, 35
- `books/schematic-to-netlist/images/ch10_near_miss.svg`: 4, 9, 15
- `books/schematic-to-netlist/images/ch11_colours.svg`: 3, 4, 6, 10, 11, 13, 17, 18, 20, 24, 25, 27, 31, 32
- `books/schematic-to-netlist/images/ch11_layout.svg`: 23, 24, 25, 26, 28, 30, 32, 34
- `books/schematic-to-netlist/images/ch11_rings.svg`: 16, 18, 20, 22, 24, 26, 34, 36, 38, 46, 48, 50
- `crates/ui-egui/assets/fonts/OFL-Inter.txt`: 1
- `crates/ui-egui/assets/fonts/OFL-JetBrainsMono.txt`: 1
- `crates/ui-egui/src/home/settings.rs`: 249
- `crates/ui-egui/src/style/typography.rs`: 50, 68, 69, 77, 78, 83, 86, 96, 97, 98, 99, 107, 118, 141, 161, 535, 537, 541, 544, 570, 573, 587
- `docs/02-rust-for-ferroschem/64-semantic-typography-bundled-ofl-fonts-and-persistence.md`: 9, 11, 13, 42
- `docs/02-rust-for-ferroschem/72-text-roles-one-preferences-body-and-a-palette-that-remembers.md`: 43
- `docs/README.md`: 85
- `plan/STATUS.md`: 24, 121, 157, 159, 393
- `plan/ui-components-plan.md`: 651, 652, 654, 655, 657, 659, 660, 685, 686, 688
