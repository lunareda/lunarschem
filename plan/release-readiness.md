# Release readiness: what is open before 29 December 2026

The one place for the release plan and its progress. Keep it current on `main`: when an item is
done, mark it here in the same commit; `plan/STATUS.md` points here and does not repeat the list.
Written 2026-12-14, brought up to date 2026-12-18 at `main` `fe8c1c9`. Every change follows
`AGENTS.md` (grouped commits, the brand check before each commit, no merge into `main` without the
owner's word).

Estimates are in agent hours (owner, 2026-12-15): the time an agent works on the item, not counting
the owner's decisions and hand checks.

## Now (2026-12-27)

Release date: **29 December** (owner, 2026-12-26).

- **Open before the release:** the fresh public repositories and their settings (item H), the owner's hand
  checks and the Linux pass (item G, issue #32), and the merge of `perf/release-batch` here and in the docs
  repository (speed work, [`performance-results.md`](./performance-results.md); the page
  `reference/pdk-compatibility`), on the owner's word.
- **After the release (owner, 2026-12-26):** issues #38 (stimulus files), #39 (user-compiled Verilog-A in a
  testbench) and #40 (installer with tools).

## Earlier (2026-12-18)

1. **Pre-release polish & first-impression overhaul (Phases 1–4):**
   - **Phase 1 (Committed `c56a274` — Startup, Empty Canvas Quick-Start, & Script Console):** Launch on `Home -> Start` (Option B) with a clean blank tab and `On launch` preference (`Home page` / `Blank schematic`); enhanced Empty Canvas Quick-Start Overlay; cleared default Script Console Lua/Tcl drafts (templates remain in `Snippets`).
   - **Phase 2 (Implemented — Fundamentals, Starter Analog Models, & Tiered Examples):** Expanded `fundamentals` (55 symbols including JFETs, Zeners/Schottky/LEDs, pot/transformer/tline/vswitch, and XSPICE digital gates/bridges), expanded clean-room `starter.lib` (30 board/analog parts, surfaced in `Home -> Libraries`), and shipped a curated 17-example gallery (`Basic` / `Intermediate` / `Advanced` across `Analog` / `IC` / `Digital` / `Mixed-Signal` / `Symbol`) with automated `erc.run` + `ngspice` verification.
   - **Phase 3 (Implemented — Desktop Bundled `ngspice 47` & Lazy-Loaded SKY130 Core Pack):** Added `Source::Bundled` fallback in `lunarschem-toolpaths`, `register_bundled_tools()` in `lunarschem-desktop`, `scripts/build-ngspice-native.sh`, optional `linux-arm64`/`windows-arm64` dispatch targets + normalized `LunarSchem_${version}_...` filenames in `.github/workflows/release.yml`, and opt-in lazy-loaded SkyWater 130A Core Pack (`scripts/build-sky130-pack.py`, `pdk_pack.rs`, Desktop + Web/IndexedDB cache, `Home -> Libraries` card, Component Picker prompt, pre-open confirmation dialog).
   - **Phase 4 (Implemented — Item D, Item F, & Public Repo Docs):** Rewrote `README.md` for `0.1.0`, added `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`, and `.github/ISSUE_TEMPLATE/`, and implemented Item D netlist warnings. Moving `books/` into its own repository and consolidating/dropping `docs/` remain separate follow-ups before public cut.
2. **Multi-platform hardware & toolchain pass (starting 2026-12-19):** Local end-to-end setup and verification across **macOS ARM (Apple silicon)**, **Windows ARM64 (VM)**, **Windows x86_64**, **Ubuntu x86_64**, and **Ubuntu ARM64 (Raspberry Pi)**, recording step-by-step setup instructions for the separate `lunareda/docs.lunareda.org` repository.
3. **GitHub Actions is blocked on the private repo.** The organisation is on the Free plan for private repositories,
   its monthly Actions allowance is used up and there is no payment method, so every job is refused
   ("recent account payments have failed or your spending limit needs to be increased"). Plan: rehearse the full release workflow on the **fresh single-commit public repository** (alongside `LunarWave`) 1–2 days before the 29 Dec release (2026-12-26/27) — never flip the existing full-history private repo to public.

## What is left

| # | Item | Who | Agent hours | State |
|---|---|---|---|---|
| A | Actions running again: re-run `check` and `pdk-smoke` on `main`, a by-hand release run with `linux-x64` to prove the platform choice, then delete `feat/release-workflow` | Owner (billing), then agent | 0.5 | Waiting on billing |
| B | Docs site (issue #5), see below | Agent | 4 to 6 | Layout, install and feature pages are on the site; `reference/pdk-compatibility` is left |
| C | LunarLayout wording (issue #6), see below | Agent | 1 | Done (issue #6 closed) |
| D | Two netlist warnings: generator symbols with `@lab`, and `bus_replacement_char`, both unsupported today without a word | Agent | 1 | Done |
| E | Name cleanup, see below | Agent | 2 to 3 | Done 2026-12-20 |
| F | Changelog for 0.1.0; installer file names all `LunarSchem_0.1.0_...`; `README.md` v0.1.0 install section; `CONTRIBUTING.md`, `SECURITY.md`, issue templates | Agent | 1 to 2 | Done |
| G | Hand checks and QA pass, see below | Owner and agent | 2, plus fixes | Multi-platform pass 2026-12-19+ |
| H | Going public, see below | Owner decides, agent prepares | 1 to 2 | On the owner's word |
| I | In-app updates ([ADR 0036](./adr/0036-in-app-updates.md)): signed `latest.json`, update notice, Preferences > Updates, every installer kind; lab repo `lokesh31415/update-lab` | Agent, owner hand checks | 4 | Done (`b0b3ce2`); tried on every platform and installer kind |
| J | Layout editing in LunarLayout and inside LunarSchem ([plan](https://github.com/lunareda/lunarlayout/blob/main/plan/editor-plan.md)) | Agent | - | Done 2026-12-23, on `main` of both repositories; the gates in that plan pass. LunarLayout is tagged `v0.4.0`, and `Cargo.toml` names that tag. Not tried on Windows, Linux or a real phone (item G) |
| K | Releases of LunarWave and LunarLayout of their own (owner, 2026-12-25): neither repository has a release workflow yet, only `check.yml` | Agent, owner hand-tests | 3 to 5 | Not started; date to be set by the owner |

Housekeeping, any time, each on the owner's word: close issue #2 after the owner's hand check (the
feature is on `main`); delete the merged remote branches `feat/workspace`, `fix/ai-model-discovery`
and `plan/digital-sim`.

### B. Docs site (issue #5)

In `lunareda/docs.lunareda.org` (cloned beside this repository). The handbook under `docs/` was
removed on 2026-12-20; `HISTORY.md` summarises what it covered.

- Layout checks: change the docs site's rule that leaves them out; a guide (tools to install, how to
  run DRC, LVS and extraction, the Layout Checks and Layout panels); `drc`, `lvs`, `pex` and
  `layout` in the command line reference; a link from the home page.
- Pages for the other work since 13 December: workspaces, Import Model File and model includes, AI
  model downloads, Verilog and VHDL blocks, local model runners and coding assistants.
- An install page for the 0.1.0 installers, including how to open an unsigned app on macOS and
  Windows.
- Checked in a browser with the local browser agent.

### C. LunarLayout wording (issue #6)

The owner decided on 2026-12-22: a viewer and an editor, if the editor passes its gates (item J), else
the viewer. Then the same words go on the website, the LunarLayout README and the organisation profile. LunarLayout's
brand files are held back in the website repository's `brand/` folder.

### E. Product names left in the repository (done 2026-12-20)

- `HISTORY.md` records the private history once (from git, the status log, the ADRs and the
  learning handbook) and is not edited afterwards; the handbook (`docs/`), `plan/archive/` and the
  internal QA hand-over prompts were removed.
- AI provider and browser names were reworded out of prose (ADRs and plans); the dated QA and audit reports were removed; the code
  keeps the provider kinds and the program names local runner detection looks for (decision 3).
- Font names stay where they name a font: the font picker, code, licence texts and
  `ATTRIBUTION.md` (all open fonts).
- `AGENTS.md` is the one agent instruction file; `CLAUDE.md` is local and gitignored.
- The xschem author is named only in `ATTRIBUTION.md` and in the `Adapted from XSCHEM` copyright
  lines the ported files must keep.
- The brand check also knows browser names now.
- Still open: `books/` (its own repository, or dropped) carries AI and font names in its prefaces
  and figures.

### G. Hand checks and QA pass

- A checklist page for the owner: the desktop app and the installers on macOS (both chips), Windows
  and Linux (panels in their own windows, clipboard, the system menu bar, themes, the status bar,
  the Startup setting, opening VCD and FST files by dialog and by drag and drop, Import Model File
  with Allow Reading and Add File, removing a downloaded library, a real AI model download through
  the desktop or the Local Bridge), and a phone pass in both orientations.
- The web build is live-tested with the local browser agent, not by the owner.
- The release gate (M12): desktop, CLI, MCP and web QA, and the full PDK run green on the three PDKs
  (`pdk-full`, now weekly and by hand).
- Fixes from the checks, each merge into `main` on the owner's word.

### H. Going public

On the owner's word that the product is ready, not before:

- **LunarSchem goes public 1–2 days before launch (Dec 26–27)** as a fresh public repository from `main` with one first public commit;
  the full history stays private (decision 2). Never flip the existing private repo to public.
- LunarWave is made public the same day (decision 4); then one commit drops the private dependency
  token (`LUNARWAVE_READ_TOKEN`) and the `.cargo/config.toml` note.
- **LunarLayout is made public the same day too.** Both it and LunarWave are git dependencies: while
  either is private, nobody else can build LunarSchem from source.
- GitHub Pages turned on for the web app (including `/pdks/` for the lazy SKY130 core pack).
- The SKY130 pack needs no upload by hand: the release workflow builds it from the public PDK
  build (`scripts/build-sky130-pack.py --download`), stops if its SHA-256 is not the one the apps
  accept, puts it in the web app and attaches it to the draft release. The desktop app downloads
  it from the newest release, so every release must have it.
- Custom domains, set in each repository's Settings > Pages (with "Enforce HTTPS") and a DNS
  record at the domain registrar: `lunarschem` → `schem.lunareda.org` (CNAME to
  `lunareda.github.io`), `docs.lunareda.org` → `docs.lunareda.org` (CNAME), `lunareda.org` →
  `lunareda.org` (apex A/AAAA records to GitHub Pages). Verify the domain for the organisation
  in its settings first, so no one else can claim it. The two site repositories deploy on every
  push to `main`; the web app deploys with each release.
- Run CI `check`, `pdk-smoke`, and draft `release` rehearsal across `macos-arm64`, `windows-x64` and `linux-x64`. The other builds are marked `opt_in` until they are tested.
- Add the `LUNARSCHEM_UPDATE_KEY` secret (the update signing key, ADR 0036) to the public
  repository before the first tag; the release job stops without it.
- Tag `v0.1.0` from the owner's machine; the release workflow builds everything and makes a draft
  release with `SHA256SUMS`; the owner checks it and publishes.

## Done

| # | Item | Where on `main` |
|---|---|---|
| 1 | Verilog and mixed-signal simulation, phases 0 to 7, HDL in the browser included | `98ad623` |
| 2 | Three LunarWave bugs (AC copy as CSV, run labels, bus bit order); LunarWave v0.3.1, now v0.4.0 | `26d424c`, `026b2dc` |
| 3 | Flaky XSPICE compiler cache test: a start retried while the file is busy | `9cc0963` in `44baa8b` |
| 4 | IHP LVS property errors: `mm_ok` left out; the PDK suite does not show them | before 14 December |
| 6 | Opening VCD and FST files, with app tests | `a794196`, `11cd628` |
| 7 | Layout checks in the app window: DRC, LVS, extraction panels and the layout viewer (issue #2) | `6f020d1` |
| 11 | Child-sheet edits kept across a web reload, and the two save leftovers | `6e879cd` in `44baa8b` |
| 13 | Release workflow and installers, version 0.1.0, brand icons ([ADR 0032](./adr/0032-release-builds-installers-and-icons.md)) | `fd3ba8d` |
| 14 | Local model runners and coding assistants on this computer | `9ee7463` |
| - | Workspaces, external component models and includes, AI model downloads with approval | `56013f6`, `a1c5759`, `e30361b` |

Every installer was built on GitHub's runners and opened by hand (2026-12-15): Windows `.msi` and
zip, macOS `.dmg` and tar.gz (Intel; Apple silicon built on macOS 15), Linux `.deb`, AppImage and
tar.gz, and the web app. Each holds both programs, the licence files and the brand icon.

## Decisions

Settled with the owner on 14 December:

1. Verilog and mixed-signal simulation and the layout checks both go into the release in full.
2. LunarSchem goes public as a fresh repository with one first public commit; the full history
   stays private. Done only on the owner's word that the product is ready.
3. The assistant's provider kinds keep their names in the code, accepted on purpose. Docs and plans
   are still reworded.
4. LunarWave goes public on the same day as LunarSchem.

Settled on 15 December:

5. Version 0.1.0. Installers unsigned for now: macOS `.dmg`, Windows `.msi` and a portable zip,
   Linux AppImage, `.deb` and tar.gz. The web app on GitHub Pages. The brand icons from the website
   repository for LunarSchem and LunarWave ([ADR 0032](./adr/0032-release-builds-installers-and-icons.md)).
6. Keep `AGENTS.md` only; the second agent instruction file goes in the name cleanup.
7. The handbook under `docs/` is not updated; it is dropped before the public repository.
8. CI: `check` and `pdk-smoke` on pushes to `main`, pull requests and by hand; `pdk-full` weekly and
   by hand; `release` by hand with a choice of platforms, and on tags.
