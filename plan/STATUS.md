# Status & Session Context

> Single source of truth for session continuity. Every agent reads this at session start and
> updates it at the end of every finished task or phase. How the project got here before the
> public repository: [`HISTORY.md`](../HISTORY.md).

## Active Focus
- **M13 · Stability and engineering maturity (Jan–Mar 2027).** Aligned with the
  [LunarEDA 2027–2028 roadmap](https://github.com/lunareda/.github/blob/main/ROADMAP.md);
  detailed M13 execution tasks to be planned when work begins.
  The [launch checklist](./release-readiness.md) covers the earlier 0.1.0 release.

## Last Completed Slice
- **README & 2027–2028 roadmap alignment:** linked the README and [execution plan](./execution-plan.md)
  to the organization [roadmap](https://github.com/lunareda/.github/blob/main/ROADMAP.md).
  *Open test failure:* `cosim_validation::a_pll_locks_to_eight_times_its_reference_both_ways`
  (hand reference produced 0 divider edges from 40 to 60 µs; cause open).
- **Version 0.1.1 (2026-12-29):** the fixes from the first use of 0.1.0. LunarWave `v0.6.4` brings the zoomed lines and the X-Y panes.
  - The component picker lists the symbols of the project's folders (`platform_io/folder_symbols.rs` in the desktop app,
    `library/folder_symbols.rs` in the engine). They are read in a thread: 500 files took 0.6 to 5.9 s on a Windows PC. At most 500 are
    read. A renamed symbol keeps its old name in saved schematics.
  - The SPICE line of a source can be edited in its form. A typed or opened line is written as it stands.
  - LibreLane gets the Docker that LunarSchem found; layout runs of two projects have a work folder each; a new layout is saved in `layout/`.
  - *Checked:* the tests of the workspace, clippy, the desktop app on macOS; the picker on screen on Ubuntu.
    *Not checked:* the picker on screen on Windows, a browser.
  - *Open:* issue 13 (Make Symbol without a `designs/` folder saves in the main folder), Shift + wheel in the waveforms on Linux.
- **"Check GDSII connections" switch (2026-12-27):** on the Extraction and LVS pages, `check_connections` on the
  commands, `--no-connection-check` on the command line; on by default, off in the extraction a simulation makes.
  Pinned: LunarLayout `v0.5.4`, LunarWave `v0.6.4`. *Checked:* `cargo xtask verify` and the desktop app. *Not checked:*
  a browser for the switch, Linux, Windows.
- **A run that ends early keeps every point (2026-12-29), for 0.1.1:** Stop kept the preview, which has at most 16 MB of rows. After 2 ms of
  a fast pulse one point in seven was left, and its edges looked slanted.
  - `SimBackend::run_watched` takes `keep`. When it is set, a stopped run gives the whole result file as its last `LivePreview` before
    the file is deleted. The part shows at once and the rest takes its place under the same zoom (`deliver_stopped_results`), unless
    other results are on show by then. Only Stop asks for it, not a new run or closing the app.
  - A line above the plot says how far the run got (`stopped_note`) for as long as its results are on show.
  - *Checked:* clippy, the tests of the workspace, a stopped run with ngspice, the desktop app on macOS. *Not checked:* Windows, Linux.
    *Known:* a file laid over a stopped run takes the note away.
  - A run that reaches its time limit keeps its points the same way. It lost them all. It still counts as failed, and of several
    corners only the first one's part is kept.
  - The preview of a run with few signals and over a million points took 0.5 s on macOS and 5.5 s on Windows, one read for each row,
    and Stop waited for it. Rows that are close together are read in blocks of 1 MB (0.01 s on macOS), and Stop and the time limit
    end a preview under way. *Not checked:* the new time on Windows.
- **Version 0.1.0, the first announced version (2026-12-28):** the fixes from the Windows tests of 0.0.4, and a warning for a missing cell.
  - `NotingResolver` (`crates/engine/src/library/catalog.rs`) notes when one of xschem's parts answers for a name without a folder, such
    as `scope.sym`, and the netlist carries it as `ConnectivityDiagnostic::StandIn`. Nothing else changes: 358 example sheets have the
    netlists of 0.0.4, byte for byte.
  - *Known, for after 0.1.0:* a LunarSchem that starts clears an unpacked update that another window has ready (`cleanup` in
    `crates/update/src/apply/`); the command line does not name `.control` commands that are left out; two command blocks of an xschem
    design can overlap; the update card stands at 100 % while the download is checked.
- **Parts of xschem's `devices` library (2026-12-28), for 0.0.4:** the smoke check of 0.0.3 ended with the new error about a missing part, for
  `simulator_commands.sym`. LunarSchem lacked 82 of xschem's 119 parts, which stayed hidden where xschem is installed, because
  its files are found then.
  - `crates/engine/src/library/xschem_parts.rs` has 27 parts with their netlist line and 29 that add nothing to a SPICE netlist. They
    are not in the parts browser. The other 26 keep the error. Two pins of one name join their nets in xschem (`short`, `conn_10x2`), which
    the netlister does not do, so those are among the 26. A part is added only when its line is compared with xschem's.
  - `SpiceOptions::simulator` leaves out the commands of a symbol whose template has a `simulator` when it is another one.
  - `builtin_answers`: a cell of the user's that is missing, such as `mylib/connect.sym`, does not turn into xschem's `connect`.
  - *Checked:* each part against xschem's own netlist; the PDKs' examples with xschem hidden (101 of 263 ended with the error, now 3), of
    the 86 with such parts 79 have xschem's netlist; `tb_icell` gives the numbers of xschem with ngspice; a `.control` block that
    writes outside of the run's folder does not. The parts were looked at in a rendered sheet. *Not checked:* the desktop app, Windows.
- **Several Verilog and VHDL blocks in one circuit (2026-12-28), for 0.0.3** (ADR 0024, last point):
  - `separate_cosim_blocks` (`crates/netlist/src/spice_out/cosim_copies.rs`) writes a model line with its own number for every block, and
    a subcircuit with blocks once per call. The exported netlist has it too. `CosimLibrary::for_use` copies the library for each use
    after the first; a copy that fails ends the run. On Linux `with_own_names` keeps the names of each library to itself.
  - With several blocks Verilator builds the Verilog ones and the log says why. Icarus set in the project, Icarus alone on the computer,
    two VHDL blocks or a vector of blocks (`U1[1:0]`) stop with the reason before ngspice starts. One VHDL block runs beside Verilog.
  - *Checked:* both outputs against the logic at every point of the run, on macOS and in a Linux container (ngspice 47, Verilator 5, GHDL 6 and
    7), and on screen in the macOS app. On Windows the same circuits are right too, also from the cache and beside the open
    app on the same cache. *Not checked:* VHDL blocks on Windows.
- **After 0.0.2 (2026-12-28), two faults left from the Linux tests of 0.0.1:**
  - Where Linux has neither a portal with file dialogs nor `zenity`, `rfd` answers as if the user had cancelled. The desktop app now looks
    first and asks for the path in its own window (`platform_io/file_dialog.rs`, `shell/path_question.rs`), and asks there too whether to
    replace a file when `zenity` is missing, which the portal cannot ask.
  - `ureq` trusted only the web's public certificates. `crates/https` adds the system's for every request of the apps.
- **What the published 0.0.1 showed on Windows (2026-12-28), after 0.0.2:**
  - `lunarschem-cli` did not look for the pack that the app downloads. `downloaded_pdk_packs` hands it over last, so that a `PDK_ROOT` and
    the user's libraries win, as in the app. Only the web bridge knew it.
  - A part without its symbol was left out of the deck with at most a warning, and the run ended with exit code 0. `parts_left_out`
    makes it an error: in `sim.run` and `sim.corners.run` before the simulator starts, on the command line after the results are
    written. The sheet of a subcircuit that is missing stays a warning, because a model file can define the subcircuit.
  - SKY130 keeps its models behind a part of its own (`corner.sym`). `Session::missing_corner_part` finds it for a deck that uses
    SKY130's parts and loads no library. GF180 and IHP have no such part, so there the message stays as ngspice words it.
- **Reported while 0.0.2 was built (2026-12-28):**
  - On a phone the Signals sheet did not scroll: each name sensed drags, and egui gives a drag to the widget under it before the list
    around it. `InputMode::drags_items` decides it now for this list and the file tree: not by touch, and not on a phone-sized window.
    The tables of Cursors, Measure, Stats and Notes come from LunarWave and are as wide as their text, so the sheet scrolls them.
    LunarWave's own signal list has the same row; it needs the change only when LunarWave itself runs on a touch screen.
  - `usual_install_dirs` knows the folders of the Windows guide (`guide_dirs`), last, and Windows finds `.cmd` files too.
  - "Did not report a version" names the exit code, what Windows means by it and what the program printed. *Not known yet:* why the
    Verilator in one `C:\Tools\verilator` gives none.
- **What the tests of the 0.0.1 installers found (2026-12-28), for 0.0.2:**
  - A name typed without its ending in a Save dialog gets it: the one of the suggested name, else the first of its kind
    (`platform_io/save_name.rs`). The dialogs of Linux hand a name back as it was typed, so `amp` was saved without `.lsch`, and
    the lists that look for one passed it by. When a file with the whole name is there, the app asks before it replaces it.
  - A check for updates that fails says that it could not check. It said that the update did not finish.
  - A tool given by a path from the current folder, as in `--tool ngspice=build/ngspice`, is found. ngspice starts in the design's
    folder, where that path led nowhere.
  - The ngspice in the macOS app asked for macOS 15, that of the build machine, though the app promises macOS 11.
    `scripts/build-ngspice-native.sh` now builds it and its code models for the `minimum-system-version` of the installer settings, and
    the release build checks every program in the app for it. *Not proven yet:* it needs a macOS release build.
  - `lunarschem-desktop.exe` held no icon, so the desktop shortcut showed a blank one. `build.rs` puts the icon and the version details in
    (`assets/icon.ico`, drawn by `cargo xtask icons`). *Not proven yet:* tried with the MinGW tools, not with those of the release build.
  - No installer or archive carried `ATTRIBUTION.md`, which `NOTICE` asks every copy to keep. All do now, and the web app's archive has all
    three files. The installers have `README.md` as well.
  - On Home > Libraries the buttons lay over the summary in a window 1050 points wide. They go under it when the row is too narrow.
  - Verilog and VHDL blocks run inside an analog simulation when ngspice, the compile cache or the script's own sources lie in a folder
    with a space in its name, as after the Windows installer (`C:\Program Files\LunarSchem`). ngspice drops the quotes of a `.model` line,
    puts it into lower case and splits it at spaces, so the block's files are copied into the run's folder under short names
    (`crates/files/src/plain_names.rs`), and the sources of `vlnggen` and `ghnggen` into the build's folder. Icarus blocks also name
    `ivlng.vpi`, which ngspice looks for in the folder it was built in. On Windows the copy of
    `ivlng.dll` keeps its name, by which `ivlng.vpi` loads it: 0.0.2 renamed it, and Icarus blocks did not run.
    *Known:* while the blocks are copied, a data file (`filesource`) named by a path relative to the project is not found, and the run says
    so; an `.include` is. Before, such a run did not start at all.
  - A run no longer writes `trtol = 7` into a workspace that sets another value: the field of the setup panel still showed the value from
    before the workspace was opened. In the buck converter example that brought the wrong solutions back.
  - A pin of a subcircuit that is wired to ground, to a supply or to another pin inside it is joined to it in the simulation too, by a
    resistor of 1 mOhm (`join_names` in `spice_out/spice.rs`). The cell used one of the names for the whole net, so the others hung in the
    air outside, and the results could look right: the op-amp example passed its test with its bias input grounded. The pin's name also
    became global. `sim`, `test` and the app now warn of such a net; only `netlist` and `erc --hierarchy` did. LVS gets no resistor.
  - Agents see the pins of a PDK's parts in `doc.instances`, and can wire to them, right after `open_file`; before, only once
    something else had read the symbols.
  - Saving a design that nobody changed leaves its file as it is (`text_to_write` in `crates/format`). A file from a script has its lines in
    another order, and all of them moved. *Known:* the first real change still sorts them. A symbol's first line starts on its own line.
  - `lock` gives a tool that is slow to start 30 seconds, not 3, and says when it got no version. Yosys was left out after a cold start.
  - Layout Checks says above a DRC, LVS or extraction result that the layout was changed after the check. Undoing the change takes it away.
  - LVS with KLayout compares the names of the pins, with LunarLayout `v0.5.4`: the PDKs' decks let two swapped pins or a missing label pass.
    Filler cells, and capacitors whose size is right, are no differences any more. Tried with 20 layouts and 32 standard cells against Netgen.
  - Stop keeps the part of a waveform that was computed, marked **Stopped**. It cleared the plot.
  - A Verilog block that does not build shows the mistake in its source, not the command that built it.
  - The entries of the side menus on Home and in Preferences have names for screen readers.
  - A Verilog block in a schematic builds with the Verilator that the app found. ngspice's `vlnggen` calls it by its bare name, and an app
    opened from the Finder has a `PATH` without Homebrew's folder. Its folder now goes in front (`ToolAlias` in `crates/hdl`), as it did on
    Windows. Icarus's `libvvp` is found beside the `iverilog` in use, and when a build fails and another simulator takes over, the
    run says why. Tried with Verilator and with an Icarus 13 built with the library.
  - F5 or **Run** on a Verilog testbench opens the Digital panel and shows a reason when it cannot run; it did nothing visible.
  - A run says when a part that it uses is open in another tab with unsaved changes: ngspice gets the part as it was last saved.
  - A test of another project that is still open in a tab is not run with this project's sources, which failed with a wrong reason.
  - A sheet keeps its name when the changes before **Save As** are undone; it went back to `Untitled`.
  - The first undo in the Verilog editor takes back a change, not the last move of the cursor.
  - An agent working in the open app gets the Verilog sources of the project in `hdl.sources`, `hdl.lint` and `hdl.sim` without naming them.
  - The reason of a failed simulation comes first in its message, then where ngspice stopped.
  - **New File** and **Move** let one choose the folder from a list, and the example of a path on Windows is one of Windows.
  - The macOS icon has the dark tile in every appearance (issue 37). In Dark Mode the light one was darkened until the mark could
    hardly be seen. The icon that switched never was in a release: it needs a newer Xcode than the build machine has. Its code is gone.
    *Not proven yet:* the real Dock, with the 0.0.2 build.
  - **Web app, Save in a browser that lets no page write a file** keeps the design in the browser's storage with all its sheets, instead of a download each time;
    **Download a Copy** is its own command (ADR 0008, section 5). Tested with the storage in memory. *Not tried:* a real browser.
  - **Web app, shortcuts:** the browser no longer acts on the app's shortcuts, menus show the keys that work there, and Run is also
    Ctrl/Cmd+Enter (ADR 0008, section 6). The old listener never got a key. *Not tried:* a real browser.
  - **Web app, icon:** the browser on an iPad showed a grey letter in the tab. The files, their types and links are right in the 0.0.1 build, so the cause is
    not known. The page now has a `favicon.ico` and a 32 pixel PNG beside the SVG, under new names. *Not proven:* that browser.
  - The macOS release build can run on a Mac of ours, named by the repository variable `MACOS_RUNNER` (ADR 0032). *Checked:* the choice
    of machines, for every kind of run. *Not tried:* a build on such a Mac.
  - *Known, not changed:* going up out of a subcircuit and down again empties its undo.
- **The web build works again (2026-12-27):** with the move to LunarWave `v0.6.3`, two lines of `Cargo.lock` changed as well: `ahash` and
  `tempfile` took `getrandom 0.3.4`, which does not compile for the browser without extra settings. They use `getrandom 0.4.3` as before.
  A later `cargo update` must keep that; `cargo check --target wasm32-unknown-unknown -p lunarschem-web` shows at once when it does not.
- **What the end-to-end test on Linux found (2026-12-27):** a new user's way through the desktop app, from an empty workspace to the
  simulation with the layout's wires, on `main` `64c6747`.
  - A built-in example in **Recent** is no longer marked "File not found" after a restart: it has no file to miss.
  - **Edit Component** takes the keyboard each time it opens. From the second double-click on, the release of the click took the
    focus away again.
  - A click picks the smallest part under the pointer, so a net label that lies over a block's box can be selected and edited.
  - Undo and Redo with nothing left do nothing, as elsewhere; they showed an error that stayed.
  - Keys that reach the Verilog editor in the same frame are handled in their order. On a slow computer, Enter or Tab right
    after a word landed before it.
  - From the same test on macOS: a simulation that ngspice breaks off is no success any more. `sim` and `test` end with an error
    and its reason, `sim.run` and `sim.corners.run` have it as an error in `diagnostics`, and the app shows the part that ran and
    says **Failed**. A run without a single result is an error, not a plot of ngspice's constants.
  - Also from macOS: a workspace that is closed and opened again reads its Verilog and VHDL files again. Closing lets go of the
    sources without a tab, but they still counted as read, so its testbench failed on an unknown module.
  - A refresh of the files panel keeps the sources that its list does not reach (more than ten folders deep, or past 4,000 files); it
    took them for deleted. A folder with only other files in it says "no design files" instead of "empty".
  - LVS against an empty sheet asks for the schematic, and `check` takes a folder with the program inside as a tool path.
  - An extraction with wire resistance in which Magic loses connections (a cell whose ground is no pin, such as the
    `two-stage-opamp` example's `bias`) says so. Its netlist could not simulate.
  - `cargo clippy -D warnings` passes on Linux and Windows again: the dark macOS icon's code is only used on macOS.
  - From the same test on Windows: every installer now carries `LICENSE` and `NOTICE`, as the portable archives do. The packager settings
    list them, and the release workflow adds ngspice and the web app to that list.
  - From the full Windows test: saving `rtl/pwm.v` of one project no longer closes the tab of another project's `rtl/pwm.v` with its
    unsaved edits, and a run no longer takes the other project's file where `[digital]` names the sources; a source opened by hand is
    not listed a second time on Windows, where it was named with other slashes, so a run uses its edited text; `save_file` without a
    path writes a changed layout too and names what is still unsaved; a value typed in the Inspector is kept when another part is
    clicked; a tool path entered while tools are being looked for is looked at afterwards; a new symbol is saved from the open project's
    folder; an LVS result stays with a layout that is saved under a new name.
  - From the retest on Windows: a running simulation shows its live waveforms there. The start-up file of ngspice's Windows package asks
    for text results, which the preview does not read (and which are larger), so every deck now asks for the binary form itself; a
    control block that sets `filetype` still decides for its own files. The final results were right before, too. The test of Stop runs
    a circuit that an ordinary PC has the memory for. The Digital panel no longer shows the last run of the project that was open before.
  - *Known, not changed:* after a run, a double-click on a part does nothing until **Esc** ends the probing.
  - Last run before the freeze (2026-12-28, Linux, `de7d4a5` with LunarWave 0.6.3 and LunarLayout 0.5.3): 1,495 tests pass and 1 is skipped,
    clippy and the repository checks pass, the web app builds, every command of the example readmes runs except `hdl layout`
    (LibreLane), and the MCP server draws, checks and simulates an inverter. After the live
    waveform fix, 1,497 pass, the web app builds, and the simulation tests also pass as a Windows build with ngspice's Windows package.
  - *Known, not changed:* where a project names no `[digital]` sources, the open source tabs of another project take part in its runs.
  - *Known:* in the examples' buck converter a switching edge can throw ngspice onto a wrong solution without a message. SKY130's poly
    resistor model (`res_xhigh_po`) loses resistance with the voltage and turns negative near 760 V at the length used, so an impossible
    solution exists there; the dead-time node ran to 30 kV and the converter stopped. ngspice 47's own Windows build did it in 5 of 14
    steady-state runs, the Linux build in one long start-up with Gear. `trtol = 1` avoided it in every run on both, so the example uses it.
    After the release: warn when a node of a run goes far beyond the supplies.
  - *Known, not changed:* Shift and the mouse wheel do not zoom LunarWave's Y axis, because the wheel then arrives as a sideways
    scroll (over the axis it works; the fix is on LunarWave's `fix/end-to-end-linux`). A label on a metal's drawing layer is not a
    pin for LVS, and the message could name the pin layer. Without a desktop portal or `zenity` the file dialogs do not open
    (the install page says so; since 2026-12-28 the app asks for the path itself).
- **Workspace lifecycle, toolpaths, empty starter folders, recent workspaces, and LunarWave v0.6.3 (2026-12-27):**
  - **Workspace session TOML serialization:** prevented `null` values (`active: None`) from being written into `lunarschem.local.toml` when closing a workspace with no active workspace tab (`SessionState` skip-serializing + array null pruning).
  - **Digital source pruning & `default_testbench` fallback:** deleting or closing digital files now removes them from `ui.digital.files`, closes clean tabs, and refreshes HDL modules/test results; stale `[digital] default_testbench` falls back to a sole remaining testbench or explains the config setting clearly.
  - **Toolpath overrides (`~`, `$VAR`, bin directories):** `ToolPaths::resolve_with` now expands `~` and environment variables and resolves program binaries inside directory overrides (e.g. `~/.local/opt/verible/bin`).
  - **Empty workflow starter folders:** replaced the pre-generated starter counter with empty starter folders (`designs/`, `tb/`, `layout/` for Analog; `rtl/`, `tb/`, `layout/` for Digital; all four for Mixed) and updated CLI/UI captions.
  - **Recent Workspaces actions:** added column-aligned remove (`×`) buttons and a right-click context menu (Open, Open in New Window, Reveal in File Manager, Open in Terminal, Copy Path, Remove from Recent) in both the Explorer and Home views.
  - **LunarWave `v0.6.3`:** bumped `lunarwave*` dependencies to `v0.6.3` (live-results starting signal selection + vertical zoom/pan on digital logic lanes).
  - *Checked on macOS:* `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, workspace tests, `cargo xtask layers`, `brand-check`, `ui-components`, `third-party`, and live desktop QA. *Not checked:* Linux, Windows, web build.
- **What the test for agents on macOS found (2026-12-27):**
  - `mcp --connect` finds the app again after a restart. While the app is closed the tools say so. A command that may have reached the
    app is never sent twice.
  - An edit of a connected agent shows in the top bar ("1 edit to approve") with **Show AI features** off too, and its panel then has
    only the edits. Before, nothing showed it on a fresh install. No key is read and no other AI control comes with it.
  - The skill sent LVS to the cell's own schematic only. A cell whose supply gets its name in the testbench (`ring_osc`,
    `ring_divider`) mismatches from there and matches from the testbench; the skill says so now. The check itself was right.
  - The skill explains joints of wires, `hdl.layout.report` and runs without an `exit_code`, and lost advice that later fixes made
    wrong. Three refusals say what an agent can do. All of this is in the MCP layer; no command changed.
  - *Checked on Linux:* on screen as a fresh install with an agent held to the assistant's limits: the edit shows, is approved, and
    the agent goes on after the app was stopped hard and opened again. *Not checked:* macOS and Windows.
- **Links to the documentation (2026-12-27):**
  - Four are always there: Preferences > Tools and > AI, Home > Libraries, and Documentation in Home > About (also in the command
    search). Four more show only beside a message that a tool, a PDK or the bridge is missing: layout checks, the Digital
    panel and the source editor, a failed simulation, and the web app's Local Bridge.
  - `app/docs.rs` is the only list of the pages. `assets/docs-pages.txt` repeats it for the docs site, whose check keeps a copy
    (`scripts/lunarschem-pages.txt`). A new page goes into both; there, old lines stay, for versions already installed.
  - The address is one setting, at the end of Preferences > Tools. It is the user's own: no workspace file or agent sets it.
  - *Checked on Linux:* each link in the desktop app, opened against a local copy of the docs, and the narrow window. The web
    app builds and its links are tested without a browser. *Not checked:* the web app in a browser, macOS and Windows.
  - The Windows page of the docs has no steps for Verible and cocotb, so there the link opens the page itself.
- **Close values at the cursors (2026-12-27):** the cursor line above a plot and the Stats tab give two values as many figures as
  tell them apart, as LunarWave does (`1.799518V` and `1.799382V`, both were `1.8V`). The Stats tab is LunarWave's own now, so it
  leaves out hidden traces. *Checked:* the buck converter example in the desktop app on Linux.
- **AC results of a control block with ngspice 42 (2026-12-27):** a testbench whose own block runs an AC analysis gave no results
  when the circuit has a capacitor, whose current is empty there. *Checked:* with ngspice 42 and 47.
- **Run on a testbench with a control block (2026-12-27):** Run asked for an analysis although the block has one. It runs it now, and
  the app names it. *Checked:* an op and AC run of the two stage amplifier in the desktop app on Linux.
- **Verilog blocks in the served web app (2026-12-27):** a run failed until every source of its blocks was opened by hand. The page
  asks the computer for them now, runs, and opens a block's source on a double-click. *Checked:* with the tests of the page's host.
  *Not checked:* in a browser.
- **Four faults from the MCP test (2026-12-27):**
  - Verilog blocks run by Verilator lost bits of a bus: with ngspice up to 43 a 0 cleared the others, and with every version
    bit 32 and up were wrong and an `inout` kept no 1. LunarSchem now compiles a mended copy of ngspice's two files.
    *Checked:* the PWM example with ngspice 42 and 47 (a pulse of 100 ns; it was 20 ns with 42), and a 36 bit bus with 47.
  - The symbol of a cell called like a built-in or PDK part (`nand2`) takes nothing from that part any more. Its ideal gate
    was simulated in place of the circuit.
  - A step of `layout.batch` gets the netlist of the open schematic, and a pin can be a range (`U1:d[3:0]`).
  - *Not checked:* Verilator blocks on Windows and macOS.
- **MCP server for outside agents: 20 tools, files, and a skill (2026-12-27):**
  - `tools/list` gives 20 tools instead of 245 ([ADR 0048](./adr/0048-few-mcp-tools-and-skill-files.md)); `find_commands` and
    `run_command` reach the rest. Only `crates/mcp` and the command line's `mcp` changed, no command.
  - The server opens and saves files, answers batches and newer protocol versions, and tells of a symbol that is not found, a setting
    that does not exist and work that is not saved. `hier.descend` works without the app.
  - `skills/lunarschem/`: how an agent works with LunarSchem.
  - *Checked on Linux:* 244 of the 245 commands through the new tools, 12,430 calls with wrong input, the official client library, and
    the limits and the review in the open app. An inverter and a five-transistor amplifier drawn through the server from schematic to a
    matching LVS and a run with the layout's wires. Then, following the skill, a NAND gate the whole way with a clean DRC, driven by a
    tested Verilog block in one simulation.
  - *Not checked:* `hdl.layout.run` through the server (LibreLane was not there), macOS and Windows, and the skill in each agent.
  - *Found, not fixed here:* with ngspice 43 or older, a Verilator block reads a bus wrong without a message (its shim clears the
    other bits; ngspice 44 fixed it). A cell named like a built-in part (`nand2`) gets that part's properties when its symbol is
    made, and is simulated as that part. `layout.devices.place` fails as a step of `layout.batch`. A bus pin cannot be given by
    name (`U1:d[3:0]`), only by number.
- **Every command line option tested, and the faults that came out (2026-12-27):**
  - The workspace's PDK now goes before `$PDK`, as ADR 0026 says, in simulation, DRC, LVS and extraction, and a corner given
    with a temperature keeps its models. Before, such a run used the wrong models without a word.
  - `--measure` and `--op-summary` print text; `hdl sim --dump-out` keeps the waveform; `hdl` and `lib` use the workspace;
    `<command> --help` and `--version` exist; `watch` sees every design file; `config set` refuses unknown settings.
  - From the examples: an ngspice started through a link finds its code models, centred symbol text (`hcenter`, `vcenter`) is
    centred, the box for a new file's name keeps the keyboard after a double-click, and a field under the pointer no longer
    looks focused.
  - Found by using the app: a testbench without signals gave an import error there; it now says so in the Digital panel,
    which opens for every run that leaves no waveform. The LVS list names a part as the sheet does (`V1 (vsrc:1)`).
  - *Checked on Linux:* 146 runs of the commands, the tests, each of these faults on screen against `main`, and an ordinary
    session: edit, save, simulate, waves, descend, DRC, LVS. LibreLane was run once on macOS (`hdl layout`, the PWM example).
    The web app builds and its tests pass. *Not checked:* Windows, macOS otherwise, the web app in a browser.
  - LunarWave 0.6.1 and LunarLayout 0.5.2 bring axis labels and values that can be told apart on a narrow range, whole names
    of digital lanes, and labels that read on dark layers.
- **Checks compared with the tools run directly (2026-12-27, in progress):** `cells.py` now checks GDS-only cells
  from GDSII, runs the PDKs' KLayout DRC too (GF180 through `klayout-docker.sh`) and runs in batches; `direct.py`
  runs Magic, KLayout and Netgen without LunarSchem and lists disagreements. This found five faults, fixed in
  LunarLayout v0.5.1, which LunarSchem now pins. A check that is interrupted or terminated still leaves its
  tool running. *Still to run:* most libraries; the docs page is to be rewritten from them.
- **Final runs on `perf/release-batch` (2026-12-27):**
  - `cargo xtask verify`: all code checks and netlist/simulation parity (156 of 156 as recorded or better) pass; 31 of
    32 PDK checks. The one failure is GF180 DRC with the PDK's KLayout deck: this Mac's KLayout has Ruby 2.6 and the
    deck needs Ruby 3. The app reports the run as not finished. A KLayout with Ruby 3 was not tried.
  - `cells.py` over every PDK cell (`target/pdk-checks/cells-release*`): the same verdicts as the 2026-12-26 run,
    except that GDS-only cells are now named as such and one LVS reached the time limit.
  - The docs page `reference/pdk-compatibility` is written (docs repository, branch `perf/release-batch`).
  - GF180 OCD SRAM mismatches: in the one decoder cell traced, `vdd` and `vss` are each two pieces that only the
    parent joins; the bit cell arrays differ only in unlabelled supply pins. LunarLayout branch `perf/release-batch`
    adds an LVS note that names such pins; LunarSchem gets it with a new LunarLayout tag.
  - On screen (desktop, macOS): the corner sweep and the GDS-only DRC message. The layout tab's banner writes
    `$PDKPATH` where the Layout Checks panel writes the folder.
- **Live waveforms for sweeps (2026-12-27):** the first run of a corner sweep or a layout comparison is drawn as it
  runs; the others are laid over it as they finish. *Not covered:* the browser (ngspice-wasm answers only at the end).
  *Checked:* on screen on macOS, after fixing that only the first corner stayed ticked.
- **Only the used device definitions in the browser (2026-12-27):** the in-browser ngspice gets the included files
  written into the deck, as the native run does. *Checked:* SKY130 pack in the built web app, one circuit, same result
  bytes. *Not checked:* GF180 and IHP libraries imported in a browser, a phone.
- **Corners and testbenches side by side (2026-12-27):** the Corners panel (desktop) sends several runs at once and
  loads them in corner order; testbenches and their corners share one pool of run places. Times:
  [`performance-results.md`](./performance-results.md). *Not checked:* Linux, Windows; the web app runs one at a time.
- **Dialog focus, Keyboard Shortcuts overlay & header icon, and axis popup title (2026-12-26):**
  - **Edit Component primary focus & reopen autofocus:** shared `PRIMARY_FOCUS_KEYS` (`value`, `lab`, `model`, `func`, case-insensitive) between the Inspector and the Edit Component dialog so pins/labels focus `lab` instead of `name`, and replaced sticky `egui` temp storage with `needs_focus` on `ComponentDialogState` so reopening the same instance autofocuses cleanly.
  - **Keyboard Shortcuts overlay & header icon:** passed full `below_top_bar` bounds to `show_shortcuts_overlay` in both normal and covered workspace layouts so the overlay stays centered even when LunarWave or other side panels are docked open; added a top-right `Keyboard` header button (`top.shortcuts`, toggling the overlay in Workspace and opening `Home → Keyboard Shortcuts` on Home) and ensured Preferences and Shortcuts close each other.
  - **Waveform axis/expression popup header:** styled `egui::Window::new` in `waveform/dialog.rs` with `panel_title` (`1.12×` UI base, SemiBold) instead of the oversized default `Heading` style.
  - *Checked:* `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `lunarschem-ui-egui` tests (including `component_dialog_focuses_lab_and_refocuses_on_reopen` and `top_shortcuts_button_opens_centred_overlay_even_with_docked_waveforms`), `cargo xtask layers`, `brand-check`, `ui-components`, and live desktop verification on macOS.
  - *Not checked:* Linux, Windows, and web builds.
- **`lunarschem-cli serve` (2026-12-26, [ADR 0047](./adr/0047-serving-the-web-app.md)):** the web app with a folder, the
  libraries, the PDKs and the tools of the computer that runs it, at an address and port the user picks. The server is
  `apps/lunarschem-cli/src/serve/`, the page's side `apps/lunarschem-web/src/served/`; file work shared with the desktop
  app moved to `crates/script/src/folder.rs`. The release builds the web app first and puts it in the installers and
  archives. The `.msi` puts the command line on the `Path` (`windows/path.wxs`); on macOS and in the Linux archive a button
  in Preferences > Tools links it. `TRADEMARK.md` is tighter, the licence is unchanged.
  - *Checked on macOS:* opening, saving, a file changed outside, Save As, rename, delete, search, reload, a wrong key, other
    origins, the network address, ngspice, phone size; the web app on its own; the desktop app on screen.
  - *Not checked:* the release workflow, the installers and the `Path` entry of the `.msi`; Linux and Windows; the link button
    with a password; a real phone or VPN; digital runs and OpenVAF through `serve`.
  - *First try on a real phone:* dragging a file won over scrolling the Workspace panel; with fingers, the list now scrolls and
    files are moved from the long-press menu.
  - The phone's tool dock has a **Files** button; held sideways it takes the place of Undo, which the top bar has.
  - *Download (2026-12-26):* the web app is built with the Cargo profile `web` (small code, full speed for the crates that
    draw and read layouts), 22.4 to 18.2 MB unpacked and 8.5 to 7.2 MB with gzip; `serve` sends it with Brotli, 5.7 MB.
    Old and new build side by side: the same netlists, simulations and pictures for all 17 examples and two layouts, and
    the same time per frame; a 14.7 MB layout takes about 40 ms longer to show first. The loading text counts percent.
  - *Not there yet:* Python scripts, making a layout from Verilog, terminal assistants, new workspaces from the browser.
- **Web workspaces show Verilog, layouts and waveforms (2026-12-26):** the browser's folder picker had its own list
  of file endings, so a digital project opened empty. The picker now asks `workspace_file_use`
  (`apps/lunarschem-web/src/files/workspace_web.rs`). Layouts and waveforms are only listed and are read when opened,
  as is any file over the 2 MB import limit. Reading a layout again in the browser no longer drops unsaved changes.
  - *Checked:* the web app with both kinds of folder picker, all tests on macOS.
  - `.mag`, `.def` and `.lef` open in the browser too: `layout.load` takes `files` beside `data_base64`, and the web
    app finds the cells a layout places in all opened folders (`files/folder_layouts.rs`), since it has no PDK.
    **Add Folder...** with a PDK's cell library shows the cells; without it they are warnings, as on the desktop.
  - *Not checked:* Linux and Windows; a phone; a check over the bridge of a layout drawn in Magic.
- **The Lunar names (2026-12-26):** the family is LunarEDA, with LunarSchem, LunarLayout and LunarWave
  ([ADR 0046](./adr/0046-lunareda.md)). New native files end in `.lsch` and `.lsym`; files, workspaces and settings with the older
  names still open. The app draws the new full-moon marks. Needs LunarWave `v0.6.0` and LunarLayout `v0.5.0`.
  - *Before the release:* the two repository secrets need their new names.
- **Layout canvas navigation & Layout Checks tool sync (2026-12-26, LunarLayout 0.4.7):** wired
  Preferences Canvas Navigation presets (Classic CAD, Pan-First Trackpad, Pan-First Mouse) and
  `scroll_zooms` into `LayoutView` via LunarLayout `v0.4.7`. Synced Layout Checks tool availability
  from `HostEnvironmentStatus.tools` in `set_environment_status` and removed the premature startup
  probe before `init_search_dirs()`, eliminating false "Not found" warnings for Magic and KLayout.
  - *Checked:* `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test` (including
    `environment_status_syncs_layout_checks_missing_tools`), `cargo xtask layers`, `brand-check`,
    `ui-components`, `third-party`, and manual verification in the desktop app on macOS.
  - *Not checked:* Linux, Windows, and web builds with `v0.4.7`.
- **Checks over every PDK cell (2026-12-26):** LVS takes the netlist circuit named after the
  layout file when no cell is given. LunarLayout 0.4.6 has matching fixes (GDS-only `.mag` cells,
  cells named with a digit, LVS of cells without devices). LVS ran on 2,062 cells: 1,209 match; the GF180 OCD
  SRAM control blocks are not yet explained.
- **Testbenches run as written (2026-12-26):** a native run keeps the `.control` blocks, shows every plot they
  write (writes are added where a block has none) and leaves the testbench's own files in `simulations/`.
  Commands outside the run list are still left out with a warning. `shell rm` of files by plain name is
  skipped; `+` lines join their command; `pre_set auto_bridge_*` is allowed; PDK `.osdi` files built for
  another system are compiled from the PDK's sources into the cache; `m=1` is also left off instances of
  subcircuits with a `.param` of their own. LunarWave 0.5.2 raises the result limits (4 GiB, 65,536 plots).
  145 of 156 PDK testbenches run, and all 47 example benches. `cargo xtask verify` checks all of it against
  `scripts/pdk-checks/parity-baseline.json`.
- **The 11 that do not run**, each the same in xschem + ngspice: xschem stimulus files are not translated
  (tb_bandgap_opamp, test_carry_lookahead; issue #38); test_comparator is a 100-run Monte Carlo transient that
  takes hours; tb_diff_amp needs the model in its own text to be compiled by the user (issue #39); `top` is a sheet of all the testbenches; lvnand is a cell that needs its parent's
  parameters; test_vpp_cap's symbol gives 3 nodes to a 4 pin model; IHP dc_res_temp, inv_mc_tb and mc_res_op
  ask for a `res_typ_stat` section the PDK lacks; IHP_testcases does not include the HV transistor models.
- **PDK testbenches that failed (2026-12-26):** when `write` saves nothing because a saved current has no values,
  the run is repeated with `remzerovec` (runs that worked are untouched); a missing `<name>.save` include is
  written from the circuit's transistors, as the IHP launcher does; `m=1` is left off instances of
  voltage-dependent capacitors, which ngspice 47 garbles (GF180 capacitor testbenches).
- **Trimmed against full libraries, device by device (2026-12-26):** 276 devices of the three PDKs and 51 sky130
  corners. Non-random sky130 corners are bit-identical; mismatch and Monte Carlo corners are bit-identical with
  `.option seed`. 34 GF180 and IHP devices differ within the solver's tolerance (at most 0.15 mV, 0.15 uA) because
  ngspice builds the circuit in another order; with tight tolerances they are identical. 103 devices do not
  simulate from a bare probe deck, with either library.
- **Waveforms while a run is going (2026-12-26, desktop):** the waveform window opens during a single run and draws
  what ngspice has computed, with a Stop button; the session keeps only finished results. A deck with `.meas` writes
  its file at the end, so a second ngspice (four or more cores, no random functions) feeds the preview. Pausing
  ngspice to write snapshots was tried and rejected: it evaluates `.meas` at the first pause.
  - *Checked:* tests, and the buck load step in the desktop app with a local agent.
  - *Not covered:* corner sweeps, runs with layouts, digital blocks, the browser.
- **Only the device definitions a circuit uses (2026-12-26):** the native ngspice run writes the
  included files into one deck without the unused `.subckt` and `.model` definitions (`lunarschem_sim::trim`), for
  any PDK; it falls back to the full files when an include cannot be resolved, and `LUNARSCHEM_FULL_MODELS=1` turns
  it off. 47 sky130 example testbenches: 579 s to 151 s in all (with the side-by-side runs), results identical.
  GF180 (50 runs) and IHP (16 runs) testbenches shipped with the PDKs: identical.
  - *Measured, not built:* ngspice with OpenMP is 35% slower on the examples at 8 threads and 18% faster on a 4,000
    transistor circuit; `-O3`, LTO and profile-guided builds gain 0 to 10%.
  - *Not covered:* the browser simulator; IHP transistor testbenches (this Mac's OSDI files are Linux binaries).
- **Runs side by side (2026-12-25):** corners in the CLI and engine, and `lunarschem-cli test`, run
  up to 8 ngspice processes at once (`lunarschem_sim::run_each`). Measured on the examples with sky130: six corners
  55.1 s to 11.2 s, a workspace's two testbenches 19.1 s to 10.3 s, results identical.
  - *Not yet:* corners started from the app's Corners panel still run one at a time (the host runs one at a time).
- **Live check of the first-round fixes (2026-12-25), LunarWave 0.5.1 and LunarLayout 0.4.5:** the waveform and layout
  fixes of issue 36 are in the app with these tags. Fixed on the way: `U` now says which rubberband mode is set, the
  context menu label fits on one line, and (in LunarLayout) drawing by clicks picks a layer as dragging does.
  - *Checked:* all tests and the web build on macOS, the desktop app with a local agent, and the web app at laptop and
    phone sizes.
  - *Not checked:* the adaptive Light/Dark icon (needs a build made with Xcode), trackpad gestures, DRC marker stepping
    across cells, and Linux and Windows with the new tags.
- **Linux from scratch (2026-12-25):** the inverter, analog, digital and mixed tutorials pass from an empty folder in
  the desktop app on Ubuntu 26.04, with LibreLane 3.1.1 in its container. Bugs found on the way, each with a test:
  - An unsaved sheet kept the workspace it was made in when another was opened, so the top bar named the wrong one and a finished
    layout run showed no result (`sync_workspace_tab` in `app/workspace_ui.rs`).
  - Show in Layout looked only at the module chosen in the panel, and said there was no layout after a restart
    (`try_name_in_layout` in `digital/links.rs`).
  - A part placed after a mirrored one came out mirrored too (`activate_component_placement`). The same part again keeps its turn.
  - A wire one grid step long could not end unless the sheet was enlarged: the end went back to the pin (`leaves_start` in `canvas/snap.rs`).
  - F5 during a run left the old ngspice running. A new search in the component picker was added to the old text. A click below the
    last line of a source did not put the cursor in it.
  - Ubuntu's Netgen package calls the program `netgen-lvs`; it is found by that name now.
  - The web app did not open offline after a first visit or an update: its own files were loaded before the new service worker was there
    to keep them. The page now asks the worker to (`keep-app-files` in `sw.js`; `cargo xtask web` writes the list of files).
  - A Verilog or VHDL file brought back by Recover came alone, so the project's testbench was unknown (`recover_source`).
  - `hdl test` wrote "(null ms)" behind a test that never started.
  - **Still to do:** the full tests and the web build after the merge with the first-round usability fixes. Before the merge all 1407 tests passed.
  - *Checked before the merge:* all tests and the web build. The `.deb`, AppImage and `.tar.gz` in a clean Ubuntu 26.04 with no other ngspice: start, the XSPICE
    example, removal. All of the docs' `toolchains/linux.md` there, command by command: Verible, Yosys, cocotb 2.1, LibreLane with Nix
    (85 cells, no violations, setup slack 13.877 ns, as on macOS) and with its container. `pdk_checks.py --suite full`: 32 of 32. The web app
    with the Local Bridge, with ngspice in the browser, and offline. A coding assistant after a restart, with a stand-in program.
  - *Not checked:* the mouse on Wayland, updating (there is no release yet), arm64, installing the web app as an app.
  - *For the next LunarLayout tag:* Ctrl+S on a layout could also pick the Device tool. The fix is on LunarLayout's `main`; it reaches the
    app with a new tag and pin.
  - *Noticed, not changed:* a Verilog file opened by itself does not open its workspace, as a schematic does. A project with both Verilog and
    VHDL testbenches cannot run either.
- **First-round usability fixes (2026-12-25), issues 33, 34, 35, 36 and 37:**
  - *33:* added `Shift+M` (orthogonal rubberband move) and `U` (cycle persistent rubberband mode)
    alongside `Tab` mid-drag cycling, and surfaced them in the context menu, ribbon, and shortcuts
    help.
  - *34 & 35:* reordered dialog footers so `"Save to Schematic"` is the primary (first / `Enter`)
    action and `"Save & Run"` is secondary in the Simulation Command / SPICE Directive dialog;
    showed the resolved step in the Print Step placeholder (`auto (20p)` for a `20n` stop time);
    fixed `Cmd/Ctrl+Enter` on multiline directive and component fields.
  - *37:* passed `IconData::default()` inside macOS `.app` bundles, so that `eframe` keeps the bundle's
    icon instead of replacing it at launch. The icon that switched between light and dark needed a newer
    Xcode than the release builds have, so 0.0.1 came without it; since 0.0.2 the macOS icon has the dark
    tile in every appearance.
  - *Additional UX fixes:* enabled `Space + drag` panning in every tool (`Alt + drag` in Probe)
    with `Grab` cursor feedback and dominant-axis horizontal trackpad pan; made `ClassicCad` the
    default canvas navigation preset; painted custom probe cursor icons (voltage stylus, current
    clamp, and power probe) at the pointer tip in Probe mode; guarded canvas shortcuts
    while the workspace trust prompt or modal dropdowns are open; kept Source dialog open when
    picking a waveform preset so parameters can be edited before Apply; auto-focused file/folder/
    rename inputs and component value fields; showed an info toast instead of a sticky red error for
    queued probes (preserving `Shift`-click new pane); routed `Delete`/`Backspace` to the focused
    waveform panel instead of deleting schematic selections; wired `Properties` in the canvas context menu
    and guarded `ProbeCurrentOrPower` away from hierarchical blocks; added `Settings...` to the
    macOS app menu; fixed `trtol` / timeout validation in Sim Setup. (Issue 36 waveform panning
    lives in the `lunarwave` repo, ready for the next tag bump.)
  - *Checked:* `cargo fmt`, `cargo clippy --workspace --all-targets -D warnings`,
    `cargo test -p lunarschem-ui-egui -p xtask`, `cargo xtask icons --no-window`, `cargo xtask layers`,
    `cargo xtask brand-check`, `cargo xtask ui-components`, `wasm32-unknown-unknown` check, and
    packaged macOS `.app`/`.dmg` verified on macOS 27 Dark Mode.
- **macOS from scratch (2026-12-25):** every tool on the docs' macOS page was installed on a new macOS 27 (virtual Mac, Apple silicon) with the
  packaged app, and used on real designs. Fixed on the way:
  - The signature of the `.app` forbade the bundled ngspice to load its code models, so every run with a digital block or an A/D bridge
    failed in a fresh install. `apps/lunarschem-desktop/macos/entitlements.plist` allows it, and `release.yml` runs such a circuit in the packaged app.
  - `lunarschem-cli` started through a link did not find the bundled ngspice (`bundled_with`).
  - The checks and builds of digital blocks started the bundled ngspice without its folders; `lunarschem_toolpaths::ngspice_env` is now used
    everywhere that starts ngspice.
  - Compilers started by LunarSchem on macOS look in Homebrew's folders too (`launch.rs`): Verilator's FST waveforms need `lz4`.
  - Without Apple's developer tools, `/usr/bin/cc` and `python3` no longer count as found; KLayout is found in Applications.
  - `lunarschem-cli hdl` uses the workspace's own tool paths, as the other commands do. cocotb's Python comes first on the `PATH` of its run:
    Verilator's build starts `python3`, and another version refused cocotb's settings.
  - Verible, Yosys, cocotb and LibreLane (Nix, and its container) were tested as well, LibreLane also from the desktop app.
  - *Not checked:* Linux and Windows. The bundled ngspice is used there too, so the block checks there may change from "not inside
    analog simulations" to working.
- **Three systems for 0.1.0 (2026-12-25):** releases are for macOS on Apple silicon, Windows x64 and Linux x64. The other three builds are marked
  `opt_in` in `release.yml` until they are tested (ADR 0032). The docs have one page for them, with building from source at the
  reader's own risk; the README and the website's download page say the same.
- **Bugs found while writing the step-by-step tutorials (2026-12-25):** four tutorials in the docs (inverter, analog, digital, mixed) were
  worked through in the macOS app from an empty folder.
  - A block placed in an open testbench had no circuit until the file was opened again, so the first run failed
    (`PartsLoaded` in `platform_io/design_files.rs`). A sheet saved in its own tab now reaches the testbenches that use it
    (`note_sheet_written` in `app/saving.rs`); a tab with its own edits of that sheet keeps them and asks.
  - Run above a testbench ran the default one; it runs the one in front now (`run_testbench_in_front`).
  - The analysis window advised a smaller time step for every pulse source. ngspice puts time points on the edges by itself, so the advice was
    wrong and could make a run huge. It warns about a Stop Time of too many clock periods instead (`analyze_tran_warnings`).
  - A straight wire from a transistor's body to its source was refused. Make Symbol wrote labels over each other, and did not know `VPWR` and
    `VGND` as supplies; the symbol of a Verilog block wrote its supply names into each other.
  - The component picker selects the exact name typed, and the new-file windows start with the name field in use.
  - *Noticed, not changed:* the analysis window opened with S starts at 5 ms whatever the sources are, while Run on a sheet without an analysis
    suggests a fitting one. LVS against an empty sheet says "0 differences" in red.
  - *Checked:* all tests, the web build, and on screen in the macOS app. *Not checked:* Linux and Windows.
- **A coding assistant works again after a restart (2026-12-25):** the panel showed the assistant picked last time, but nothing had started
  it, and sending said "model name must not be empty". Picking it again did nothing. The first message starts it now
  (`send_prompt_draft` in `assistant/panel.rs`), and a failed start keeps its first reason. Tried on screen in the macOS app; not on
  Windows and Linux.
- **Bright product icons (2026-12-25, chosen by the owner):** LunarSchem has an aqua tile and LunarLayout a pink one, with a dark F, like
  LunarEDA (orange) and LunarWave (yellow). The sources are in the website's `public/brand/`. Up to 32 px, `cargo xtask icons` draws
  from the bolder `<name>-favicon.svg` beside the mark; the web app's tab icon uses it too.
- **Workspace files one click away (2026-12-25):** a button left of Home shows and hides the Workspace files panel
  (`show_files_toggle` in `shell/mod.rs`). From Home it leads to the panel; with no workspace open, the panel offers Open, New and
  the recent ones. A phone keeps it in the More menu.
- **New names (2026-12-25):** replaced a day later by the Lunar names,
  [ADR 0045](./adr/0045-ferromicro-and-ferrosignal.md).
- **A top bar with room for the open files (2026-12-25):** at a width of 1024 the tabs get about 540 points in place of 150.
  - Home, Console, Theme and the assistant are icons with their name as tooltip. The assistant still counts the edits that wait. The
    workspace button is an icon until a workspace is open, and then shows its name.
  - "Saved locally" is gone. The top bar speaks up only when something was not kept (`PersistenceStatus::needs_attention`); the normal
    state is on Home and in the tooltip of Save.
  - Run and its choice are one button with an arrow (`shell/run_menu.rs`). The menu also holds the analysis and the last run. Only a
    run under way, a failure or a check with findings stands beside Run, on its left, so that Run stays in its place.
  - Phone: History is in the More menu only, and the save dot shows only when something was not kept.
  - *Checked:* all tests; on screen in the macOS app (Both, Stop, the menu, Home) and in the web app at 1024 points and as a phone, upright
    and sideways.
  - *Not checked:* Linux and Windows; on screen, the mark for work that was not kept and the count at the assistant.
- **Run with the wires of the layout, and Run follows what is in front (2026-12-25), issue 25:**
  [ADR 0044](./adr/0044-simulating-with-the-wires-of-the-layout.md), [`parasitics-plan.md`](./parasitics-plan.md).
  - Beside Run: Schematic, With parasitics or Both, with a tick for each cell that has a layout (`shell/run_menu.rs`, `sim/circuit.rs`,
    engine `simulation/with_layouts.rs`). For a layout in front: DRC, LVS or Extraction. With nothing to run, Run is grey.
  - Command line: `sim` and `test` take `--circuit`. Workspace file: `circuit` in a testbench.
  - *Fixed with it:* parts with `lvs_ignore` and Verilog blocks were lost when a layout was simulated.
  - LunarLayout is pinned to its tag `v0.4.4`.
  - *Found while trying it:* starting values (`.nodeset`) of nets inside a cell were lost, and the regulator settled at 3.3 V. They go to the
    net's name in the layout now, and those without one are listed with the results. The currents of each device inside a layout made
    74 MB, too much for the Local Bridge; they are left out (`crates/sim/src/run/raw_columns.rs`).
  - *Checked:* all tests; schematic against layout in `ldo-regulator`, `two-stage-opamp` and `pwm-led-driver`. On screen in the macOS app
    and in the web app with the Local Bridge, also at phone width.
  - *Not checked:* Linux and Windows.
  - *Seen once, not explained:* the test `stop_and_closing_the_app_end_ngspice` ran into its limit of 10 s while two builds ran beside it. It
    passed 44 times after that.
- **Five reported bugs (2026-12-25), issues 23, 24, 29, 30 and 31:**
  - *24:* a simulation started over the control channel shows as running in its document, and Stop ends it
    (`LunarSchemUi::begin_outside_run`). The freeze itself was fixed before.
  - *31:* a run at its time limit says that `--timeout <secs>` raises it, in `sim`, `test`, `pex`, `hdl sim`, `hdl test` and `hdl layout`.
    `test` takes `--timeout`, which goes before the testbench's own. `hdl test` and `hdl layout` did not say at all that they were stopped.
  - *30:* when more than one PDK suits a layout, the Layout Checks panel offers them as buttons and runs again with the one clicked, also over
    the Local Bridge. The command line names `--pdk`.
  - *29:* in LunarLayout: a report of Netgen before 1.5.230 is understood. It is a match only when the pins of the top cells are the same.
  - *23:* file dialogs open on the main thread on macOS (done earlier, in `platform_io.rs`).
  - *Checked:* all tests; on screen in the macOS app (a run from outside with Stop, the PDK buttons) and in the web app with the Local Bridge.
  - *Not checked:* clicking in a macOS file dialog with a real mouse (issue 23): the test driver cannot click there, not even in TextEdit.
  - *Not checked:* a real Netgen 1.5.133; its report was made from its source code and from a 1.5.334 run. Linux and Windows.
- **Fixes from the review of `934ed76` (2026-12-25):** nearly every claim was right, in whole or in part. Each is listed with what was
  done in [`review-0.1.0-fixes.md`](./review-0.1.0-fixes.md): lost work after a crash, wrong circuits from Dissolve Subcircuit and the flat
  netlist, what assistants and the files of others may do ([ADR 0043](./adr/0043-what-others-files-and-assistants-may-do.md)), and a window
  that stood still during a run asked for over the control channel.
  - *Checked:* all tests, the examples, and the main ones on screen in the web app and the macOS app.
  - *Not checked:* GHDL and cocotb, Windows and Linux.
  - *Found on the way:* a simulation that the built-in assistant started held the window. Its turn pauses now
    (`StepState::NeedsRun`), the program runs on a thread of its own (`hosts/long_runs.rs`), and Stop or closing the app ends it.
- **First full check on Linux (2026-12-24, Ubuntu 26.04):** all tests, the examples on the command line, the desktop app on X11 and
  Wayland, the web app with the Local Bridge, the `.deb` and the AppImage.
  - *Fixed with it:* Verilog blocks failed or gave 0 V with an Icarus Verilog that has no `libvvp`, as Ubuntu's: Icarus runs a small
    check block first, and Verilator takes over when that fails. OpenVAF is found under the name of its releases, `openvaf-r`. Stop, and
    closing the app, left ngspice running: `SimBackend::run_until` ends it. The window has the id of the menu entry, which Wayland
    needs for its icon, and the `.deb` names a maintainer.
  - *Not checked:* installing and removing the `.deb`, LibreLane, Yosys and Verible (not installed), mouse input on Wayland, ngspice inside the browser, arm64.
- **Unsaved layouts are kept safely (2026-12-24, from the review of LunarLayout `v0.4.2`):** the last good copy of an
  unsaved layout stays until a newer one is written and recorded. If no copy can be kept, the app says so once and tries again.
  Save As offers `chip.gds` for `chip.GDS`, no longer `chip.GDS.gds`.
  - LunarLayout is `v0.4.3` now, with the fixes from that review. DRC, LVS and extraction refuse blocks from DEF and LEF, also after an
    edit, and the cells of a DEF block come from the workspace's PDK folder.
  - *Checked:* all tests, and on screen in the macOS app and the web app.
  - *Not checked:* Linux and Windows.
- **Fixes from the first hands-on try (2026-12-24):**
  - A workspace inside a bigger one did not find its own `[digital]` sources: Run, the mixed simulation and Make Symbol failed in
    `lunarschem-examples/pwm-led-driver`. They start from `Session::digital_folder` now (ADR 0042 point 15).
  - The file tree marks the file in front, whatever it is, and opens its folder. SPICE files open as text, apart from the sources.
  - One File menu for the system menu bar and the window (`shell/native_menu.rs`), with New Verilog File. File tabs have the same
    close commands as documents, and both kinds are closed together.
  - Make Symbol is also in the editor's toolbar, its menu, the File menu and the command search. The Digital panel scrolls.
  - *Found with it:* an open Verilog file or layout did not follow a rename in the tree, so Save wrote the old file again; a new symbol
    could replace one on disk that was not loaded.
  - *Checked:* each on screen in the macOS app. *Not checked:* Linux, Windows, and these changes in the web app by hand.
- **Digital design finished for 0.1.0 (2026-12-24):** the rest of target 11 of
  [`digital-plan.md`](./digital-plan.md). Assistants in the desktop app can check and test sources: `hdl.lint` and `hdl.test.run` asked over
  the control channel run beside the window, not in it. The guide (`docs.lunareda.org`) and the worked
  example `pwm-led-driver` (`lunarschem-examples`) are written.
  - *Fixed with it:* Undo after a change from outside the text (an approved edit, Format, Rename, Replace All) in a tab that was never
    clicked; ERC judged `d[2]` and `0,VDD` apart from the nets they are made of and warned about driven ones; `lunarschem-cli test`
    printed times as 0.
  - *Checked:* the example from Verilog to a chip that is clean in Magic's and KLayout's DRC and matches in Netgen, with a mixed run at
    seven corners. On screen in the macOS app: an assistant's edits reviewed, approved, undone and brought back.
  - *Not checked:* Linux and Windows; LibreLane with its tools installed (only its container was tried); Verilator and GHDL
    for the new parts.
- **A digital block in an analog chip, and assistants that edit sources (2026-12-24,
  [ADR 0042](./adr/0042-digital-design-in-ferroschem.md) points 13 and 14):** target 10 and
  the assistant part of 11 of [`digital-plan.md`](./digital-plan.md).
  - *Checked:* a chip of the `blinker` block (sky130A, 83 cells) and an inverter: symbol, simulation netlist, Place Missing
    Devices, wires, and LVS with Netgen (match). A wrong wire and a changed cell inside the block are both found. On screen in the
    macOS app up to placing the devices.
  - *Known limits:* KLayout's LVS did not match such a chip, because of its fill and tap cells; LunarLayout `v0.5.4` allows for them, not tried on this chip.
    A symbol made before the layout has no supply pins; LVS says to make it again.
- **A schematic drawn from Verilog (2026-12-24, [ADR 0042](./adr/0042-digital-design-in-ferroschem.md) point 12):** target 9 of [`digital-plan.md`](./digital-plan.md). Schematic in the editor's toolbar,
  `hdl.schematic.make` and `lunarschem-cli hdl draw` draw a module as Yosys reads it. Show in Source on a part goes to its line.
  - *Fixed with it, in the Verilog netlister:* a label on one bit of a port declared that bit again, which no simulator reads.
  - *Checked:* the netlist of the drawing is the same circuit as the source for ten own modules and 51 test designs of
    Icarus Verilog (Yosys, `sat`); on screen in the macOS app.
  - *Known limits:* VHDL is not drawn. Memories, latches with odd controls and part selects with a variable place are shown
    but have no Verilog. Not in the web app, which has no Yosys.
- **Links between source, waveform and layout; DEF and LEF (2026-12-24, [ADR 0042](./adr/0042-digital-design-in-ferroschem.md)):** targets 6 and 8 of [`digital-plan.md`](./digital-plan.md). The menu of a name in the
  editor has Show in Waveforms and Show in Layout; a click in a finished layout names the net and the cell, and leads to
  the source; so does a list above the waveforms. New commands: `hdl.path.find`, `hdl.path.list`, `hdl.layout.find`,
  `hdl.layout.at`. `.def` and `.lef` files open as layouts and are saved as GDSII. The Digital panel is smaller: the files are in
  the Browser only, and the run settings are folded.
  - Needs LunarLayout `v0.4.2`, which reads LEF and DEF.
  - *Checked* on screen in the macOS app: source to layout and back, source to waveform and back, the smaller Digital panel.
  - *Known limits:* names come from the `.def` beside the layout, so a layout of another tool needs one. Wires that synthesis
    merged into other logic cannot be shown.
- **Tests, side by side and formatting for digital design (2026-12-24, [ADR 0042](./adr/0042-digital-design-in-ferroschem.md)):** targets 2, 3 and 5 of [`digital-plan.md`](./digital-plan.md) are complete. The Digital
  panel lists the testbenches and runs one or all (`hdl.test.run`, `lunarschem-cli hdl test`), also Python tests through
  cocotb's own runner. A run's waveform opens in its own tab. A source or waveform can be shown beside another tab or the
  schematic. Format lays Verilog out with Verible (`hdl.format`, `hdl format`) and refuses a result that differs in more than
  white space. Find in Files opens a source at its line and searches unsaved text.
  - *Fixed with it, in the simulator reader:* with Icarus a testbench's `$error` was not read, so a failing test counted as
    passed. New Workspace offered PDK names that no installed PDK has. The command search did not open on the Home page.
  - *Checked* on screen in the macOS app. *Not tried:* cocotb with Verilator and GHDL, Linux and Windows.
  - *Next:* target 6, LEF and DEF, in LunarLayout.
- **Verilog to layout, and digital workspaces (2026-12-24, [ADR 0042](./adr/0042-digital-design-in-ferroschem.md)):** targets 4 and 7 of [`digital-plan.md`](./digital-plan.md). The Layout part of the Digital
  panel (and `hdl.layout.run`, `lunarschem-cli hdl layout`) runs LibreLane: it picks the top, its clock and the sources it
  needs, sizes the die from the synthesized cells, tells the step it is at, can be stopped, and shows timing, area, power,
  DRC, LVS and antennas. The files go to `layout/<top>`, and the layout opens in its tab. New Workspace and
  `lunarschem-cli new --kind` make analog, digital or mixed workspaces from one starter (`crates/script`,
  `config/starter.rs`). The Browser shows which module uses which.
  - *Tried:* counters on sky130A, gf180mcuD and ihp-sg13g2 (clean, about 45 s); an adder without a clock; a multiplier of
    8,938 cells (7 minutes, reported as too slow for the 3 ns asked for); a source with mistakes. On screen in the macOS app.
  - *Not tried:* LibreLane installed without its container, Linux and Windows. *Not supported yet:* VHDL to layout, and
    folders with a space in their name.
- **Verilog and VHDL in tabs, with a full editor (2026-12-24, [ADR 0042](./adr/0042-digital-design-in-ferroschem.md)):** targets 1 to 3 of [`digital-plan.md`](./digital-plan.md). A source opens in a tab
  of its own; unsaved ones are asked about on close and quit, recovered after a stop, and never saved over another
  program's changes unasked. Source, layout and waveform tabs reopen with the workspace. The editor completes names, puts
  in instances with their ports, goes to definitions, renames through all sources and checks when typing pauses. New
  commands: `hdl.outline`, `hdl.definition`, `hdl.rename`.
  - *Checked* on screen in the macOS app (complete, go to definition, rename, save, close) and in the web app (complete,
    reload with an unsaved source, phone width). *Not checked on:* Linux and Windows.
- **Make Subcircuit and Dissolve Subcircuit (2026-12-23, [ADR 0041](./adr/0041-subcircuit-from-a-selection.md)):** the
  selected parts go into a new sheet with a symbol, and back. In the Schematic menu, the canvas menu and the command
  search, and for scripts and the assistant (`sch.subcircuit.make`, `sch.subcircuit.dissolve`).
  - *Checked* on 341 schematics of xschem's library and the three PDKs with random selections: the netlist before and
    after is the same circuit, thousands of times each way.
  - *Known limits:* simulation commands that name a moved part are listed, not rewritten. The parts are not laid out
    anew: a net that was cut is joined by labels. When instances of one cell ask for different models, the netlist
    has one definition for all, as before, and moving parts can change which instance it comes from.
- **Flat netlists were wrong for some elements in a subcircuit (2026-12-23, `spice_flatten.rs`):** JFETs, MESFETs,
  transmission lines, current switches, coupled coils, code models, bipolar transistors with a substrate pin and
  controlled sources with `poly(n)`, `and(n)` or `pwl(1)` kept net and part names of the inside, and so did `i(V1)` in an
  expression. They get the name of their instance now. Hierarchical netlists, the usual kind, were right.
- **Saving a schematic or symbol asks first when another program changed its file (2026-12-23):** as
  layouts do, with the same "File Changed" question, on the desktop. It covers Save, saving while a tab
  closes or the app quits, work recovered after a stop, and subcircuit sheets saved with their parent.
  Nothing of the design is written before the answer. A changed sheet offers only Cancel and Replace,
  since Save As names the design's own file. `Session::known_files` holds the time and size of each file
  as it was last read or written; `save_design` (`platform_io/design_files.rs`) compares them.
  - *Fixed with it:* sheets of a tab in the background were saved where the tab in front had loaded
    sheets of that name from.
  - *Known limits:* a file that was deleted meanwhile is written again without a question. Two tabs of
    the app that change the same sheet still overwrite each other's saves unasked.
- **More for drawing layouts, by hand, script or assistant (2026-12-23, ADR 0039):** pinned to LunarLayout
  `v0.4.1`. What is new in the editor itself is in LunarLayout's `plan/STATUS.md`.
  - *Beside the schematic:* missing devices also come from the PDK's libraries, lines show what is still to be
    wired, a mark shows where two nets touch, and devices whose size changed in the schematic are marked and
    updated with one click.
  - *LVS differences* are shown on the layout and on the schematic, with a click in the list.
  - *Batches, scripts and the assistant can edit layouts* (`lunarschem.layout("shape.add", {...})` in Lua). It is one undo
    step, an assistant's change waits for approval, and an assistant cannot open files by path.
- **Cells from the PDK in layouts (2026-12-23, ADR 0039 and 0037):** the Cell tool of a layout tab finds the cells of
  the PDK's libraries and of any GDSII file, on the desktop and in the browser (libraries over
  `sim-bridge`, files always).
- **Windows, tested and fixed on Windows 11 (2026-12-23):** every tool was installed from official builds or
  built from source, and used from the CLI, the desktop app and the web app with `sim-bridge`. Steps for users:
  `toolchains/windows.md` in `docs.lunareda.org`. LunarLayout's own fixes are in its `v0.4.1`.
  - *Paths:* `lunarschem_files::real_path` replaces `canonicalize`, whose `\\?\C:\` form broke library folders,
    layout checks, C code models and VHDL blocks.
  - *Tools:* `ngspice_con.exe` before `ngspice.exe` (whose window made `sim-bridge` hang), `openvaf-r.exe`,
    `klayout_app.exe`, `C:\Spice64`, MSYS2 and the usual install folders; not the store's Python placeholder.
    `lunarschem-cli connect` finds the open desktop app from Git Bash too. Tools start without a console window.
    Verilator runs its own script through MSYS2, and its messages lead to their file (`rtl/x.v`, not `rtl\x.v`).
  - *For every system:* the RPC, MCP and `exec` servers load the sheets below the open one before a layout, LVS or
    corner command; a picture without `--signals` shows the nets the waveform viewer would; building a Verilog or
    VHDL block may take 10 minutes (was 60 s); Verilog and VHDL files of a workspace open in the web app; GHDL's
    gzip-packed FST waveforms are read; `lunarschem-cli` finds the ngspice that comes in its package, as the
    desktop app does.
  - *Installer:* the `.msi` leaves out ngspice's `examples`, whose Russian and Korean file names WiX refuses.
  - *CI:* `check.yml` has a `windows` job.
  - *Not checked:* these changes on macOS and Linux.
  - *Known limits:* `connect` runs a simulation on the app's own thread, so its window stands still until the end;
    Magic reports `rpm.1` on single 0.35 um high-resistance poly resistors, also on its own.
- **Stopped checks and LVS supplies (2026-12-24, issues 26 to 28):** parts are in LunarLayout `v0.4.1`.
  - *Windows:* a stopped or timed-out Verilog or VHDL run ends every program it started (`toolpaths::group`); Stop
    waited for the leftover compilers. The same for Magic, KLayout and Netgen is in LunarLayout.
  - *Time limit:* `lunarschem-cli drc`, `lvs` and `pex` say how to raise it.
  - *LVS* of a cell opened from its testbench keeps the nets the testbench makes global, such as `VDD`.
- **Integration method, and four limits (2026-12-24, every system):**
  - *Setup & Log > Integration method:* Trapezoidal (ngspice's default) or Gear, with `trtol`. Saved as `[sim] method`
    and `trtol` in the workspace file; without a workspace, and in the web app, kept with the open schematic. The
    schematic's own `.options` goes first. `lunarschem-cli netlist` does not write them.
  - *Time limits:* a simulation may take 5 minutes unless set (was 30 s), and at most an hour (was 5 minutes).
  - *Test Health* checks the token: `GET /health` still needs none, but answers 401 to a wrong one.
  - *Blocks in an analog run* use the workspace's `[digital] simulator` first, then the other one.
  - *`lunarschem-cli test`* saves every device's current only when a limit looks at a current, so long runs fit.
  - *`lunarschem-cli sim --corner <name>`* runs the workspace's corner of that name; it ran the nominal circuit under
    that name before.
  - *Web app:* a page that a new version overtakes while it loads starts again, instead of staying on the splash.
  - *`lunarschem-cli connect`* and `mcp --connect` wait until the app has finished a command it started on.
- **Unsaved work is asked about and kept (2026-12-23, ADR 0040 and ADR 0039):**
  - *Quitting the desktop app asks first,* whether the window is closed or Quit or Cmd+Q is used: one question
    names every unsaved schematic, symbol and layout. Save goes through them one by one, and a cancelled or
    failed save keeps the app open. Quit Without Saving also deletes the recovery record. An update asks before
    it is installed, and Cancel leaves it ready. LunarLayout asks on Quit and Cmd+Q too.
  - *Unsaved layouts survive a reload, a crash or a closed page in the browser,* as schematics do.
  - *Known limits:* the Dock's Quit, logging out and shutting down on macOS do not ask, because catching them
    needs `unsafe` code; the work is offered at the next start. In the browser, a layout above 16 MiB is not
    kept, which the app says. Undo does not survive, and a PDK chosen by hand for a layout with few layers has
    to be chosen again (as after recovery on the desktop: GDSII does not name it).
- **Layout editor in LunarSchem (2026-12-23, ADR 0039):** layouts are drawn and
  changed in their tab with LunarLayout's editor, undone beside the schematic's history, saved as
  GDSII, asked about before they close and recovered after a stop. DRC, LVS and extraction run on what
  is on screen, saved or not, with LunarLayout's `lunarlayout-verify` (once `crates/verify` here).
  New Layout is in the File menu and on the empty Layout panel. A new
  or opened layout has the via and wire rules of its PDK (sky130, gf180mcu, ihp-sg13g2): wires change
  layers with a via, and shapes can be painted, erased, merged, grown and aligned. Width, spacing, area
  and enclosure errors are marked while drawing (Live DRC); the full DRC finds more. What is
  selected in the schematic is marked in the layout and the other way round, also inside subcircuits, and
  the transistors of the schematic can be placed in the layout (the Schematic list beside it). How to use
  it: LunarLayout's `docs/guide.md`.
  - *Saving asks first* when another program changed the layout file since it was opened, also for work
    recovered after a stop.
  - *Fixed with it:* on the desktop, Save As wrote the file but left the tab unsaved and without its
    name, because the dialog's first "not yet" counted as Cancel (`FileDialogProvider::is_waiting`).
  - *Known limits:* Magic layouts are only viewed.
- **Live test of kits, Verilog, models, assistant, recovery and dialogs (2026-12-22):** what broke
  was fixed.
  - *Layout checks could use the wrong PDK:* with `$PDK=sky130A`, a GF180 layout was called clean. The
    PDK is found from the layout (`inputs/choose.rs` of `lunarlayout-verify`), a wrong named one is refused.
  - *Verilog-A models never loaded:* the start-up file used `pre_osdi`, which ngspice knows only in a
    deck. A saved design finds its compiled model again (`simulation/osdi_libs.rs`; only libraries
    this computer compiled are loaded), included files are found and are part of the cache key, and
    compiled models live in the user's cache folder instead of the temporary one. There is no UI for
    `.va` files yet: the command line only, as the docs say.
  - *`.meas` in mixed runs* read a second, dead run of the circuit and gave 0.
  - *ngspice start-up file:* taken from the PDK the design uses, not the first one found.
  - Recovery files stay until their work is safe; a model file with an unclosed `.subckt` is refused; an
    `.osdi` file built for another system, a broken HDL tool and a provider error say so in plain words.
  - Files dropped on the window open by what they are (Verilog and VHDL in Digital Sources, models in
    the import dialog, scripts in the console); they used to be read as schematics. **File > Open...**
    takes the same kinds, and the File menu has Open Layout and Open Waveforms. The card of an empty
    sheet stays under the panels.
  - *Mixed designs:* opened alone, one finds the Verilog file beside it. A testbench run no longer
    compiles a mixed schematic as Verilog (`schematic_is_digital`), and its waveform comes into view.
  - *The first message to the AI Assistant* was refused with "API key is still loading"; it now goes
    out once the key is read. A local model runner works without a keychain. An answer may take ten
    minutes (it was one). Stop ends the wait only; the model finishes its answer in the background.
  - *Updates*, tried with a test key: notice, notes, skip, download, restart into the new version; a
    changed list and a changed package are refused.
- **Layouts and waveform files in tabs (2026-12-22, ADR 0038):** every GDS, `.mag`, `.raw`, VCD and
  FST file opens in its own tab in the row of the schematics; dialogs and drops take several files, on
  the desktop and in the browser. Fixed with it: Layout Checks held one layout path for all
  schematics, so a check could run on another schematic's layout; dropping a layout or waveform file
  was refused, and of several dropped files the desktop app opened only the first. Layout Checks, the
  file list and the consoles dock beside a layout or waveform tab too; docking used to go to the
  schematic behind it. LunarLayout `v0.1.1` fits a layout again when its space changes.
- **Pre-release live test, browser and desktop (2026-12-22):** the design and simulation flows
  were run by hand in the browser (1280x800, phone upright and sideways) and in the desktop
  app, and what broke was fixed. The larger ones:
  - *Imported libraries were lost in the browser:* a stored libraries record over 16 MB (the
    SKY130 pack is 55 MB) was taken for corrupt at the next start and deleted, with every other
    imported library. Libraries now have their own limit (`MAX_WEB_LIBRARIES_BYTES`, 96 MB,
    checked at import, equal to what one run may carry) and a Remove button in Home > Libraries.
    A ninth library is refused with a message; it used to push out the oldest one.
  - *SKY130 did not simulate in the browser:* PDK paths of an imported bundle pointed at `/`,
    but both the worker and `sim-bridge` write the bundles into the folder of the run.
    `sim-bridge` also took only 256 files / 8 MB. The pack now holds `libs.tech/combined`, which
    the PDK's own `xschemrc` names, and the Apache-2.0 text. Built again (2026-12-22,
    `dist/pdks`, not in git); the build is repeatable, both apps check its SHA-256, and
    `cargo xtask web` ships it. Two example projects pass with nothing but the pack.
  - *Agents could simulate only in the first tab:* `LunarSchemUi::set_sim_backend` gives every
    tab a simulator. A file named with `--workspace` through a symlink stays in front.
  - *555 timer model* rebuilt on an XSPICE latch (the old one stopped at some time steps).
    Example sheets laid out again; the regulator example is now a start-up.
  - A built-in part named by its path is no longer swapped for a PDK file that only shares
    its last name (ADR 0021, point 4); clicking a subcircuit with Probe
    selects it, and `doc.descend` is in the Schematic menu; no raw `@spice_get_node` text.
  - Checked in the desktop app through its control channel: open, ERC, run, measure, descend,
    ascend, and on screen (place, run, probe, cursors). Layout Checks, extraction
    with the before and after plot, the xschem export's folder dialog and the pack's install were
    seen on screen there too.
  - *Layout checks in the web app* over `sim-bridge` (ADR 0037): DRC, LVS and extraction with
    Magic, KLayout and Netgen, tried live with a hand-drawn SKY130 inverter and a multi-finger
    mirror, right and wrong. The way through an HTTPS proxy and stopping half way were tried
    with a script, not from the browser.
  - *Export for xschem* (`doc.export_xschem`, File menu, `export --format xschem-project`): the
    whole design in one folder. All 61 example sheets and testbenches give the netlist of
    LunarSchem in xschem 3.4.7. Before, only sheets without own symbols did.
  - Text of a PDK symbol that waits for a simulated value (`vgs=expr( - )`) is left out; results
    of an earlier layout go when another is opened, and each result names its file.
  - The trace expression dialog takes the keys when it opens (they used to reach the canvas);
    "+N more in Cursors" is a link; probing ground says that it is 0 V.
  - LunarWave `v0.4.3` holds its fixes of the same day; the pin in `Cargo.toml` is on it.
  - *The downloaded pack did not simulate on the desktop:* it was listed as a plain library, so
    `$PDK_ROOT` was not known. A library folder that holds PDKs now stands in for a `$PDK_ROOT`
    that is not set (`native_pdk.rs`). Importing a library no longer drops the pack. With a
    `$PDK_ROOT` of other PDKs, `$PDK_ROOT/<name>/` is read from the pack for the PDKs it adds
    (`PdkEnvironment::other_roots`), and removing a pack forgets its variables.
  - *Builds need nothing from one computer:* `scripts/build-sky130-pack.py --download` makes the
    pack from the public PDK build, byte for byte the same on macOS and Linux; the release
    workflow runs it, puts the pack in the web app and attaches it to the release. ngspice comes
    from its own project's release, checked by SHA-256, the Windows one too now.
  - In Layout Checks a typed path opens with Return or Show the layout, and the violation list
    and the layout's arrows stand on the same violation.
- **One kind of net label (2026-12-22):** a scripted `add_wire(.., { lab = "X" })` only set
  the wire's `lab`, which named the net but showed nothing like the label part the Net Label
  tool places. `sch.wire.add` with `lab` (Lua, Python, Tcl `exec`, MCP, assistant) now places
  that part, `devices/lab_pin.sym` with `lab=X`, through `sch.instance.place` exactly as the
  tool's `commit_place` does (rot 0, no flip, next free `lN` name), in the same undo step, on
  the middle of the longest new wire moved onto the grid. The wire itself no longer gets `lab`
  (a second copy would go stale on rename; `props.lab` still sets it on purpose). A net that
  already has the name (an earlier label, ground) gets no second label. New command
  `sch.wire.label {index, lab?}` (`editing/wire_label.rs`) backs the wire menu's Add / Edit
  Net Label: it selects the label already on the net, or places one, then focuses its name in
  the Inspector. Netlists are unchanged. Next: none from this slice.
- **AI Assistant: New chat and assistant questions (2026-12-22):** New chat only cleared the
  panel, so a coding assistant (OpenCode) kept its session, its memory of the old chat and
  the folder of the schematic open at start. `clear_assistant_chat` now restarts an open
  assistant in the current schematic's folder. LunarSchem now announces ACP form
  elicitation and answers `elicitation/create` (mode `form`; `acp/forms.rs`), so a
  question with choices (OpenCode's `question` tool) is shown under the conversation
  (`assistant/agent_form.rs`: pick one or several, type, tick; Send answer / Skip; a stopped
  turn cancels it). Forms with a field the panel cannot show are declined at once. Not yet
  tried live with a model that asks a question. Also: a local runner picked for chat with
  an empty saved model list (oMLX, which asks for its key) left the panel at "Add a model"
  until Detect was pressed in Preferences; the panel now runs that look-up once per launch
  by itself (`ensure_runner_models_requested`) and shows "Looking for models..." meanwhile.
  And: a coding assistant got only the user's words, so "explain this circuit" did not lead
  a small model to the `lunarschem` tools. The first prompt of a session, and the first after
  another document is opened, now starts with a short note naming the open schematic and
  those tools (`LunarSchemUi::schematic_note`); the conversation shows only the user's text.
- **Schematic text size (2026-12-21, branch `feat/canvas-text-size`):** a view setting draws
  schematic and symbol text at 50-300 % of the size the file gives it; files, netlists and
  exports at 100 % are untouched. `SceneOptions::text_scale_percent` scales every text item
  when the scene is built, and `IndexedScene::text_scale` / `instance_label_boxes` scale the
  label hit boxes with it, so selecting and dragging labels matches what is drawn. Set from
  Preferences > Scale & Sizing ("Schematic Text", saved with the typography settings) or
  View > Larger / Smaller Schematic Text / Schematic Text at Its Own Size (100 %). The app
  starts at 150 %; exports, the CLI and `view.render` stay at 100 % unless asked. Agents pass
  `text_scale_percent` to `view.render`. Web check: the View items are present and change
  the setting; a clean side-by-side screenshot is still to do by hand.
- **Tab menu and tab overflow (2026-12-21):** a document tab's right-click menu adds Close,
  Close Others, Close to the Left/Right, Close Saved, Close All and Copy Path
  (`app/tab_close.rs`): tabs without changes close at once, each one with changes is asked
  about in turn, and Cancel stops the rest. The mouse wheel scrolls the tab strip, and once
  the tabs overflow, a dropdown beside New Tab (`top.tab.overflow`) lists them all; it is the
  phone's tab list, which now ends with Close Others / Saved / All for touch.
- **Workspace panel scrolls; list rows never overlap (2026-12-21):** the Workspace panel is
  not a side card, so the dock drew its body with no scroll area and a long tree was cut off.
  Its body now scrolls below the fixed filter and tools (`workspace/panel.rs`). `list_row`
  painted the label and the trailing text unbounded, so in a narrow panel names ran over
  `SCH` and testbench paths; the label now keeps its room and the trailing text is shortened
  with an ellipsis, then left out (`RowWidths::fit` in `components/select_list.rs`).
  Live-tested on desktop.
- **Child sheet named by its own file (2026-12-21):** descending into a native subcircuit
  (`opamp_buffer.lsym`) named the child `opamp_buffer.sch`, because the `.sch` guess found the
  `.lsch` sheet through the extension fallback. The tab showed `.sch`, and the child's edits
  were saved to a new xschem-format `.sch` file. `resolve_subcircuit_sheet` now names a sibling
  sheet by the key it is stored under (`SymbolResolver::subcircuit_key`).
- **Two fixes from the examples workspaces (2026-12-21):** a symbol inside a child sheet
  that shares its name with a built-in (a workspace `nand2.lsym`) is now loaded from the
  design's folders on desktop, as on the top sheet and in the CLI: `doc.subcircuit_refs`
  lists a symbol that only a built-in answers. A deck's own `.meas` results now reach the
  CLI: ngspice skips every `.meas` in batch mode when `-r` names the raw file, so a deck with
  `.meas`, one analysis and no control block runs with a small control block that writes
  the raw file and quits (`lunarschem_sim::measure`), and `sim --measure` and `test` limits
  read the results from the log at each corner (a failed measurement fails its limit).
- **ngspice in every installer (2026-12-20):** the release workflow stages ngspice 47 for every
  desktop job (no longer best effort) and packs it into the `.dmg`/`.app`, `.msi`, `.deb` and
  AppImage as well as the portable archives. The native build (`scripts/build-ngspice-native.sh`)
  now really turns X off (`--without-x`; `--disable-x` was ignored), drops fftw3 and OpenMP so it
  needs only system libraries, and its `spinit` loads code models from `$LUNARSCHEM_NGSPICE_LIB`,
  which the native run sets with `SPICE_SCRIPTS` for an ngspice moved after its build. Tried on
  macOS with a moved copy and an XSPICE deck; the installers themselves are proven in the public
  rehearsal run.
- **Waveforms stay fresh in the hierarchy (2026-12-21):** descending into a subcircuit after a
  run no longer marks the results Stale. `Session::is_sim_stale` compares a mark of the run
  (`SimMark` in `documents/sheet.rs`: document generation, hierarchy path, the history entry of
  every open sheet) instead of the shown sheet alone: results stay fresh while the sheets open
  for the run stand where they stood and every sheet opened since is unedited. A child left
  with edits now makes them stale after ascending, which the old check missed.
- **Pre-public cleanup, item E (2026-12-20):** `HISTORY.md` written once from the private history
  (git log, status, ADRs and the learning handbook) and frozen; the handbook (`docs/`),
  `plan/archive/`, the internal QA hand-over prompts and the dated QA and audit reports removed; `AGENTS.md` is the one agent
  instruction file (it gained the code map; a local `CLAUDE.md` is gitignored); product names
  of AI providers, browsers and fonts reworded out of prose; the xschem author named only in
  `ATTRIBUTION.md` and the copyright lines the ported files must keep.
- **About page and legal notices (2026-12-20):** Home > About rewritten (`home/about.rs`): version,
  copyright, the GPL no-warranty notice, links, and three foldable sections: the licence text,
  Third-Party Software (every shipped Rust library and bundled asset with its licence text, from
  `cargo xtask third-party` into `crates/ui-egui/assets/licenses/THIRD-PARTY.txt`; CI checks it
  is current) and Privacy (`PRIVACY.md`).
- **In-app updates (2026-12-20, `b0b3ce2`):** ADR 0036; tried on every platform and installer kind
  in a stand-in app.

## Immediate Next Slices
- **Before starting M13:** investigate the open PLL reference failure in
  `cargo test -p lunarschem-engine --test cosim_validation a_pll_locks_to_eight_times_its_reference_both_ways -- --nocapture`,
  then define the concrete M13 task plan.

0p. **Simulating with the layout's wires** (issue 25): built. Left for later: both circuits at corners.
0d. **Digital design:** all targets of [`digital-plan.md`](./digital-plan.md) are built. Left: check it on Linux and
   Windows.
0u. **Updater follow-ups:** look at the update notice and Preferences > Updates on desktop and a
   phone width; add `LUNARSCHEM_UPDATE_KEY` to the public repository before the first tag. The
   release now builds `windows-arm64` (portable zip only: WiX 3 cannot build an ARM64 `.msi`) and
   `linux-arm64` (on `ubuntu-22.04-arm`, AppRun picked by `uname -m`) by default; first proven
   in the public rehearsal run. `rust-version` is 1.88 (let chains).
0a. **History persistence follow-up:** histories spanning several sheet files (ADR 0035
   consequences).
00. **LunarLayout follow-ups** (in `lunareda/lunarlayout`, then a tag bump here): stippled
    SVG/PNG export, `.lyp` `transparent`/`width`/`marked`; 2.5D and 3D (G1, G2) after the release.
    Move the LunarLayout mark to `lunareda.org/public/brand/` and update the site wording.
    **Fixed 2026-12-20, blocks vanishing on zoom:** a full display list (80k items) dropped whole
    blocks a depth-first walk had not reached. `build_display` now opens the biggest cell copies
    first and outlines what a limit left out (`CellBox`, up to `max_items/4`), and the widget lists
    only shown layers. Test: `a_full_list_keeps_big_blocks_and_outlines_what_it_left_out`.
    **Issue #23, dialogs that ignored mouse clicks (closed 2026-12-22):** not an app fault. The test
    tool's background clicks do not reach macOS's file dialogs (the same in TextEdit); a real mouse
    works. Dialogs are now also *started* on the main thread, as AppKit asks (`PickAndWait`).
0. **Close the fixed issues** (#8, #9-#15, #17-#22) once `feat/compact-helper-symbols` is merged.
1. **Dec 19–20 — 5-Machine Hardware & Toolchain Setup Pass:** Run local end-to-end builds, `ngspice`/PDK detection, and desktop QA across macOS ARM, Windows ARM64 (VM), Windows x86_64, Ubuntu x86_64, and Ubuntu ARM64 (Raspberry Pi), capturing setup guides for `lunareda/docs.lunareda.org`.
2. **`books/`:** moved to its own public repository, `lunareda/books` (28 December 2026).
3. **Before the cut:** publish `docs.lunareda.org` (Item B) and settle the LunarLayout wording
   (Item C).
4. **Dec 26–27 — Fresh-Repo Public CI Rehearsal & `v0.1.0` Release:** Publish the fresh single-commit public repo, upload `sky130-core-v1.zip` + `sky130-core-v1.json` release asset (and lock `sha256`), verify CI `check`/`pdk-smoke`/`release` installers + GitHub Pages live tests, and tag `v0.1.0` (target Dec 29).

## Key Context & Checks
- **Checklist:** [`plan/release-readiness.md`](./release-readiness.md) is the canonical checklist
  before `v0.1.0`.
- **Required verification before finishing any task:**
  `cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace && cargo xtask layers && cargo xtask brand-check && cargo xtask ui-components`
- **After a dependency change:** `cargo xtask third-party`.
- **Live UI verification:** for UI changes, build `cargo xtask web --release` and check desktop
  web, phone portrait (`390x844`), phone landscape (`844x420`) and the native desktop app.
