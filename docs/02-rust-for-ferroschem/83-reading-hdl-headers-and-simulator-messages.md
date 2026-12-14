# Chapter 83: Reading HDL Headers and Simulator Messages

Code: `crates/hdl`. Decision: [ADR 0024](../../plan/adr/0024-digital-and-mixed-signal-simulation.md).
Plan: digital and mixed-signal simulation (`plan/digital-sim.md` on the `plan/digital-sim` branch), phases 0 and 1.

FerroSchem does not compile Verilog or VHDL; Icarus Verilog, Verilator and GHDL do. What it needs
is smaller: the **header** of each module (its name, parameters and pins, so it can draw a symbol
and wire converters), and the simulator's **messages** in a shape the UI can list. Both readers
build for `wasm32-unknown-unknown`, so the browser gets them too.

## 1. Read only what a header needs

`read_verilog_modules` (`verilog.rs`) runs in two steps. `preprocess_and_lex` (`verilog_pre.rs`)
removes comments, follows `` `ifdef `` branches, expands object-like `` `define `` macros and
splices in `` `include `` files through a caller's closure:

```rust
pub type IncludeResolver<'a> = &'a dyn Fn(&str) -> Option<String>;
```

The crate never touches the file system. The desktop passes a closure that reads files inside the
project; the browser passes one that reads IndexedDB; a test passes one that returns a string.

The reader then walks tokens, looking only for `module` ... `endmodule`. It reads both header
styles, the ANSI one (`input wire [3:0] a`) and the older one where the port list holds names and
the body declares them, and skips `function` and `task` bodies so their `input` lines are not
taken for ports. Anything a header reader cannot place on a symbol (interface ports, named port
expressions, arrays of ports) is an error with a line number, not a guess.

## 2. Widths are small expressions

`[WIDTH-1:0]` and `[$clog2(N):0]` need arithmetic. `eval_int` (`expr.rs`) is a recursive descent
parser over `+ - * / % ** << >>`, sized literals such as `4'd10` and `$clog2`. Every step uses
`checked_*`, so `2**80` is `None` rather than a wrapped number. Names are looked up through a
closure, and a parameter whose default names another parameter builds a nested lookup, at most
16 deep, so `A = B`, `B = A` ends instead of looping. If a width cannot be worked out, the port
keeps the range text and has no width; the user sees the text.

VHDL (`vhdl.rs`) is the same idea with its own lexer: `--` comments, `'0'` character literals and
`\extended\` names. `std_logic` is one pin; `std_logic_vector(W - 1 downto 0)` is a bus with
`downto` or `to`; `buffer` reads as an output; names compare without case.

## 3. Hostile input has a ceiling

A project file can come from anywhere. The readers stop at fixed caps and return
`HdlError::TooLarge`: 16 MiB per file, 32 MiB with its includes, includes 8 deep, 256 macro
expansions per line, 4,096 ports, 1,024 parameters, 10,000 modules. Recursion in the expression
parser is limited to 64 levels, so a line of a thousand `(` returns `None` instead of overflowing
the stack.

## 4. One shape for three simulators

Each simulator words its messages its own way:

```text
bad.v:2: error: Syntax error in continuous assignment        (Icarus Verilog)
%Warning-WIDTHTRUNC: warn.v:2:12: Operator ASSIGNW expects ... (Verilator)
bad.vhd:1:32:error: missing ";" at end of port clause         (GHDL)
tb_counter.vhd:26:5:@112ns:(report note): done                (GHDL at run time)
```

`parse_diagnostics` (`diag.rs`) turns each into a `Diagnostic { file, line, column, severity,
message, code }`. The file name is found by its HDL extension, not by the first colon, so
`C:\work\a.v:3:` keeps its drive letter. Lines that are not messages (the echoed source line, the
caret under it, "Exiting due to 2 warning(s)") are skipped, and a log keeps at most 1,000
messages. The tests run on logs captured from the real tools, so a change in wording shows up as
a failing test, not as a silent empty list.

## 5. Settings as text

`[digital]` in `ferroschem.toml` (`crates/script/src/config/digital.rs`) holds the simulator,
standards, sources, defines and logic families. Values such as `supply = 1.8` or `rise = "50p"`
are kept as text through a small deserializer that takes a TOML string or number. That keeps the
whole `ProjectConfig` comparable with `==` (floats are not `Eq`), and one place, the converter
code in phase 5, reads SPICE values with their suffixes.

## 6. What the tool check found

Phase 0 ran every route on Linux before any runner was written; the details are in the plan.
The two findings that change code: a converter with separate low and high thresholds lets a slow
clock pass through an unknown value, which Icarus counts as an extra edge, so generated
converters use one threshold by default; and Icarus needs a `` `timescale `` in co-simulation, so
runs supply one when the sources have none.
