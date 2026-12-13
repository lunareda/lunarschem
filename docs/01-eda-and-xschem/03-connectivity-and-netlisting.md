# Connectivity Extraction and Netlisting

In Milestone M2 we turned schematic coordinates into pixels (`Scene2d`, SVG, PNG, `egui`).
In Milestone M3 we turn those exact same coordinates into **electrical circuits**.

A schematic is a 2D drawing of lines (`Wire`s) and symbols (`Instance`s). A **netlister**
discovers which pins are electrically connected so a simulator like `ngspice` can solve voltages
and currents.

---

## 1. Two Ways Things Connect in a Schematic

In FerroSchem (`crates/netlist/src/connect/connectivity.rs`) — matching xschem's rules in `netlist.c` —
two kinds of connection merge objects into a single **electrical net**:

### A. Physical (Spatial) Touching
1. **Wire–Wire (`wires_touch`):**
   Two wires connect if and only if an **endpoint** of one wire lies on the closed segment of the
   other wire (`point_on_segment`).
   - **Shared endpoints** (corner bends) connect.
   - **T-junctions** (one wire's endpoint lands in the middle of another wire) connect.
   - **`X`-crossings** (two wires cross interior-to-interior with no endpoint on the other segment)
     do **not** connect — they pass over each other like insulated bridges!
2. **Pin–Wire (`point_on_segment`):**
   A symbol's pin position (`pin.pos`) is stored in local symbol coordinates. For each placed
   `Instance`, we compute its world position with `ferroschem_core::transform_symbol_point`:
   - Apply horizontal mirror `flip` (`x -> -x`),
   - Apply clockwise quarter-turn `rot` (`0°`, `90°`, `180°`, `270°`),
   - Translate by `inst.pos`.
   If that world point lies anywhere on a wire segment — including **mid-wire**! — the pin joins
   that wire's net. Real xschem schematics such as `cmos_inv.sch` often attach `lab_pin.sym`
   or component pins directly onto the middle of an unbroken wire.
3. **Pin–Pin Abutment (`points_coincident`):**
   If two component pins land at the exact same world coordinate (within `COORD_EPSILON = 1e-4`),
   they connect directly even with zero wire between them.

### B. Virtual (Named) Merging
Physical touching creates connected "islands". Then **explicit net labels** merge disconnected
islands that share the same name:
- **Port symbols** (`type=ipin`, `type=opin`, `type=iopin`) name their pin from `lab=` and also
  record a sheet-level `PortInfo` (`In`, `Out`, `InOut`) for hierarchical `.subckt` netlisting.
- **Label symbols** (`type=label`, such as `lab_pin.sym`, `vdd.sym`, `gnd.sym`) name their pin
  from `inst.props["lab"]` or fall back to the symbol's `template` default (e.g. `gnd.sym` has
  `template="name=l1 lab=0"` and `global=ground`; `vdd.sym` has `lab=VDD` and `global=true`).
- **Wire `lab=` attributes** name a wire only when someone gave that name in FerroSchem. In a
  file last saved by xschem, `lab=` on a wire is a *note*: the name the net had when the file was
  saved. xschem works the names out again for every netlist and never reads the note. Reading it
  as a label shorted separate nets in two downloaded designs, because the notes were old. So such
  a file sets `Schematic::wire_labels_cached`, its notes name nothing, and a wire you label in
  FerroSchem gets `net_label=true` to tell the two apart. Names that begin with `#` (`#net1`)
  never count.
- **No-connect markers** (`type=noconn`) flag intentionally floating nets (`is_noconn = true`)
  for future ERC checks, while cosmetic/directive symbols (`type=logo`, `type=title`, 0-pin
  non-label symbols) are ignored (`SymbolRole::Ignored`).

---

## 2. Canonical Naming, Unnamed Nets, and Net Shorts

After both spatial and virtual merges finish:
- **Single label:** That label becomes the net's canonical name.
- **Zero labels:** The island gets a deterministic generated name (`net1`, `net2`, …) ordered
  by its earliest wire index (or earliest `(instance_index, pin_index)` if wire-less), skipping
  any `netN` already claimed by a user label.
- **Conflicting labels (a net short!):** Suppose `VDD` and `0` (`gnd.sym`) are accidentally wired
  together. Instead of crashing or silently dropping one name, `extract_connectivity` picks a
  deterministic canonical name by priority (`Port > Global/Ground > Label > WireLabel`, tie-broken
  lexicographically) and emits `ConnectivityDiagnostic::NetShort` listing all shorted labels.

## 3. Buses, Bus Taps, and Vectorized Instances

Real digital and mixed-signal schematics rarely draw 16 separate wires for a 16-bit data bus.
Instead, xschem and FerroSchem represent multi-bit bundles with **bus labels** (`crates/netlist/src/expand/bus.rs`):

- **Ranges & steps:** `DATA[15:0]` expands MSB-first to 16 scalar nets (`DATA[15], ..., DATA[0]`),
  `A[0:3]` expands LSB-first, and `A[7:0:2]` steps by 2 (`A[7], A[5], A[3], A[1]`).
- **No-bracket (`..`) ranges:** `DIN[15..0]` strips the square brackets (`DIN15, ..., DIN0`), and
  4-part ranges like `A[1..0..4..2]_B` repeat `[1, 0]` twice with offset `+4` and trailer `_B`
  (`A1_B, A0_B, A5_B, A4_B`).
- **Concatenation & multipliers:**
  - Comma lists concatenate signals: `CK , S1, ADD[3:0],ENAB` has width 7.
  - **Prefix `N * list`** repeats the whole bundle `N` times (`2*(A,B)` → `A, B, A, B`).
  - **Postfix `list * N`** repeats each bit `N` times in place (`(A,B)*2` → `A, A, B, B`).
- **Bus taps (`bus_tap.sym`):** A `type=bus_tap` symbol connects a wide bus wire (`bus` pin) to a
  narrower tapped wire (`tap` pin) **without** shorting them together in `DisjointSet`. Instead,
  if the tap has a slice like `lab=[7:4]` or `lab=0`, FerroSchem extracts the matching bus base
  name (e.g. `DATA[7:4]` from `DATA[15:0]`, or `DIN0` from `DIN[15..0]`) and labels the tap net.
- **Vectorized instances:** Placing `res.sym` with `name=R5[3:0]` creates 4 parallel resistors.
  `map_pin_bus_to_instances` distributes the connected net bundle 1-to-1 across the expanded
  instances (`R5[3]` → `DATA[7]`, …, `R5[0]` → `DATA[4]`) or broadcasts a scalar net like `0`.

In Phase 3, we will combine `ConnectivityGraph` and bus expansion to emit flat and hierarchical
SPICE netlists.

---

## 4. Flat & Hierarchical SPICE Netlisting

With `ConnectivityGraph` and `expand_label` in place, emitting a SPICE simulation deck
(`crates/netlist/src/spice_out/spice_format.rs` and `crates/netlist/src/spice_out/spice.rs`) is a deterministic
translation over each placed `Instance`:

- **Device `format=` templates:** Every SPICE-netlistable symbol carries a `format=` string
  such as `@name @pinlist @value m=@m` (`res.sym`) or `@spiceprefix@name @pinlist @model w=@w l=@l @extra m=@m`
  (`pmos4.sym`). FerroSchem expands:
  - `@name` (vectorized if `name=R5[3:0]`, emitting 4 scalar SPICE cards),
  - `@pinlist` (connected nets in symbol pin order, skipping `spice_ignore` pins). When every
    pin has a `sim_pinnumber`, that number gives the order. When the cell comes from an included
    file, the file gives it,
  - `@@<pin>` / `@#<idx>` / `@#<idx>:<attr>` for single-pin references,
  - `@savecurrent` (`\n.save I(<name>)` when `savecurrent=true`, e.g. on `ammeter.sym`),
  - `@<prop>` looking up `instance.props` → `symbol template` defaults → `symbol.props`.
- **Skipped & directive symbols:** Symbols with `spice_ignore=true` (like `title.sym`), label/tap
  markers, and `type=netlist_commands` (`code.sym`) are separated from circuit elements; user
  SPICE code blocks are placed cleanly at `header`, body, or `end` positions (`only_toplevel=true`
  blocks stay out of `.subckt` bodies).
  Inside a value or a code block only known names are tokens. `@m1[id]` in a `.save` line belongs
  to the simulator, so it stays as it is.
- **Parts without pins:** a symbol with a `format=` is printed even when it has no pins. The
  inductor coupling `K1 L1 L2 0.9` is one.
- **A sheet as its own symbol:** `C {amp.sch} ...` places a sheet directly. Its ports become the
  pins. When `amp.sym` exists too, the pins follow the order of the symbol, because both kinds of
  instance call the same `.subckt`.
- **Globals & hierarchy:** Any net tagged `global=true` (such as `VDD`, excluding ground `"0"`)
  is emitted in `.global ...`. Non-primitive `type=subcircuit` instances emit their `.subckt`
  definition once (depth- and cycle-guarded via `MAX_SUBCKT_DEPTH = 32`) using `resolve_subcircuit_sheet`.
