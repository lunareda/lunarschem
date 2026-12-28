# Release readiness: what is open before 29 December 2026

The one place for the release plan and its progress. Keep it current on `main`: when an item is
done, mark it here in the same commit; `plan/STATUS.md` points here and does not repeat the list.
Written 2026-12-14, brought up to date 2026-12-27 at `main` `64c6747`. Every change follows
`AGENTS.md` (grouped commits, the brand check before each commit, no merge into `main` without the
owner's word).

Estimates are in agent hours (owner, 2026-12-15): the time an agent works on the item, not counting
the owner's decisions and hand checks.

## Now (2026-12-27)

Release date: **29 December** (owner, 2026-12-26). Code freeze on the morning of 28 December
(owner, 2026-12-27), then the release work in this order (item H):

1. **Freeze:** every branch merged or set aside, every commit and tag pushed from every computer.
   Open on 27 December: `perf/release-batch` here, in LunarLayout (it then conflicts only in
   `plan/STATUS.md`) and in the docs repository, and LunarLayout `v0.5.3` with this repository's
   pin moved to it.
2. **History clean-up** (owner, 2026-12-27): the history is kept, cleaned, and pushed to new
   repositories under today's names; the current ones are renamed with `_legacy` and stay private.
3. **Repositories public**, without an announcement; then branch protection, secrets, Pages and
   domains.
4. **Test releases** `0.0.1`, `0.0.2` and so on, published as normal releases, until the builds and
   the update check work on every platform.
5. **`v0.1.0`**, then the website and the organisation page, and the announcement last.

After the release (owner, 2026-12-26): issues #38 (stimulus files), #39 (user-compiled Verilog-A in a
testbench) and #40 (installer with tools).

## What is left

| # | Item | Who | Agent hours | State |
|---|---|---|---|---|
| A | Actions running again: on the public repositories Actions is free, so the first pull request into `main` runs `check` and `pdk-smoke` (or start them by hand); then a by-hand release run with `linux-x64` | Owner (billing), then agent | 0.5 | When the repositories are public |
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
feature is on `main`); delete the merged remote branches (on 27 December: `chore/new-library-tags`,
`docs/buck-waveforms`, `docs/new-label-pictures`, `feat/docs-links`, `feat/mcp-tools`, `fix/cli-bugs`,
`fix/cursor-figures`, `fix/mcp-findings` and `fix/mcp-findings-main`). Do it before the history
clean-up, so the new repositories start without them.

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
- `books/` moved to its own public repository, `lunareda/books` (28 December 2026), and the `tutorial/`
  workspace was removed.

### G. Hand checks and QA pass

- A checklist page for the owner: the desktop app and the installers on macOS (both chips), Windows
  and Linux (panels in their own windows, clipboard, the system menu bar, themes, the status bar,
  the Startup setting, opening VCD and FST files by dialog and by drag and drop, Import Model File
  with Allow Reading and Add File, removing a downloaded library, a real AI model download through
  the desktop or the Local Bridge), and a phone pass in both orientations.
- The web build is live-tested with the local browser agent, not by the owner.
- The release gate (M12): desktop, CLI, MCP and web QA, and the full PDK run green on the three PDKs
  (`pdk-full`, nightly and by hand).
- Fixes from the checks, each merge into `main` on the owner's word.

### H. Going public

On the owner's word that the product is ready, not before. Each step names who does it and how to
know it worked.

1. **Freeze** (owner and agents). Merge or set aside every branch in all six repositories, push
   every commit and tag from every computer, and stop pushing. Worked when no computer holds a
   commit or tag that GitHub lacks.
2. **Clean the history** (owner on GitHub; the cleaning runs on the owner's computer, because tags
   cannot be pushed from the cloud). The cleaning script is kept outside the repositories, because
   it holds the words it replaces. It maps personal email addresses in commit authors to the
   owner's GitHub no-reply address, rewords two product names in old files, and replaces a home
   folder path and a private network address. Rename each repository to `<name>_legacy` and keep it
   private; make an empty private repository with the old name; run the script once to check and
   once with `--push`. A push to an empty repository is not a force push. Worked when the script
   reports the same branches, tags, commit counts and messages, `main` differs only in
   `apps/lunarschem-cli/src/serve/tests.rs`, and its scans find nothing.
3. **After the clean-up** (agent, then owner). One commit here moves `Cargo.lock` to the new commit
   ids of LunarWave and LunarLayout (their tags keep their names). Everyone clones fresh from the
   new repositories and never pushes from an old clone, which would bring the old history back.
   Open issues stay in the `_legacy` repository: move them with GitHub's Transfer issue.
4. **Public** (owner). Make all six public: LunarSchem, LunarWave, LunarLayout, the site, the docs
   and the examples. LunarWave and LunarLayout are git dependencies, so nobody else can build
   LunarSchem until they are public; the build then needs no `LUNARWAVE_READ_TOKEN`.
5. **Protect** (owner), right after each is public (the Free plan offers it only for public
   repositories): `main` and the `v*` tags against force pushes and deletion, with no required
   reviews.
6. **Secrets, Pages and domains** (owner). Add `LUNARSCHEM_UPDATE_KEY` (the update signing key,
   ADR 0036) to the new LunarSchem repository: secrets do not move with a rename, and the release
   job stops without it. Verify `lunareda.org` for the organisation first, then Pages with
   "Enforce HTTPS": `lunarschem` → `schem.lunareda.org` (CNAME to `lunareda.github.io`),
   `docs.lunareda.org` → `docs.lunareda.org`, `lunareda.org` → `lunareda.org` (apex A/AAAA). The
   two site repositories deploy on every push to `main`; the web app deploys with each release.
7. **Test releases** (agent prepares, owner tags and publishes). For each of `0.0.1`, `0.0.2`, ...:
   one commit sets `version` in `Cargo.toml` (the release job stops when the tag differs) and adds
   a `## [0.0.x]` section to `CHANGELOG.md` (the update notice shows it); the owner pushes the tag;
   the workflow makes a draft with every installer, `SHA256SUMS`, `latest.json`, its signature and
   the SKY130 pack. **Publish these as normal releases, not pre-releases:** the update check and
   the desktop SKY130 pack download both read `releases/latest`, which skips pre-releases. Nobody
   else is told about them yet.
8. **Check the test releases** (owner). On macOS (Apple silicon), Windows x64 and Linux x64: a fresh
   install of each installer kind, opened past the unsigned-app warning; the SKY130 pack
   downloads; then installed `0.0.1` offers `0.0.2` in Preferences > Updates and updates to it.
   The web app opens on its domain. `macos-x64`, `windows-arm64` and `linux-arm64` stay `opt_in`.
9. **`v0.1.0`** (agent prepares the version commit, owner tags and publishes), then a fresh install
   and an update from a `0.0.x` copy on each platform.
10. **Website and organisation page**, then the announcement (owner).

## Done

| # | Item | Where on `main` |
|---|---|---|
| 1 | Verilog and mixed-signal simulation, phases 0 to 7, HDL in the browser included | `98ad623` |
| 2 | Three LunarWave bugs (AC copy as CSV, run labels, bus bit order); LunarWave v0.3.1, now v0.6.3 | `26d424c`, `026b2dc` |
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
2. LunarSchem goes public only on the owner's word that the product is ready. Changed on
   27 December: the history is kept, cleaned, in new repositories under the same names, and the
   current repositories are renamed with `_legacy` and stay private (item H).
3. The assistant's provider kinds keep their names in the code, accepted on purpose. Docs and plans
   are still reworded.
4. LunarWave goes public on the same day as LunarSchem.

Settled on 15 December:

5. Version 0.1.0. Installers unsigned for now: macOS `.dmg`, Windows `.msi` and a portable zip,
   Linux AppImage, `.deb` and tar.gz. The web app on GitHub Pages. The brand icons from the website
   repository for LunarSchem and LunarWave ([ADR 0032](./adr/0032-release-builds-installers-and-icons.md)).
6. Keep `AGENTS.md` only; the second agent instruction file goes in the name cleanup.
7. The handbook under `docs/` is not updated; it is dropped before the public repository.
8. CI: `check` on pull requests into `main`, on `main` after each merge and by hand; `pdk-smoke` on
   pull requests into `main` and by hand; `pdk-full` nightly on `main` and by hand; `release` by hand with a choice of platforms, and on tags.
