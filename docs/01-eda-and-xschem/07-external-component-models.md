# 07: External Component Models

A PDK describes the transistors of one chip process. A board, or a chip that talks to parts on a
board, also needs general parts: op-amps, diodes, transistors, power transistors, regulators and
voltage references. Their behaviour comes as **SPICE models** written by the part's maker or by
someone who measured it.

## 1. The two kinds of model

| Kind | Looks like | Used for |
|---|---|---|
| `.model` card | `.model D1N4148 D(IS=4n N=1.9 RS=0.6 ...)` | Parts the simulator already knows: diodes, bipolar transistors, MOSFETs, JFETs. The card only sets numbers. |
| `.subckt` | `.subckt OPAMP INP INN VCC VEE OUT` ... `.ends` | Anything else. A small circuit of sources, resistors and simpler devices that behaves like the part on its pins. |

An op-amp model is usually a **macro model**: not the real transistors inside, but a few blocks
that copy what the data sheet promises, such as the gain, the bandwidth, how fast the output can
move (slew rate), how close it gets to the supply rails and how much current it can give.

## 2. Why a file from the web does not just work

- **Dialects.** Models are written for many simulators. Some use `IF(a, b, c)` where ngspice wants
  `a ? b : c`, or functions ngspice does not have. FerroSchem rewrites what it can when you import
  the file. A rewrite that gives the same numbers is applied at once; one that changes behaviour a
  little (a hard switch for a smooth one) waits for your okay; one with no faithful rewrite stops
  the import and names the line.
- **Safety.** A model file is someone else's text inside your run. FerroSchem refuses files that
  hold run commands (`.control`), shell commands, compiled code or includes that reach outside the
  model's folder. Encrypted models cannot run in ngspice at all, and FerroSchem says so.
- **Pins.** A `.subckt` lists its pins in an order only the comment above it explains. FerroSchem
  reads the names and comments to guess which pin is which and shows the guess before it draws a
  symbol.
- **PDK neighbours.** A vendor `.model nmos` would clash with the PDK's own `nmos`, and switching
  the PDK corner must not touch the board model. Imported names get a short prefix and the model
  text is kept apart from corner switching.

## 3. Importing a model

Import Model File, in the Edit menu with the other parts tools or from command search, opens a
model file (`.lib`, `.mod`, `.cir`, `.sp` and the like) or a zip of them. The dialog
shows each model with its guessed part kind, the changes needed, anything refused and the license.
Test runs a small circuit for one model:

| Part | Test circuit | Passes when |
|---|---|---|
| Op-amp | voltage follower | the output follows the input |
| Diode | forward sweep | current rises like a diode's |
| Transistor | transfer sweep | it turns on and off |
| Regulator | load step | the output stays near its set value |
| Reference | line sweep | the reference stays put as the supply moves |
| Comparator | ramp | the output switches once |

A failed test says why in plain words, for example a model the file needs but does not hold.
The desktop app tests with the ngspice installed on the computer. If there is none, the dialog
says so and lists the install steps for your system (a package manager command on macOS and
Linux, the download page and the `Path` setting on Windows). If ngspice is installed somewhere
unusual, set `NGSPICE_BIN` to its full path. You can import a model without testing it.
Import makes a symbol for each picked model and puts it in the **downloaded** library, with a note
of where the file came from, when, and under which terms.

## 4. Licenses

| Class | Meaning | What FerroSchem does |
|---|---|---|
| Open (GPL, MIT, Apache, ...) | may be shared | may be shipped, tested and committed |
| Maker's terms | may be used, not shared | stays on your machine |
| Unknown | no terms found | treated like maker's terms |

## 5. Files that include other files

Model files rarely stand alone. A maker's file may say `.include common.lib` or
`.lib models.lib typical`, which tells the simulator to read another file at that point. This keeps
shared parts, such as a common set of transistor models, in one place.

When you import a model, FerroSchem follows these lines. It looks first in the zip or folder the
model came from, then in files you add, then in the folders of your schematic, your workspace and
your project. If a file is anywhere else on your computer, the Import dialog lists it and offers
**Allow Reading** (read that one file) or **Add File** (pick it yourself). On the web there are no
paths, so you always pick the file. Each file gets the same safety check as the model, and the
text is copied into the imported part. The part then works after a restart, and in the web app,
without the original files. If an include cannot be found or is refused, the import stops and
names it. Web addresses are never fetched: download the file and add it.

Your own simulation decks are different. A `.include` you wrote runs wherever it points, as it
does in ngspice. But if the path is outside your project folder, FerroSchem shows a warning. The
simulation still runs on your machine. The file is not part of the project, so a colleague who
opens the project, or the web app, will not have it. Move the file into the project folder, or
use a relative path inside it, to fix the warning.

## 6. The starter library

FerroSchem ships a small **starter** library of its own general models, written from typical data
sheet values: small-signal, rectifier and Schottky diodes, a 5.1 V zener, an NPN and a PNP, a small
N-channel MOSFET, a P-channel MOSFET, a power N-channel MOSFET, a general op-amp, a dual-supply
low-power op-amp, a fast op-amp with JFET-like inputs, a rail-to-rail op-amp, an adjustable and a
fixed 5 V regulator, and a 2.5 V shunt reference. They need no download and work on the web.

They are typical parts, not copies of one maker's part. A tested circuit built with them
(an active filter, an amplifier, a Wien oscillator, a buck converter, regulators) lands within a
few percent of the textbook numbers.
