# Chapter 86: A Source Tab for Verilog and VHDL

Code: `crates/ui-egui/src/digital/` (`state.rs`, `highlight.rs`, `panel.rs`, `actions.rs`,
`browser.rs`), `crates/ui-egui/src/components/code_view.rs`,
`apps/ferroschem-desktop/src/hosts/hdl_host.rs` and `hdl_watch.rs`,
`apps/ferroschem-desktop/src/platform_io/hdl_files.rs`.
Plan: digital and mixed-signal simulation (`plan/digital-sim.md` on the `plan/digital-sim` branch), phase 3.

Chapter 85 ran the simulators from the command line. This chapter gives them a screen: a tab
that holds the project's Verilog and VHDL files, a short setup form, Check, Run and Stop, a list
of the simulator's messages that jump to their line, and the waveform opening in Fero Wave.

## 1. A panel that sits in the tab strip

FerroSchem's document tabs are schematic sessions: each owns an engine `Session`, an undo
history and a canvas. A Verilog file has none of these, and the sources belong to the project
rather than to one schematic. So the source view is a panel, `PanelId::Digital`, whose default
place is `FullTab`. A panel in that place already shows as a tab beside the documents, can be
docked or floated like any other, and keeps its state when the document changes. The open files
are tabs inside it.

```rust
pub struct DigitalUiState {
    pub files: Vec<DigitalFile>,   // path, text, saved text, disk path, newer disk text
    pub active: usize,
    pub simulator: DigitalSimChoice,
    pub top: Option<String>,       // None: the one testbench the sources hold
    pub dump: DumpFormat,
    pub end_time: String,          // "10u", "250ns"; empty runs to $finish
    pub trusted: bool,
    pub status: DigitalRunStatus,
    pub diagnostics: Vec<Diagnostic>,
    // ...
}
```

Everything the panel does is a method on this plain struct, so most behaviour is tested without
drawing a frame: paths are cleaned and refused when they climb out of the project, run settings
become the parameters of `hdl.sim.run`, a message finds its file by exact path, then by path
suffix, then by a file name that only one open file has.

## 2. Colouring without a parser

`highlight.rs` is a scanner, not a parser. It walks the bytes once and labels comments, strings,
numbers (`8'hFF`, `16#FF#`), keywords, system tasks and directives (`$display`,
`` `timescale ``) and VHDL types. VHDL keywords are matched without case. Each stretch ends on
a character boundary, so text with `µ` or `β` in a comment never splits a character, and a test
checks that the stretches cover the text with no gap.

Lines that the last check or run complained about are underlined and tinted in the message's
colour, errors over warnings. A block comment can cross a marked line, so stretches are cut at
line ends before they get their format; that is the one place the scanner knows about lines.

Text over 512 KiB is drawn plain, because the layouter runs every frame the text changes.

## 3. Jumping to a line

egui's `TextEdit` scrolls to its cursor only when the cursor moved during that frame's input,
not when code sets it. A jump sets the cursor through the editor's stored state, and the shared
`CodeView` gained `.reveal(char_index)`, which finds the character in the laid-out galley and
asks the enclosing scroll area to bring it into view. The find box uses the same path. Messages
count lines from 1 and the editor counts characters, so `line_start_char` turns one into the
other by characters, not bytes.

## 4. Runs on a worker, results through `wave.load`

Run and Check do not block the frame. `run_hdl` asks the engine to prepare the request
(`Session::hdl_prepare`, the same code `hdl.sim.run` uses), then pushes
`PlatformRequest::RunHdl`. The desktop's `DesktopHdlHost` starts a thread per run with its own
stop flag; Stop sets the flag, which kills the run's process group (chapter 85), and the stopped
run's answer is dropped. Each run has an id, so a late answer from an older run never overwrites
a newer one.

A clean run's waveform goes through `deliver_raw_import_to`, the path a dropped VCD file takes,
so it lands in the tab that started the run and Fero Wave opens with the digital groups ready to
drag into logic lanes.

The Run button in the top bar runs whatever is in front: the schematic's simulation, or the
testbench when the Digital tab is the active tab. It is the same `sim.run` tool, so F5 and the
ribbon agree with it.

## 5. Files on disk

On the desktop, files come from a file dialog, or from the project's `[digital]` patterns through
`collect_project_files`. A file inside the project is named by its path from there, as the
simulators' messages name it. Save writes to the file it came from, or asks where.

`hdl_watch.rs` looks at the open files' modification times once a second while frames are drawn
(the panel asks for a frame every two seconds when a file has a disk path). A changed file with
no unsaved edits takes the new text. One with edits keeps them and offers Reload from Disk,
because silently throwing away someone's typing is worse than showing an old copy.

## 6. The browser and the phone

The web build opens single files and saves by download. It cannot start a simulator, so Run and
Check go through the Local Bridge on the user's machine (chapter 89), and without one the panel
says how to start it. On a
phone the source is read-only, with runs and results as on a larger screen.

The Browser lists the open sources, with buttons to open more or load the project's, once a
source is open or the project names some, so a schematic-only project's Browser is unchanged.

## Tests

- `digital/state/tests.rs`: run times with units, refused paths, run parameters, message targets
  and line marks, lines counted by characters, find that ignores case and wraps.
- `digital/highlight/tests.rs`: Verilog and VHDL colours, stretches on character boundaries,
  marked lines.
- `tests/digital_panel.rs`: the setup form, every placement, the message when runs are not
  available, a run handed to the host and its waveform opening, a message click jumping to its
  line, the top-bar Run in the Digital tab, and the Browser section.
- Desktop `hosts/hdl_host/tests.rs`: a run with a stand-in simulator loads its waveform, Stop ends
  a hung run, and a file changed on disk reloads unless it has edits.
