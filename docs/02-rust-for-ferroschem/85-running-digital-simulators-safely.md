# Chapter 85: Running Digital Simulators Safely

Code: `crates/hdl/src/run.rs`, `crates/hdl/src/native/`, `crates/engine/src/simulation/hdl.rs`
and `hdl_run.rs`, `apps/ferroschem-cli/src/simulate/hdl_cmd.rs`.
Decision: [ADR 0024](../../plan/adr/0024-digital-and-mixed-signal-simulation.md).
Plan: digital and mixed-signal simulation (`plan/digital-sim.md` on the `plan/digital-sim` branch), phase 2.

Chapter 83 read Verilog and VHDL headers without running anything. This chapter starts the
simulators themselves: Icarus Verilog, Verilator and GHDL, found on the user's machine. A
testbench is a program, so a run is treated like a script: it gets a folder of its own, a time
limit, capped output, and no reach outside the project unless the user says the code is trusted.

## 1. A request is plain data

`HdlRequest` (`run.rs`) holds everything a run needs, and nothing that points at the disk:

```rust
pub struct HdlRequest {
    pub simulator: Simulator,
    pub files: Vec<HdlFile>,      // project-relative path and text
    pub sources: Vec<String>,     // which files to compile, in order
    pub top: Option<String>,
    pub dump: DumpFormat,         // Fst or Vcd
    pub end_time_ps: Option<u64>,
    pub timeout_ms: u64,
    pub trusted: bool,
    // include_dirs, defines, standards, max_dump_bytes
}
```

Because the files travel as text, the same request comes from a browser's IndexedDB, from a
project folder, or from a test. `validate()` checks it before anything starts: counts and sizes
against fixed caps, every path relative with no `..` and no part that starts with `-` (it would
read as an option), names that are identifiers, one language per run (Verilog with Icarus or
Verilator, VHDL with GHDL), and the top module not clashing with the runner's own module.

`run.rs` builds for `wasm32-unknown-unknown`. Only `native/` needs processes.

## 2. Refusing code that reaches out

Verilog can call `$system("...")`, read any file with `$readmemh`, or bind a C function through
DPI; VHDL can declare a foreign subprogram. `check_untrusted_code` (`run/safety.rs`) scans every
staged file, skipping comments and strings the way the lexer does, and refuses:

- `$system`, and a `"DPI-C"` or `"DPI"` import;
- a file task (`$fopen`, `$readmemh`, `$writememb`, `$dumpfile` ...) whose path is absolute,
  starts with `~` or a drive letter, or climbs with `..`;
- in VHDL, `attribute foreign`, a `VHPIDIRECT` string, or any string that leaves the run folder.

The message names the file and line, and says the run would go ahead if marked as trusted. Trust
is a parameter of the run, set by the person running it (`--trusted` on the command line), never
by the project file, since a downloaded project could otherwise vouch for itself. The engine also
keeps every `hdl.*` command but `hdl.sim.status` out of scripts, batches and the built-in
assistant, as it does for `verify.*`.

The scan is a guard against the common cases, not a proof; the folder, the limits and the
argument lists below are what hold when it misses something.

## 3. A folder per run, a process group per step

`Job` (`native.rs`) stages the files into a fresh temporary folder (`stage.rs`, removed when the
`RunDir` drops) and runs each step with `run_step` (`native/process.rs`):

- the program and its arguments are an argument list, never a shell line;
- on Unix the child starts in its own process group (`process_group(0)`), so a stop kills the
  simulator and anything it started, such as the program Verilator builds;
- one deadline covers every step of the run, checked every 25 ms with `try_wait`;
- a cancel flag (`AtomicBool`) is read on the same tick;
- the size of the waveform file is checked every fourth tick and the run is stopped when it
  passes the cap (256 MiB by default);
- output goes to a file and is read back capped at 2 MiB, with the command line echoed first.

A stopped run reports why in `stop` ("the time limit", "cancelled", "the waveform passed ...")
and returns no waveform, so a half-written dump is never loaded.

## 4. The runner writes its own dump

Each simulator dumps differently, and a testbench may not dump at all. FerroSchem adds a small
module of its own, `ferroschem_dump`, that opens `ferroschem_dump.fst` (or `.vcd`), dumps the
top's whole hierarchy and, when an end time is set, calls `$finish` then. Icarus elaborates it
as a second root (`-s tb -s ferroschem_dump`); Verilator takes one top, so the runner wraps the
testbench (`top top();`) and builds the wrapper. GHDL has `--fst=`, `--vcd=` and `--stop-time=`.

A testbench that calls `$dumpfile` itself wins with Icarus: the dump lands in its file name, in
FerroSchem's format. So `read_dump` takes the runner's file, or else the newest `.vcd` or `.fst`
in the run folder, and `DumpFormat::sniff` decides the format from the first bytes, not the name.

Runs supply a default timescale (`1ns/1ps`) for files that have none, through an Icarus command
file and Verilator's `--timescale`; without it, `#5` in Icarus means five seconds.

## 5. A cache keyed by content

Compiling is the slow part (Verilator builds a C++ program). `cache_key` (`stage.rs`) hashes,
with `sha256_hex` now shared from `ferroschem-core`, the simulator's version, every option and
every staged file, each part length-prefixed so `ab`+`c` and `a`+`bc` differ. Icarus caches the
`.vvp`, Verilator the built program. A cache write copies to a partial name and renames, so a
crash never leaves half a file under a valid key. The folder is `FERROSCHEM_HDL_CACHE`, or the
platform's cache folder.

## 6. Commands and the command line

The engine (`simulation/hdl.rs`, `hdl_run.rs`) turns this into commands:

| Command | What it does |
|---|---|
| `hdl.sources.list` | Each source with its modules, and which look like testbenches |
| `hdl.inspect` | One module's ports and parameters |
| `hdl.lint` | The simulator's own check, as diagnostics with file and line |
| `hdl.sim.prepare` | The run that would happen: simulator, top, files, limits |
| `hdl.sim.run` | Compile and run, then load the waveform as `wave.load` does |
| `hdl.sim.status` | Each simulator's version or why it cannot start, and the last run |

Sources come as `files` or, outside a browser, from `project_dir` through the `[digital]`
patterns. VHDL sources always go to GHDL; otherwise the parameter, then `[digital] simulator`,
then Icarus. The top is the parameter, then `default_testbench`, then the only module with no
ports. The host attaches the simulators with `Session::set_hdl_backends`; with none attached,
`hdl.lint` and `hdl.sim.run` are disabled and say where runs are possible.

The engine runs one command at a time, so a host that wants a Stop button takes
`Session::hdl_cancel_flag()` before the run and sets it from another thread; phase 3 adds the
button.

```sh
ferroschem-cli hdl sources --project .
ferroschem-cli hdl lint --top tb_counter
ferroschem-cli hdl sim --simulator verilator --end 2e-6 --log run.log
```

Exit codes follow the other checks: 0 clean, 1 an error, 2 problems in the design or a stopped
run.

## 7. Tests that skip what is missing

`crates/hdl/tests/runners.rs` and `crates/engine/tests/hdl_commands.rs` run the counter
testbench in Verilog and VHDL with each simulator found, check that a syntax error comes back
with its file and line, that an endless testbench stops at the time limit and a dump over the
cap stops, and that `$system` is refused until the run is trusted. A simulator that is not
installed is skipped with a note, so CI stays green without them.
