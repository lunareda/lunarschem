# Status & Session Context

> Single source of truth for session continuity. Every agent must read this at session start and
> update it at the end of every finished task or phase.
>
> Full historical milestone log archived at [`plan/archive/STATUS-history.md`](./archive/STATUS-history.md).

## Developer Profile & Execution Mode
- **Rust experience:** Comfortable with FerroSchem's Rust architecture; learning through real implementation.
- **EDA / Schematic Capture experience:** Building schematic capture and xschem parity directly.
- **Mode:** **Direct Cohesive Execution (Teaching Phases Deprecated, 2026-12-18)** —
  - Teaching Phases (micro-slice pauses and per-slice `docs/` updates) are permanently off across all sessions for speed and token efficiency.
  - Execute cohesive phases end-to-end, maintaining strict zero-panic/zero-`unsafe`, `xtask`, and multi-platform QA checks.
  - `docs/` is frozen and marked for a separate low-cost consolidation pass (or dropped before public cut per Decision 7 in [`plan/release-readiness.md`](./release-readiness.md)).
  - `books/` is marked to be moved into its own repository before v0.1.0 release.

## Active Focus
- **Current Milestone:** **v0.1.0 Release Preparation (Target: 2026-12-29)** — tracked in [`plan/release-readiness.md`](./release-readiness.md).
- **Scheduled Multi-Platform Hardware & Toolchain Pass (2026-12-19–2026-12-20):**
  - End-to-end local installation, build, and toolchain verification across **macOS ARM (Apple silicon)**, **Windows ARM64 (VM)**, **Windows x86_64**, **Ubuntu x86_64**, and **Ubuntu ARM64 (Raspberry Pi)**, documenting step-by-step setup instructions for the separate `ferro-eda/docs.ferroeda.org` repository.
- **Pre-Launch Rehearsal Plan (2026-12-26–2026-12-27):**
  - Never flip the private full-history repository to public; publish the fresh single-commit public repository (alongside `FerroWave`) 1–2 days before release to run CI `check`, `pdk-smoke`, and draft `v0.1.0` release builds + GitHub Pages live tests.

## Completed Milestones Summary
All core architecture milestones (`M0`–`M11B`) and pre-release UI/simulation polish through `fe8c1c9` are complete on `main`. See [`plan/archive/STATUS-history.md`](./archive/STATUS-history.md) and [`plan/adr/`](./adr/) (`ADR 0001`–`ADR 0032`).

## Last Completed Slice
- **Release-Prep Phase 1 — Startup Option B, Empty Canvas Quick-Start, Script Console Defaults, & Repo Hygiene (working tree on `main`, 2026-12-18):**
  - **Repo Hygiene:** Updated [`AGENTS.md`](../AGENTS.md) and [`CLAUDE.md`](../CLAUDE.md) to permanently deprecate Teaching Phases in favor of Direct Cohesive Execution; archived full prior status log to [`plan/archive/STATUS-history.md`](./archive/STATUS-history.md) and slimmed `plan/STATUS.md`; updated [`plan/release-readiness.md`](./release-readiness.md) with Phases 1–4, the 5-machine Dec 19–20 hardware/toolchain pass, and the Dec 26–27 fresh-repo CI rehearsal plan.
  - **Clean Launch & Startup Pref (`crates/ui-egui`, `ferroschem-desktop`, `ferroschem-web`):** Added `StartupView` (`Home` / `BlankCanvas`) + `apply_startup_view()` in [`startup.rs`](../crates/ui-egui/src/app/startup.rs), `FerroSchemUi::new_blank()`, blank `Untitled.fsch` initialization in `new_on_home()` (skipping untitled `record_recent`), `On launch` dropdown (`prefs.startup.view`) in [`prefs_startup.rs`](../crates/ui-egui/src/home/prefs_startup.rs), and clean `new_on_home()` + `apply_startup_view()` wiring in Desktop and Web bootstrap.
  - **Empty Canvas Quick-Start Overlay & Empty Script Console (`empty_hint.rs`, `code_view.rs`, `script/`):** Updated [`empty_hint.rs`](../crates/ui-egui/src/shell/empty_hint.rs) to stay above `keyboard_inset`, wrap cleanly on phones, offer `Place part [A]`, `Wire [W]`, `Open examples`, `Open file...`, and show a desktop/tablet shortcut strip; added `CodeView::hint_text` and cleared default Lua/Tcl drafts in [`console.rs`](../crates/ui-egui/src/script/console.rs) with placeholder hints in [`console_ui.rs`](../crates/ui-egui/src/script/console_ui.rs) (all templates remain in `Snippets`).
  - **Verification:** `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` (including 4 new/updated tests across `ui-egui`, `ferroschem-desktop`, and `ferroschem-web`), `cargo xtask layers`, `cargo xtask brand-check`, `cargo xtask ui-components` (209 files), `cargo xtask web --release`, and sequential live `lagent` QA across Desktop Web, Mobile Portrait (`390x844`), Mobile Landscape (`844x420`), and native macOS `ferroschem-desktop` all passed and were visually verified from screenshots.
- **History Tab, Timeline Scrubber, & Undo/Redo Overhaul (`fe8c1c9` on `main`, 2026-12-17):**
  - Enriched `crates/engine` history snapshots, built dockable & Mobile `Sheet` `PanelId::History` (`Shift+Ctrl/Cmd+H`), inline `DocumentDiff` drawer, and non-clipping bottom scrubber bar.

## Immediate Next Slices
1. **Release-Prep Phase 2:** Expand `fundamentals` (missing analog/IC symbols + XSPICE digital gates), expand clean-room datasheet-fitted `starter.lib` (~14 additional board parts) and surface `starter` in `Home -> Libraries`, and build a tiered ~16–20 example gallery (`Basic` / `Intermediate` / `Advanced` × `Analog` / `IC` / `Digital` / `Mixed-Signal` / `Symbol`) with CI verification.
2. **Release-Prep Phase 3:** Bundle BSD-3-Clause `ngspice 47` in Desktop installers (`Bundled` fallback layer in `ferroschem-toolpaths`, optional `linux-arm64` / `windows-arm64` CI targets), and implement opt-in lazy-loaded SHA-256-verified **SkyWater 130A (`sky130A`) Analog Core Pack** (official Apache-2.0 symbols + BSIM4 models, cached locally / `IndexedDB`, `$PDK_ROOT` takes precedence).
3. **Release-Prep Phase 4:** Rewrite `README.md`, add `CHANGELOG.md` / `CONTRIBUTING.md` / `SECURITY.md` / issue templates, move `books/` out to its own repo, handle `docs/` consolidation, and complete Items D, F, and E in [`plan/release-readiness.md`](./release-readiness.md).

## Key Context & Checks
- **Checklist:** [`plan/release-readiness.md`](./release-readiness.md) is the canonical checklist before `v0.1.0` (2026-12-29).
- **Required verification before finishing any task:**
  `cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace && cargo xtask layers && cargo xtask brand-check && cargo xtask ui-components`
- **Live UI verification:** For UI changes, build `cargo xtask web --release` and verify Desktop Web, Mobile Portrait (`390x844`), Mobile Landscape (`844x420`), and native `ferroschem-desktop` sequentially via `lagent`.
