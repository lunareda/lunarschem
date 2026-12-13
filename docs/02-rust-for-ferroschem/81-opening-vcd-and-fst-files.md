# Chapter 81: Opening VCD and FST Files

FerroSchem used to show one kind of result: the SPICE `.raw` file ngspice writes. A digital
simulation of a Verilog netlist, or the digital outputs of ngspice's mixed-signal models, comes as a
*value change dump* instead: a VCD text file or its compressed binary cousin, FST. FerroWave
`v0.3.0` reads both (`ferrowave-vcd`, `ferrowave-fst`), and FerroSchem now uses them through one
engine command, `wave.load`. This chapter explains the formats, the command, and the Rust behind
picking a reader.

## 1. Two ways to store a waveform

A `.raw` file is a table: one column per signal, one row per time step. Every signal has a value at
every step, which suits analogue results where everything moves at once.

A value change dump stores only *changes*. Its header lists scopes (module instances) and the
variables in them; the body is a list of times, each followed by the variables that changed then:

```text
$scope module tb $end
$var wire 4 ! count [3:0] $end
$upscope $end
$enddefinitions $end
#0
b0000 !
#10000
b0001 !
```

A 4-bit counter that ticks a thousand times costs a thousand short lines, not a thousand rows of
every signal. FST holds the same information in compressed blocks, so large runs stay small.

FerroWave turns either file into the same [`ferrowave::Plot`]: an X axis of time, any `real`
variables as ordinary analogue signals, and every logic variable as a `DigitalTrace` (a list of
changes) inside a `DigitalGroup`, one group per scope. The viewer draws digital groups as logic
lanes under the analogue panes, and seeds them when a file is opened. Chapter 75 explains the
lanes and why logic is stored as change lists.

## 2. One command for every format

`wave.load` is in `crates/engine/src/simulation/wave_load.rs`:

```json
{ "bytes_base64": "...", "name": "counter.vcd", "append": false, "corner": "rerun" }
```

The data comes from `bytes_base64`, `text`, or, outside a browser, `path`. The format comes from
the first of these that answers:

1. `format`: `raw`, `vcd` or `fst` (`auto` means "work it out").
2. The extension of `name` (or of `path`).
3. The first bytes: a `.raw` file starts with `Title:` or `Plotname:`, and the readers' own
   `looks_like_fst` and `looks_like_vcd` recognise their headers.

If none answers, the command fails with a message naming what to pass. The result is the same
summary `sim.load_raw` returns, plus `format`, and each plot now lists its `digital` groups.
`sim.load_raw` keeps working as before for scripts, the CLI and agents; both commands end in the
same `install_loaded_dataset`, so results replace or overlay each other the same way.

Only `.raw` bytes are kept for **Export .raw**: exporting a VCD as `.raw` would write a file no
simulator wrote.

## 3. The Rust: an enum that chains `Option`s

```rust
let format = requested
    .or_else(|| source_name.as_deref().and_then(WaveFormat::from_file_name))
    .or_else(|| WaveFormat::sniff(&bytes))
    .ok_or_else(|| EngineError::InvalidParams("cannot tell the waveform format ...".into()))?;
```

Each step returns `Option<WaveFormat>`. `or_else` runs the next closure only if the one before gave
`None`, so the cheap checks run first and the byte sniff only when needed. `ok_or_else` turns the
final `None` into an error, and `?` returns it. Compare a ladder of `if let` blocks: the chain says
"the first answer wins" in one expression.

`as_deref()` turns `Option<String>` into `Option<&str>` without cloning, which is what
`from_file_name(&str)` wants.

## 4. `path` and the browser

The engine builds for `wasm32-unknown-unknown`, where there is no file system. So reading a path is
two functions with the same name, picked by the compiler:

```rust
#[cfg(not(target_arch = "wasm32"))]
fn read_wave_path(path: &str) -> Result<Vec<u8>, EngineError> { /* bounded read */ }

#[cfg(target_arch = "wasm32")]
fn read_wave_path(_path: &str) -> Result<Vec<u8>, EngineError> {
    Err(EngineError::InvalidParams("not supported yet: `path` in a browser; ...".into()))
}
```

The native one reads with `take(MAX + 1)` and checks the length, so a huge file costs an error, not
all the memory: the same pattern as `read_bounded_spiceinit`.

## 5. Where the hosts come in

- **Desktop:** the import dialog offers `.raw`, `.vcd` and `.fst`. A `.raw` file is still streamed
  and thinned (chapter 59). A VCD or FST file goes to `wave.load` with its `path`, through
  `FerroSchemUi::deliver_wave_path_to`.
- **Web:** the file input accepts all three; the bytes go to `wave.load` with the file's name, so
  the extension picks the reader.
- **Agents, MCP and the Python SDK** find `wave.load` in the command list like any other command.

## 6. Safety

Both readers come from FerroWave with their own size limits, and the FST reader is a patched copy
that returns an error wherever the original library stopped with a panic. `wave.load` adds one cap
for any format, `MAX_WAVE_FILE_BYTES` (512 MiB, 64 MiB in a browser), checked before decoding. A
damaged or cut-off file gives an error and leaves the results already loaded as they were; the
engine test `wave_load_reads_vcd_and_fst_into_the_same_digital_groups` checks that with half an FST
file.

## 7. Try it

```sh
cargo test -p ferroschem-engine wave_load
cargo run -p ferroschem-desktop   # Simulate > Import waveforms, pick a .vcd
```

The fixtures are in `crates/engine/tests/fixtures/digital/`: one run of a small counter under
Icarus Verilog, written both as VCD and as FST.
