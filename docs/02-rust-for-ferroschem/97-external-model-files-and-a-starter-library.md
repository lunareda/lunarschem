# Chapter 97: External Model Files and a Starter Library

This chapter follows a third-party SPICE model file from the moment the user picks it to a part on
the sheet, and then shows how the same code builds FerroSchem's own starter library at start-up.
The concepts behind it are in [EDA chapter 7](../01-eda-and-xschem/07-external-component-models.md);
the decisions are in [ADR 0027](../../plan/adr/0027-external-component-models.md).

## Text in, text out

Everything that reads a model lives in `crates/sim/src/extmodel/` and works on `&str`:

| Module | Job |
|---|---|
| `lines.rs` | joins `+` continuation lines and keeps each logical line's first line number |
| `safety.rs` | refuses `.control`, shell commands, code loading and includes that leave the folder |
| `inspect.rs` | lists `.model` and `.subckt` entries, pins, parameters, part kind and dialect |
| `convert.rs` | plans and applies rewrites, each `Exact` or `Approximate` |
| `pins.rs` | guesses a `PinRole` for each pin from its name and the comment above |
| `symbol.rs` | draws a symbol for a subcircuit and wraps model text in board-model markers |
| `testbench.rs` | writes a test deck per part kind and judges the waveforms |
| `license.rs`, `pdk_mix.rs`, `archive.rs` | license class, PDK name clashes and corners, zip reading |

No function here opens a file, runs a program or fetches a page, so the whole module builds for
`wasm32` and the web app runs the same checks as the desktop app. Hard limits
(`MAX_MODEL_FILE_BYTES`, `MAX_MODELS_PER_FILE`, `ArchiveLimits`) keep a hostile file from using up
memory.

### A conversion is data before it is a change

`plan_conversions` returns a `ConversionPlan`: a list of `Change { line, kind, code, message,
required }` and a list of refusals. `apply_conversions(text, &approved, approve_all)` makes a new
`String` and leaves the original alone. Exact changes always apply; an approximate one applies only
when its `code` is in `approved` (or `approve_all` is set), and declining one that is `required`
refuses the file, since ngspice could not read it. Keeping the plan as plain data lets the dialog
show every change before anything happens, and lets `model.convert` and `model.import` use the
same rule.

## Engine commands

`crates/engine/src/simulation/ext_models.rs` turns those functions into commands:

- `model.inspect` and `model.convert` take `text`, a zip as `archive_base64`, or on the desktop a
  `path` or `archive_path` (a zip is unpacked in memory by `read_zip`).
- `model.validate { entry, roles, run }` builds the test deck. With a synchronous backend and
  `run: true` it runs the deck in an empty folder and returns a `verdict` with `passed`, the
  `checks`, and `causes` read from the simulator log. Async hosts (the web worker, the desktop
  thread) pass `run: false`, run the deck themselves and call `model.validate.judge`.
- When ngspice is missing, `model.validate` adds where to get it to its error, and the dialog
  turns the host's error into install steps for the user's system: `is_ngspice_missing` tells a
  missing program from a failed run, and `ngspice_install_steps(std::env::consts::OS)` gives the
  steps (`crates/sim/src/run/install_guide.rs`, plain text, so it builds for `wasm32`).
- `model.import` previews unless `apply: true`, and is a reviewed command, so the assistant's
  imports wait for the user. Applying it stores an `ImportRecord` with the source, the license
  class and the conversions, and puts the symbols in the `downloaded` library.
- `model.list` and `model.remove { id | library }` manage what was imported.

The host saves the imported files (`PlatformRequest::StoreDownloadedModels`) and imports them again
at start-up, so the part survives a restart on the desktop and in the browser.

## A symbol that carries its own model

`entry_symbol_text(text, entries, entry, roles, description)` in `ext_models/import.rs` is the one
place a symbol is made:

1. `text_with_dependencies` collects the entry and every `.model` or `.subckt` it uses.
2. A subcircuit becomes `subckt_symbol`: pins in the subcircuit's order, the definition in
   `spice_sym_def`.
3. A `.model` card becomes `primitive_symbol`: a copy of the built-in diode, transistor or MOSFET
   symbol with the card in `device_model` (a vertical power MOSFET drops the body pin).

Both wrap the model text in the board-model markers, which the netlister copies once per model and
PDK corner switching skips. The netlist needs no file next to it, which is what the web app needs.

## The starter library uses the same path

`crates/engine/src/library/starter.rs` reads `assets/starter/starter.lib` with `include_str!`, so
the models are compiled into the program:

```rust
const STARTER_TEXT: &str = include_str!("../../assets/starter/starter.lib");
```

`add_starter_parts` inspects that text, takes the pin roles from the inspection, calls
`entry_symbol_text` for each part in its `PARTS` table, parses the result with
`parse_symbol` and inserts it into the built-in `MemoryLibrary` as `starter/<MODEL>.sym`. A static
table gives each part a category, a description and search keywords. `builtin_fundamentals()`
calls it once and the catalog lists the parts as the `starter` library. Because the starter goes
through the import code, a bug in either shows up in both, and the starter tests guard the import
path too.

The model file is ordinary SPICE written for this project. Its op-amps share one shape: a
transconductance stage whose current is clamped (the slew rate) into a resistor and capacitor (the
gain and bandwidth), a gain node held by soft diodes to references a set distance from the rails
(the output swing), and a current-limited output. The regulators are a behavioural voltage source
with a current sense, so the operating point converges at once instead of needing gmin stepping.

## Following includes

A real model file often starts with `.include common.lib` or `.lib models.lib typical`. Importing
only the first file would leave a netlist that breaks on the web, where there is no folder to read.
So import follows the includes and copies the text in. Four patterns make that safe.

### Pure text in a wasm-clean crate

`crates/sim/src/extmodel/includes.rs` never touches a file. It parses lines and asks a trait for
the text:

```rust
pub trait IncludeResolver {
    fn resolve(&mut self, dir: &str, path: &str) -> Found;
}
```

`Found` has four cases: `File { key, shown, dir, text }`, `NeedsApproval { real_path }`, `Missing`
and `Refused(why)`. Because the crate only sees strings, it builds for `wasm32` and its tests need
no disk. `inline_includes(text, shown, dir, resolver, limits)` returns the new text and a list of
`IncludeStatus`, one per include line, so the caller knows what happened to each.

### The engine decides what to read

`crates/engine/src/simulation/ext_models/includes.rs` implements the trait with a `Resolver`. It
looks in the zip, then in files the user added, then (desktop only, behind
`#[cfg(not(target_arch = "wasm32"))]`) on disk. It does not open dialogs. Everything it needs comes
in as command parameters: `add_files`, `allow_paths` and `search_dirs`. The same command therefore
works from the UI, the CLI and an agent.

On disk the resolver calls `std::fs::canonicalize` first, so a link cannot lead out of an allowed
folder. A path outside the allowed folders gives `NeedsApproval` with the real path, and is read
only when that exact path is in `allow_paths`.

### The UI answers with files or approvals

`crates/ui-egui/src/library/model_includes.rs` shows the includes that came back as
`NeedsApproval` or `Missing`. Allow Reading adds the real path to `allow_paths`. Add File lets the
user pick a file (a browser file pick on the web) and adds it to `add_files`. Either way the UI
runs the same import command again. The command is a pure function of its parameters, so asking
twice is cheap and needs no stored state in the engine. `model_search_dirs` builds the folder list,
nearest first: the schematic's folder, the workspace's folder and its parents, then the project.

### Caps on hostile input

A model file is data from the internet. Three limits stop a bad one:

```rust
impl Default for IncludeLimits {
    fn default() -> Self {
        Self { max_depth: 4, max_files: 32, max_total_bytes: MAX_MODEL_FILE_BYTES }
    }
}
```

The depth is checked before a file is read. The file count and the byte total are checked after
each file is read and before its text is used. `Ctx` keeps a `stack` of file keys, so a file that
includes itself is refused and not followed again. Paths that are web addresses or hold `$`, `%`
or a backtick are refused at once. Each included file goes through the safety scan alone, so a
refusal names that file and its own line. A missing or refused include stops the import and names
it, and nothing half-made is kept.

### Warning about the user's own includes

A deck you wrote yourself is not restricted: ngspice follows its includes anywhere.
`includes_outside_folder(deck, folder)` returns the lines that point outside the project folder
(as `(line, path)` pairs). It lowercases both sides on Windows paths and skips variable paths. The
engine turns each result into a warning in `sim.prepare`, and the app and CLI show it. The
project folder comes from `Session::project_folder()`, which is the outermost open workspace
folder. The deck still runs.

## Testing against data sheet numbers

`crates/engine/tests/starter_library.rs` runs real circuits through ngspice and checks the results
against textbook or data sheet values:

| Test | Checks |
|---|---|
| `every_starter_model_passes_its_test_circuit` | each part passes `model.validate` |
| `diodes_and_transistors_match_typical_data_sheet_values` | forward drops, zener voltage, current gain, on-resistance, threshold |
| `active_filter_and_amplifier_bandwidth` | Sallen-Key low-pass corner at 1 kHz, gain-of-10 amplifier gain and bandwidth |
| `audio_stage_and_wien_oscillator` | push-pull stage peak into 100 ohms, Wien bridge frequency and amplitude |
| `buck_converter_and_linear_regulators` | buck output and ripple, regulator output, line change, current limit, shunt reference |

The native backend runs ngspice with `-r out.raw`, and in that mode `.meas` prints nothing. So the
tests read the raw file with FerroWave and measure in Rust: a small `Run` helper interpolates a
trace at a time or frequency, finds rising zero crossings and takes the average, minimum or maximum
over a window. Each test returns `Result` and is skipped when no ngspice is installed.

Real third-party files are checked by `crates/sim/tests/extmodel_compat.rs`, which holds small
open stand-ins for the problems found in a round over a few hundred real model files: nested
subcircuits, pins named only in comments, unit prefixes, logical operators and example circuits
left at the end of a file. Files whose terms forbid sharing are never added to the repository.
