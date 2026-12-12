# 41. SPICE `.option savecurrents` & Multimodal Schematic Probing (`Probe [P]`)

Voltage waveforms on wires tell only half the story during circuit debug. You also want to clamp a resistor or transistor pin for branch current, drag between two nets for a differential drop, and `Alt+Click` a component for instantaneous power dissipation ($P = V \cdot I$). In this phase (**M8 Phase 4B.3**), FerroSchem connects schematic geometry, `ngspice` current saving, and FerroWave's expression engine end-to-end.

---

## 1. EDA / SPICE Concept: `.option savecurrents` & Sign Conventions

By default, `ngspice` only writes node voltages (`v(net)`) and currents through **independent voltage sources** (`i(v1)`) and **inductors** (`i(l1)`) into the `.raw` file. Passive resistors (`R1`), capacitors (`C1`), diodes (`D1`), BJTs (`Q1`), and MOSFETs (`M1`) have no saved current vectors unless `.option savecurrents` is included in the deck.

With `.option savecurrents`, `ngspice` saves additional branch vectors using device-attribute names:

| Schematic Probe | `ngspice` `.raw` Vector | Device Type |
|---|---|---|
| `i(r1)` / `i(c1)` / `i(l1)` | `i(@r1[i])`, `i(@c1[i])`, `i(@l1[i])` | Passives (from Pin 1 → Pin 2) |
| `i(d1)` | `i(@d1[id])` | Diodes (Anode → Cathode) |
| `i(q1:c)`, `i(q1:b)`, `i(q1:e)` | `i(@q1[ic])`, `i(@q1[ib])`, `i(@q1[ie])` | BJT terminals (into device) |
| `i(m1:d)`, `i(m1:g)`, `i(m1:s)` | `i(@m1[id])`, `i(@m1[ig])`, `i(@m1[is])` | MOSFET terminals (into device) |

Because `ngspice` omits reference ground `0` from `.raw` files, FerroWave also resolves `v(0)` and `v(gnd)` to an all-zero `"V"` vector so differential and ground-referenced power expressions such as `(v(out) - v(0)) * i(r1)` always evaluate cleanly.

---

## 2. Architecture: Resolving Gestures in `canvas/probe.rs`

To keep `crates/ui-egui/src/canvas/mod.rs` focused and well within file-size limits, all `Probe [P]` hit resolution and overlay painting live in [`canvas/probe.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/canvas/probe.rs):

1. **`ProbeTarget` (Hover State):**
   - `Voltage { net }` — hovering a wire, net label, or single-pin symbol (`vdd`, `gnd`, port) highlights the net wires in amber (`V(net)`).
   - `CurrentDevice { instance_idx, name, from_world, to_world, center_world }` — hovering a 2-terminal electrical part (`R`, `C`, `L`, `D`, `V`, `I`) draws an emerald current clamp ring plus a directional arrow from Pin 1 → Pin 2 (`I(name)`).
   - `CurrentPin { instance_idx, name, pin_name, pin_world, body_center }` — hovering near a pin of a 3+ terminal part (`M1`, `Q1`, `U1`) draws a compact clamp ring around the pin with an arrow pointing into the device body (`I(name:pin)`).
   - `PowerDevice { instance_idx, name, center_world, expr, label }` — holding `Alt` over an electrical component displays a coral-rose `P(name)` overlay and synthesizes `(v(a) - v(b)) * i(dev)` (or summed $\sum V_k I_k$ for multi-terminal devices).
2. **`ProbeDiffDrag` (Differential Net → Net Drag):**
   - Starting a primary drag on a net anchors `+` (`net_a`) and tracks the pointer to `-` (`net_b`), rendering live dual-net wire highlights and a dashed lead. Releasing on a second net emits `ProbeRequest::Differential { net_a, net_b, new_pane }`.
3. **`ProbeRequest` Dispatch (`sim/panel.rs`):**
   - [`FerroSchemUi::handle_probe_request`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/sim/panel.rs#L502) handles all four variants uniformly: validating expressions with `resolve_trace_signal`, queueing probes onto `pending_probes` if no `.raw` dataset exists yet, toggling the labeled trace into the active/new pane, and surfacing actionable guidance if `save_currents` was turned off.
