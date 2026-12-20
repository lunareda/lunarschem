# Plan: A Readable Layout View (FerroLayout visual track)

Status: **Proposal (2026-12-20)**, feasibility study only, nothing built yet. Work lands in
`ferro-eda/ferrolayout` after the split (see [ferrolayout-plan.md](./ferrolayout-plan.md)); estimates
are in agent hours.

## 1. Why the view is hard to read

A small standard cell (`sky130_fd_sc_hd__lpflow_isobufsrc_16`) has about 20 layers, but only about 7
of them carry current: diffusion, poly, local interconnect, metal 1 and the contacts and vias between
them. The others are wells, implants, threshold-adjust layers, area markers, the cell boundary, and
pin, label and net purposes that repeat the metal shapes. That part is the real data.

The rest comes from how we draw it today:
- The PDK's `.lyp` turns on 413 of its 429 layers. We show all of them, with the same treatment.
- Every layer gets a stippled fill at alpha about 180 plus an outline. With 5 to 8 layers on top of
  each other, alpha blending turns into brown and purple mud. No colour means anything any more.
- Wells and implants cover the whole cell, so they tint everything.
- Pin and label purposes are painted again on top of their metal.
- The drawing order is the `.lyp` order, not the physical stack.
- Labels are fixed 11 px monospace text and overlap at most zooms.

Magic's own view and Electric VLSI's are easier to read because they **know the technology**: what
each layer is, what it connects to, and what to leave out. They then draw a chosen set with
conventions per role. That knowledge is what we are missing; the renderer itself is fine.

## 2. Ideas, ranked by value per cost

### A. Technology profile (the foundation)
A small data file per PDK, in the core crate and wasm-safe, holding:
- a **role** for each layer: well, diffusion, implant, poly, contact, metal N, via N, marker, pin,
  label, boundary;
- the **stack**: z and thickness of each conducting layer;
- **connectivity**: which layers each via or contact joins;
- an optional **palette** designed per role.

Ship profiles for sky130A, gf180mcu and ihp-sg13g2. For other PDKs, fall back to guessing from layer
names and `.lyp` names (`met1`, `via2`, `*.pin`, `*.label`, `nwell`, `areaid`).
Everything below depends on this. **About 3-4 h. Low risk.**

### B. A "Clean" display mode, made the default
Draw each layer by its role, not its `.lyp` entry:
- **Conductors:** a light solid fill with a crisp outline, drawn bottom to top in physical order.
- **Contacts and vias:** small solid squares with an X, the classic convention.
- **Wells, implants and markers:** outline only and dashed, or hidden behind an "Implants" switch.
- **Pin and label purposes:** shown as labels, not filled again.
- **Labels:** sized to the zoom, and hidden where they would collide.

Presets: **Clean** · **Routing** (metals and vias) · **Devices** (diffusion, poly, implants) ·
**PDK** (today's raw `.lyp` look).
**About 4-6 h. Low risk. Works the same on desktop, web and phone.**

### C. Focus and solo
- Hovering a layer in the list dims every other layer to about 15%.
- A solo button shows one layer alone.
- **Metal N focus:** metal N at full strength, the vias above and below it at half, everything else
  faint.

**About 2 h. Low risk.** For the cost, this is the biggest gain in readability.

### D. Net highlight (trace a net)
Click a shape and the view follows every shape it touches on connected layers, using the profile's
connectivity and the existing `SpatialIndex`. It highlights the net, dims the rest and names it from
the labels on it.
- **Limits:** only Manhattan shapes at first, flattened only inside the visible region, with a cap on
  shapes visited.
- **Payoff:** this is also the groundwork for cross-probing between schematic and layout (Phase 3
  v0.2).

**About 6-8 h. Medium risk:** the hard part is flattening the hierarchy within the limits.

### E. Device marks
Where poly crosses diffusion there is a transistor gate. Mark it, and on hover show W/L and whether it
is NMOS or PMOS (taken from the implant or well). Rectangle intersection covers almost every standard
cell. **About 3-4 h. Low to medium risk.**

### F. Cross-section (2.5D slice)
Draw a line across the layout; a side panel shows the vertical slice through the stack, each layer at
its z and thickness from the profile. It is plain 2D painting in egui, so it works on web and phones.
It is cheap, and it teaches well (it shows why via enclosure and spacing rules exist).
**About 3-4 h. Low risk.**

### G. 2.5D and 3D view
- **What already exists:** polygons are triangulated (`tess.rs`). Extrusion adds top and bottom caps
  plus side walls from the outlines.
- **Constraint:** the egui painter has no depth buffer, and a custom GL callback goes through `glow`,
  whose calls are all `unsafe`. The workspace has `unsafe_code = "forbid"`, so that route is closed.
- **Stage 1, the 2.5D "exploded stack":**
  - Draw each layer as a flat sheet at its z, with a tilting and rotating camera and a slider that
    spreads the layers apart.
  - Sheets at different heights never cut through each other, so painting them back to front (by z,
    then by depth) is exact, with no depth buffer needed.
  - Optional side walls give a solid look for small regions.
  - Pure egui painter, no `unsafe`, works on web and phones (two-finger orbit).
  - Capped at about 50k polygons, inside the current view region.
  - **About 8-10 h. Medium risk.**
- **Stage 2, true 3D (only if Stage 1 is not enough):**
  - Switch eframe from `glow` to `wgpu`; `egui_wgpu::CallbackTrait` is safe Rust. That gives a depth
    buffer, lighting, instancing of repeated cells, and an "x-ray" mode.
  - This changes the renderer for all of FerroSchem and FerroLayout (WebGPU or WebGL2 on the web), so
    it needs an ADR and a full desktop, web and phone pass.
  - **About 15-25 h. High risk.**

### H. Overlap colours instead of alpha mud
Electric VLSI's idea: each main layer owns a bit, and every combination of overlapping layers gets a
designed colour from a table, instead of a blend.
- It needs a render pass per pixel (draw layer bits, then look up the colour), so it needs the same
  GPU route as G Stage 2. It is out of reach until then.
- B and C remove most of the mud without it.

## 3. Feasibility summary

| Item | Value | Cost (h) | Risk | Web/phone | Needs |
|---|---|---|---|---|---|
| A Technology profile | foundation | 3-4 | low | yes | – |
| B Clean mode + presets | high | 4-6 | low | yes | A |
| C Focus / solo | high | 2 | low | yes | – (better with A) |
| F Cross-section | medium-high | 3-4 | low | yes | A |
| E Device marks | medium | 3-4 | low-med | yes | A |
| D Net highlight | very high | 6-8 | medium | yes | A |
| G1 2.5D exploded stack | high (wow, teaching) | 8-10 | medium | yes | A |
| G2 True 3D (wgpu) | medium | 15-25 | high | WebGPU/WebGL2 | ADR, renderer switch |
| H Overlap colour table | medium | with G2 | high | – | G2 |

## 4. Proposed order
1. **v0.1.x, "readable by default":** C, A, B (about 10-12 h). Cheap enough to land soon after the
   split.
2. **v0.2:** F, E, D. D goes alongside the cross-probing already planned for v0.2.
3. **v0.2/v0.3:** G1 (2.5D).
4. **Later, decided by an ADR:** whether to move to `wgpu`, which would bring G2 and H.

## 5. Open questions
- Which PDK profile comes first? sky130A has the most users; ihp-sg13g2 is the newest.
- Is the Clean mode the default for everyone, or only when a profile is found?
- How far should the 3D work go before the renderer is switched to `wgpu`?
