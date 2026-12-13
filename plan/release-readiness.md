# Release readiness: what is open before 29 December 2026

Written 2026-12-14 from `main` at `a794196`, `plan/STATUS.md`, the M11 stress report, the
`plan/digital-sim` branch, FerroWave `main` at `60f40fb` and the open issues of both repositories.
Nothing here is fixed yet: fixing starts once the owner agrees to this plan. Every fix follows
`AGENTS.md` (one grouped commit per item, the brand check before each commit, no merge into
`main` without the owner's word).

Sizes: **S** is half a day or less, **M** one to two days, **L** three days or more.

## Summary

| # | Item | State found | Size |
|---|---|---|---|
| 1 | Verilog and mixed-signal simulation | Phases 0, 1 and 1B done on `plan/digital-sim`; phases 2 to 7 left | L (two weeks of work) |
| 2a | Copy as CSV gives nothing on an AC plot | Cause found in FerroWave | S |
| 2b | Runs of one sweep in one file share a label | Cause found in FerroWave | S |
| 2c | Grouping lanes into a bus reverses the bits | Cause found in FerroWave | S |
| 3 | Flaky XSPICE compiler cache test | Cause found (a race in how the test writes its mock compiler) | S |
| 4 | IHP LVS property errors on the newer PDK | Already fixed on `main`; only a re-run and a stale line in `STATUS.md` left | S |
| 5 | Product names left in the repository | Listed in [release-readiness-names.md](./release-readiness-names.md) | M |
| 6 | Nobody has opened a VCD or FST file in the app | No test drives the app with one; the web test hook takes text only | M |
| 7 | Layout checks in the app window (issue #2) | Not started; the website already announces it | L |
| 8 | Docs site page for layout checks (issue #5) | Not started; other repository | M |
| 9 | Public wording for FerroLayout (issue #6) | A decision | S |
| 10 | Going public: private FerroWave dependency, old commit messages | Decisions, then S | S |
| 11 | Child-sheet edits lost on a web reload | Known since the save fix; still open | M |
| 12 | Hand checks never done on the desktop app, web build and phones | Listed in `STATUS.md` | M |
| 13 | Release gate (M12): packaging and a final QA pass | No release workflow exists | L |

Items 1 and 7 are each large, and both are planned before the release. Together with the
release gate they do not fit in 16 days with room for fixes. Decision 1 below asks which gives way.

## 1. Verilog and mixed-signal simulation

Runs in its own task on `plan/digital-sim` (`328b7a4`); this plan does not touch that branch.
From its plan (`plan/digital-sim.md` on that branch):

- Done: phase 0 (decisions, tool check), phase 1 (`crates/hdl` header readers, diagnostics,
  `[digital]` config), phase 1B (ngspice digital models in the browser build, the quit crash
  fixed by patching `relink()`).
- Left: phase 2 (digital run back-ends, `hdl.*` commands, CLI), phase 3 (UI: setup form, source
  tab, results in logic lanes), phase 4 (digital blocks as symbols, all-digital schematics),
  phase 5 (mixed-signal co-simulation: netlisting, logic families, bridges, merged results, ERC),
  phase 6 (Local Bridge endpoints for the browser), phase 7 (validation on real designs, then
  fixes).
- Also open on that branch: the Rust side ignores the worker's VCD bytes until phase 5; the tool
  check on the other two desktop systems is still to do on the owner's machines.
- Then: the owner's yes to merge into `main`.

Proposal: keep phases 2 to 5 for the release and move 6 (browser endpoints) after it, unless
decision 1 says otherwise. Phase 7 shrinks to the ngspice examples and one design per PDK.

## 2. Three FerroWave bugs

All three live in `ferro-eda/ferrowave`; FerroSchem only uses `ferrowave-egui`. The fixes go into
FerroWave as one commit, tagged `v0.3.1` (tags are pushed from the owner's machine), and FerroSchem
moves its five git dependencies to that tag in one commit.

### 2a. Copy as CSV on an AC plot copies nothing
- **Cause:** `visible_traces_csv` (`crates/ferrowave-egui/src/analysis/export_csv.rs`) keeps a trace
  only when `real_trace` returns it, and `real_trace` (`analysis/mod.rs:148`) returns `None` for
  complex signals. An AC plot has only complex traces, so there are no columns, the function returns
  `None` and `copy_visible_traces_csv` copies nothing without saying so.
- **Fix:** for a complex trace write two columns, magnitude in dB and phase in degrees, named
  `|name| (dB)` and `∠name (deg)` as the plot legend does (the same conversion as `spec.rs`). When
  nothing can be copied, show a short message instead of doing nothing.
- **Test:** an AC dataset with two complex traces gives a header of frequency plus four columns and
  one row per visible point; an empty pane reports why.

### 2b. Runs of one sweep in one file get the same label
- **Cause:** `Plot::display_label` (`crates/ferrowave/src/model/mod.rs:256`) uses the corner tag, then
  the plot name. ngspice writes the same plot name (for example "Transient Analysis") for every run
  in one `.raw` file, and a file opened on its own has no corner, so every run reads the same in
  the plot picker and in overlay legends (`ferrowave-egui/src/spec/mod.rs:131`).
- **Fix:** a dataset-level helper gives each plot a unique label: when two or more plots would read
  the same, add the run number (`Transient Analysis, run 2`). Keep `name=value` sweep labels and
  corner tags as they are. This also covers the "Later" note in FerroWave's `STATUS.md` about
  legend entries repeating the plot name.
- **Test:** a file with three runs of one analysis gives three different labels; a corner run and
  a `name=value` run keep their labels.

### 2c. Grouping lanes into a bus makes the top lane the most significant bit
- **Cause:** `group_lanes_into_bus` (`crates/ferrowave-egui/src/state/overlays.rs:131`) takes the
  visible one-bit lanes in their order on screen and makes the first one the most significant bit.
  Lanes are usually listed `d[0]`, `d[1]`, `d[2]`, so the bus value comes out bit-reversed.
- **Fix:** when every member name ends in an index (`d[3]`, `d3`, `d_3`) with a common stem, order
  them by index, highest first, and name the bus `stem[hi:lo]`; otherwise keep the screen order. Add
  "Reverse bit order" to the bus lane's menu for the cases names cannot settle.
- **Test:** grouping `d[0]..d[3]` listed upward reads the value written in the VCD fixture; lanes
  without indices keep screen order; reversing twice gives the original.

## 3. Flaky XSPICE compiler cache test

- **Test:** `models::xspice_cm::tests::compiles_xspice_cm_with_cache_and_enforces_allowed_dirs`
  (`crates/sim/src/models/xspice_cm/tests.rs`), about 1 run in 20 on Linux.
- **Cause:** the recorded failure is "Text file busy" when running the mock compiler script the test
  has just written. On Linux, while one test thread holds a file open for writing, another test
  thread that starts a process copies that open file into its child for a moment, until the child
  starts its program. If the first test runs its new script in that moment, the kernel refuses
  with "Text file busy". The Verilog-A compiler test (`models/openvaf/tests.rs`) writes its mock the
  same way and can fail the same way.
- **Fix:** one shared test helper writes mock scripts through a short child process (so the test
  process never holds a writable handle on them), used by both tests. As a second guard, the
  compiler runner retries a start that fails with "Text file busy" up to three times, 20 ms apart;
  this never hides a real fault because a real compiler is not being written at that moment.
- **Test:** run the sim crate's tests 200 times with 16 threads on Linux, with no failure, before
  and after the change (to show it failed before).

## 4. IHP LVS property errors

- **State:** fixed on `main` on 2026-12-13 (stress report point 7): newer IHP symbols add `mm_ok` to
  every device and the Netgen set-up now deletes it (`crates/verify/src/checks/lvs.rs:221`, test in
  `crates/verify/tests/lvs_runs.rs:117`). `plan/STATUS.md` still lists it as open.
- **Left:** check that the nightly full PDK run (`.github/workflows/pdk-full.yml`) passes the four
  IHP blocks with the newer PDK, and correct the line in `STATUS.md`. If the nightly run uses the
  older PDK, run the four blocks once by hand on Linux with the newer one.

## 5. Product names left in the repository

The brand check covers commercial EDA names, and the repository passes it; the two lines that keep
a simulator's name as an xschem file format key are marked and stay, because the format needs them.
On 2026-12-12 the owner chose to leave AI provider, browser and font names for now and remove them
before going public. [release-readiness-names.md](./release-readiness-names.md) lists every file and
line by kind, without the names.

Proposed cleanup, one commit:

- **Delete** the internal QA prompts and handovers that are about driving a browser and are not
  useful to readers: `plan/m10b-qa-handover-prompt.md`, `plan/web-e2e-qa-handover-prompt.md`,
  `plan/web-e2e-qa-retest-prompt.md`, `plan/ui-components-qa-handover.md`. Keep the QA plans and
  reports, reworded ("a browser's developer tools").
- **Reword** handbook chapters, ADRs, `STATUS.md`, `architecture.md`, `README.md` and the book
  prefaces to describe the feature ("the assistant's two provider wire formats", "a headless
  browser", "the bundled UI and code fonts").
- **Code** (assistant config and protocol, assistant panel, Home status, web bridge and their
  tests): rename the provider kinds after their wire formats, and show the provider name in the
  UI only as text the user types or picks from a list stored outside the repository. Needs the
  owner's call (decision 3).
- **Fonts:** the open font licences require their reserved names, so `ATTRIBUTION.md`, the licence
  texts in `crates/ui-egui/assets/fonts/` and the font file names stay; prose in docs and plans is
  reworded; the book figures' SVG `font-family` lists become generic families (`sans-serif`,
  `monospace`).
- **Agent instruction files:** the second instruction file beside `AGENTS.md` is named after an AI
  product; proposal: keep `AGENTS.md` only and drop the other file and the references to it
  (decision 3).
- **Guard:** add the AI provider and browser names to the brand check's list once the cleanup
  passes, so they do not come back.

## 6. Opening VCD and FST files in the app

- **State:** `wave.load` reads `.raw`, VCD and FST and has engine tests
  (`crates/engine/src/simulation/sim/tests.rs:203`). The desktop and web import dialogs accept the
  files. Nothing drives the app itself with one, and nobody has opened one by hand.
- **Gap for testing:** the web test hook `ingest_files` (`apps/ferroschem-web/src/commands/bridge.rs`)
  takes text only and routes files as designs, so it cannot import an FST file as a waveform.
- **Fix and tests:**
  1. A web test hook `import_waveforms { name, bytes_base64, append }` that queues the same event the
     Import waveforms dialog does (`WebFileEvent::RawImported`).
  2. An automated browser test in CI: build with `cargo xtask web`, serve `dist/`, open it in a
     headless browser through an open-source test driver, wait for `window.ferroschem`, import the
     counter VCD and FST fixtures, and check through the status snapshot that a waveform pane opened
     with the expected lanes and bus; keep a screenshot as a CI artefact. Runs on pushes to `main`
     and nightly, not on every pull request, to keep CI time down.
  3. A desktop test: deliver the same fixtures through the desktop's import path to a headless UI
     and check the lanes.
  4. A short hand-check list for the owner: open each fixture on the desktop app and in the web
     build, by dialog and by drag and drop; check that drag and drop of a waveform file imports it
     rather than reporting an unknown design file.
- **Size:** M (the CI browser job is most of it).

## 7. Layout checks in the app window (issue #2)

DRC, LVS and extraction work as engine commands and on the command line; the app has no panel for
them, and the website already says FerroSchem runs them. Issue #2 asks for DRC and LVS panels with
cross-probing, the extraction overlay, honest reporting of missing tools, and a read-only layout
viewer on `crates/layout-view`. That is M11 phases 2 to 4 plus phase 1's viewer: L, at least a week.

Proposal: for the release, a Verify panel that runs DRC and LVS and lists the results with click to
select on the sheet, and extraction with the before and after overlay; move the layout viewer after
the release and say so on the website. See decision 1.

## 8. Docs site (issue #5)

In the docs repository: change its rule that leaves layout checks out, add a guide (tools to install,
how to run DRC, LVS and extraction), add `drc`, `lvs`, `pex` and `layout` to the command line
reference, link it from the home page. M. That repository is not attached here yet.

## 9. FerroLayout wording (issue #6)

A decision: what will exist on 29 December (nothing, a first viewer, or more), then the same words
on the website, the FerroLayout README and the organisation profile. S once decided.

## 10. Going public

- **FerroWave is private.** FerroSchem fetches it as a private git dependency
  (`.cargo/config.toml`, CI token `FERROWAVE_READ_TOKEN`). If FerroSchem goes public alone, nobody
  else can build it. Proposal: make FerroWave public on the same day, then drop the token and the
  config note in one commit.
- **Old commit messages.** Commits `4132e47`, `4b7c6fd` and `8d5ae90` name two simulators. Going
  public shows them. Rewriting history is not allowed without the owner's yes, so the choices are:
  leave them, or the owner approves a one-time rewrite before the switch, or publish a fresh
  repository with a single first commit. Decision 2.
- **Fully merged branches** (`feat/wave-load-vcd-fst` and those listed earlier) can be deleted by the
  owner before the switch.

## 11. Child-sheet edits lost on a web reload

From the save fix (ADR 0015): web auto-save keeps only the top sheet, so edits inside a subcircuit
not yet saved are lost on a reload. Two smaller leftovers: `ferroschem-cli --output` writes the sheet
shown, and web Save As downloads the sheets even when its dialog is cancelled.

- **Fix:** store every changed sheet in the auto-save record (the export already has per-sheet text
  through `doc.sheets.unsaved`), restore them on start-up, and keep reading old records. CLI writes
  the top sheet; Save As waits for the dialog.
- **Test:** edit inside a descended subcircuit, reload the storage from the in-memory backend, and
  find the edit; an old record still opens.
- **Size:** M. This one protects user data, so it is in the plan even though nobody listed it.

## 12. Hand checks

`STATUS.md` lists checks nobody has done: the desktop app on each desktop OS (panels in their own
windows, clipboard, the system menu bar, themes, the status bar, the Startup setting), the web build
for UI phases 5 to 10, and a phone pass in both orientations. Proposal: one checklist page the owner
works through on 26 and 27 December, with findings fixed on 27 and 28.

## 13. Release gate (M12)

The execution plan's gate: desktop, CLI, MCP and web QA, and the three PDKs green. Also needed and not
in the repository yet: a release workflow that builds the desktop app and CLI for each desktop OS and
attaches them to a release, the web build deployed, a version number and a changelog. L.

## Smaller open points found on the way (after the release unless the owner says otherwise)

- Stress report points 3, 5, 6, 8, 9 and 10, and the two cases that are not supported without a
  warning (generator symbols with `@lab`, `bus_replacement_char`). Adding the two warnings is S and
  worth doing before the release.
- About 60 files are over 700 lines.
- `STATUS.md` still says the UI component work is in progress on `refactor/ui-components`, which is
  merged; corrected with item 4's line.

## Order of work

| Days | Work |
|---|---|
| 14 Dec | Owner's decisions below. Items 2a to 2c in FerroWave, tag `v0.3.1`, move the pin. Item 3. Item 4. |
| 15 to 16 Dec | Item 6 (hook, browser test in CI, desktop test). Item 11. The two warnings. |
| 14 to 24 Dec | Item 1 phases 2 to 5 in their own task, alongside. |
| 17 to 22 Dec | Item 7 as decided. Item 9's wording. Item 8 if the docs repository is attached. |
| 22 to 23 Dec | Item 5 cleanup, after the other doc edits so nothing brings the names back; brand check widened. |
| 23 to 25 Dec | Item 13's release workflow, version and changelog. Item 1 phase 7 (reduced). |
| 26 to 27 Dec | Item 12 hand checks by the owner; full QA pass; nightly PDK run green. |
| 27 to 28 Dec | Fixes from the checks. Owner's yes on each merge into `main`. Item 10's switch prepared. |
| 29 Dec | Release: both repositories public, release built from `main`. |

## Decisions for the owner

1. Items 1 and 7 do not both fit in full. Keep digital simulation phases 2 to 5 and a reduced Verify
   panel (no layout viewer), or another split?
2. Old commit messages that name two simulators: leave them, rewrite once, or publish a fresh
   repository?
3. Names in code and file names: rename the assistant's provider kinds after their wire formats, and
   keep `AGENTS.md` as the only agent instruction file?
4. FerroWave public on the same day as FerroSchem?
