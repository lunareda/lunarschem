# Connectivity Extraction and Netlisting

In Milestone M2 we turned schematic coordinates into pixels (`Scene2d`, SVG, PNG, `egui`).
In Milestone M3 we turn those exact same coordinates into **electrical circuits**.

A schematic is a 2D drawing of lines (`Wire`s) and symbols (`Instance`s). A **netlister**
discovers which pins are electrically connected so a simulator like `ngspice` can solve voltages
and currents.

---

## 1. Two Ways Things Connect in a Schematic

In FerroSchem (`crates/netlist/src/connectivity.rs`) — matching xschem's rules in `netlist.c` —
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
- **Wire `lab=` attributes** also name wires — **except** names beginning with `#` (such as
  `lab=#net1` cached by xschem on save). Those `#`-prefixed names are treated as unnamed so
  stale auto-names never silently short two nets together if a schematic is edited!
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

In upcoming M3 phases, we will build **Bus/Label Expansion** (`A[3:0]`, `4*VDD`) and the
**Flat & Hierarchical SPICE Netlister** directly on top of `ConnectivityGraph`.
