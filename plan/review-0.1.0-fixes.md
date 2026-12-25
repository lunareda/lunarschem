# Fixes from the review of FerroSchem before `v0.1.0`

Every claim of the outside review of `934ed76` was checked in the code before anything was changed. Numbers are those of the review.
**V** valid and fixed, **P** partly valid (what was wrong is fixed), **N** not valid or no fix wanted, with the reason.

## Tier 1: lost or changed work

| No. | | What was found, and what was done |
|---|---|---|
| 1.1 | V | The second kept version of a file opens as a design of its own, `amp (recovered).sch` |
| 1.2 | V | A record is never written larger than what is read back. Unsaved work comes first, and what has no room is not reported as saved |
| 1.3 | V | Nets inside get names that nothing else has. The check compares them by themselves, not by their new names |
| 1.4 | V | A step also records the cells it took away, and symbols it edited |
| 1.5 | V | Scripts, batches and dry runs share one snapshot (`Before`), with the library in it |
| 1.6 | V | As 1.1, for Verilog and VHDL |
| 1.7 | V | Undo, find and focus belong to the side they were asked in |
| 1.8 | V | A changed source gets its tab, also beyond the 32 that can be opened by hand |
| 1.9 | V | An assistant's turn works on the document it was asked about. Without it the answer is dropped, with a message |
| 1.10 | V | Kind of document, names without an ending, edited properties, property names. Moved and hidden labels are kept as `ferroschem_labels`, which xschem ignores |
| 1.11 | V | Renaming also moves the files of subcircuit sheets, compares paths as paths, and names the top sheet |

## Tier 2: security ([ADR 0043](./adr/0043-what-others-files-and-assistants-may-do.md))

| No. | | What was found, and what was done |
|---|---|---|
| 2.1 to 2.3 | V | One list of what an assistant may use, for calls, batches, proposals and scripts (`changes/assistant.rs`) |
| 2.4 | V | Tcl in a sheet or project file reads the project, its libraries and the PDK only, and no variables that hold secrets |
| 2.5 | V | A list of allowed ngspice commands, also for files sent along or included |
| 2.6 | V | Names, defines and code are checked before a block of an untrusted workspace is built |
| 2.7 | V | All seven |

## Tier 3

| No. | | What was found, and what was done |
|---|---|---|
| 3.1 | V | Output paths with spaces and quotes work, tried with ngspice 47 |
| 3.2 | V | All four, and nested `.subckt`, `Q=`, local `.param` and `.model` |
| 3.3 | V | An included file without a last line end gets one |
| 3.4 | V | All five |
| 3.5 | V | All four. The cocotb run with GHDL could not be tried here |
| 3.6 | V | A thread for each client with 10 s to sign in; simulations, checks and digital runs asked for over the control channel run beside the window. The three Tcl crashes |

## Medium and low

| No. | | What was found, and what was done |
|---|---|---|
| M1 to M5, M7 | V | |
| M6 | P | Shortcuts no longer act behind a dialog. The claim about a click and a key in the same frame was not reproduced, and nothing was changed for it |
| M8 | V | |
| M9 | P | The circuit was right before (`.GLOBAL` holds for the whole netlist). The new sheet has its supply symbol now, so it is right by itself too |
| M10 to M13 | V | |
| M14 | P | All but one: ngspice has no process group of its own, on purpose. It starts no others, and Ctrl+C on the command line must end it |
| M15 | V | All seven. The VHDL standard for GHDL blocks could not be tried here. A width was missing only on modules that no file has |
| M16 | V | |
| Low | P | Fixed, but for two. A failed restart after an update does not bring the old version back: the new one is in place, and the message says so. Tab and Enter on Discard is what a keyboard is for |

## Found on the way, not in the review
- The flat netlist joined the net `mid` of `x1` with a net `x1_mid` of the sheet above.
- With two sources side by side, a jump to a line of the other one put the cursor in the wrong one.
- ngspice runs lines that start with `*#`, which look like comments, in decks and in included files.
- The steps of `layout.batch` were not checked for assistants, and `doc.sheets.mark_saved` was free for them.
- `sch.prop.set` had no way to change the words of a text.
- A simulation, check or testbench that the built-in assistant started held the window until its end. It runs beside the window now,
  and Stop ends its program. Closing the app also ends the programs that the control channel started, but for layout checks.
- `cargo xtask web` staged an older build when `CARGO_TARGET_DIR` was set.

## Checked
- All tests, clippy, and the layer, name and component checks; the ten testbenches of `ferroschem-examples`, in a copy.
- On screen in the web app: a new property with Enter, the canvas menu after an undo, the Subcircuit dialog, undo, a simulation.
- In the running macOS app over its control channel: other commands during a long simulation, a silent client, `.meas` with a
  temporary folder that has a space and a quote in its name, a library with a hidden command.
- On screen in the macOS app: new and changed properties with Enter, the Subcircuit dialog, Dissolve Subcircuit and its undo, two
  versions of one file recovered after both windows were killed, Close All Tabs with a design that had no file yet, renaming a Verilog
  module and running its testbench, and a simulation of the assistant: the window went on, Stop and quitting ended ngspice.

## Not checked
- GHDL and cocotb (not installed), Windows and Linux.
