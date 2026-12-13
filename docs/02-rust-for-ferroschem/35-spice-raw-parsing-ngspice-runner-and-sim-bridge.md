# 35. SPICE `.raw` Parsing, Native `ngspice` Runner, and Defense-in-Depth `sim-bridge`

> **Where this code lives now:** the waveform crates moved to their own repository, `ferro-eda/ferrowave`, and FerroSchem uses them as a git dependency pinned to a release tag ([chapter 77](./77-ferrowave-as-a-pinned-git-dependency.md)). File paths below are as they were when this chapter was written. In FerroWave, `crates/waveform` is `crates/ferrowave` and the viewer widget is `crates/ferrowave-egui`, each with its files grouped into folders.

> **Phase Covered:** M8 — Teaching Phase 2 (`crates/sim`, `L2 engine` `sim.*`, `crates/mcp` image blocks, `ferroschem-cli sim` & `sim-bridge`)

This chapter explains how FerroSchem closes the **schematic → SPICE netlist → `ngspice` execution → `.raw` waveform → measurement/plot** loop cleanly across both native CLI/MCP and future Web hosts.

---

## 1. Keeping `L1 crates/sim` Layer-Pure (`L1 -> L0` Only)

`cargo xtask layers` forbids `L1 -> L1` crate dependencies (`dep_layer >= layer`). Because `crates/netlist` is already `L1`, `crates/sim` sits alongside it at `L1` and depends **only** on `L0` (`ferroschem-waveform`):

```text
L0: core, waveform
L1: format, netlist, render, sim   (crates/sim -> crates/waveform only)
L2: engine                         (generates SPICE via netlist, prepares/runs via sim)
```

This keeps `crates/sim` reusable for standalone `.cir`/`.spice` decks without pulling in schematic parsing or connectivity extraction.

---

## 2. Hostile-Input-Safe Binary + ASCII `.raw` Parsing

`ngspice` `.raw` files can contain multiple concatenated plots (for example, `.ac` + `.op` + `.tran` from a single run) in either IEEE-754 little-endian **Binary** or **ASCII** (`Values:`) format.

In `crates/sim/src/raw.rs`:

1. **Byte-slice header scanning:** Binary `.raw` files mix UTF-8 ASCII headers with raw binary floats. Converting the entire buffer with `std::str::from_utf8` would fail immediately on the binary payload. Instead, `read_line_bytes` scans `\n` delimiters on `&[u8]` until `Binary:` or `Values:` is reached, decoding only header lines as UTF-8.
2. **Checked pre-allocation bounds:** Before allocating column `Vec`s, `parse_header` enforces `1 <= nvars <= MAX_SIGNALS_PER_PLOT` and `npts <= MAX_POINTS_PER_SIGNAL`, and `parse_binary_payload` uses `checked_mul` and `checked_add` to guard against 32/64-bit integer overflow on crafted headers.
3. **Real-world `ngspice-47` header quirks:**
   - Variable lines can carry trailing attributes such as `\t0\tfrequency\tfrequency\tgrid=3`. Checking for `grid=3` or `SignalKind::Frequency` automatically sets `Plot::default_x_scale = ScaleMode::Log10`.
   - Operating-point (`.op`) plots have `No. Points: 1` and **no** time/frequency axis — variable `0` is a real node voltage (`v(in)`). `sim.op.summary` therefore iterates **all** signals starting at index `0`.

---

## 3. Universal Deck Safety Guard & `.control` Sanitization

`ngspice` `.control ... .endc` blocks can normally invoke OS commands (`shell`, `system`, `!`, `pipe`). Because FerroSchem executes simulations from CLI, MCP, BYOA Assistant tool calls, and the `sim-bridge` HTTP endpoint:

- **`validate_deck_safety(deck)`** runs in **both** `prepare_deck` and `NativeNgspiceBackend::run`, hard-rejecting NUL bytes, oversized decks (`> 2 MiB`), and any `.control` statement invoking `shell`, `system`, `!`, `pipe`, `codeload`, `cshell`, or backticks (`SimError::UnsafeDeck`).
- **`prepare_deck(netlist, &AnalysisConfig)`** supports `Auto` (promoting safe `.control` analyses such as `ac`/`tran`/`op` to batch dot-cards while stripping interactive `plot`/`write`/`quit` with `PrepareDiagnostic` warnings) as well as Quick-Sim override modes (`Op`, `Dc`, `Ac`, `Tran`, `Custom`).

---

## 4. Deadlock-Free Subprocess Execution (`#[cfg(not(target_arch = "wasm32"))]`)

A classic systems bug when wrapping a subprocess with a timeout is calling `child.try_wait()` before draining `stdout` and `stderr`: if the child writes more than the OS pipe buffer (~64 KiB), it blocks forever waiting for the parent to read!

In `crates/sim/src/native.rs`, `NativeNgspiceBackend::run`:

1. Spawns `ngspice -n -b -r <out.raw> <deck.cir>` inside an RAII `TempRunDir` (automatically deleted on `Drop`, even on early error return).
2. Immediately spawns two helper threads running `read_bounded_pipe` (capturing up to `MAX_LOG_BYTES / 2` per stream while draining any excess) **before** entering the `try_wait()` timeout loop.
3. Kills and reaps the child if `started.elapsed() >= timeout`, and reads `out.raw` with `File::take(max_raw_bytes + 1)` so an unexpectedly huge `.raw` file returns `SimError::LimitExceeded` instead of exhausting RAM.

---

## 5. Hybrid `SimBackend` + Non-Mutating `stale` Tracking in `L2 engine`

- `Session` holds `Option<Box<dyn SimBackend>>` alongside `sim_config`, `sim_dataset`, and `sim_document_revision`.
- Native hosts (`ferroschem-cli exec`, `mcp`, `sim`) attach `NativeNgspiceBackend::default()` for synchronous `sim.run`.
- Browser/WASM hosts (M8 Phase 5) keep `sim_backend = None` and drive the exact same `Session` via `sim.prepare` → Web Worker / `sim-bridge` → `sim.load_raw`.
- Simulation commands never push undo entries onto `History` or bump `document_revision()`; instead, `is_sim_stale()` compares `sim_document_revision != Some(self.document_revision())` so any schematic edit automatically marks loaded waveforms `stale: true`.
- `crates/mcp/src/protocol.rs` wraps `sim.plot.render` PNG responses as MCP `image` (`image/png`) content blocks just like `view.render`.

---

## 6. Defense-in-Depth Loopback `sim-bridge`

`ferroschem-cli sim-bridge` lets the hosted Web IDE (`https://schem.ferroeda.org` or `http://localhost:<port>`) invoke local `ngspice` without relaxing browser security:

- Binds strictly to `127.0.0.1` (`--port 0` supported for tests/scripts).
- Enforces an explicit CORS `Origin` allowlist (never `*`; rejects unknown origins with `403 Forbidden` and omits `Access-Control-Allow-Origin`).
- Requires a 256-bit `getrandom` Bearer token checked with `constant_time_eq` (`401 Unauthorized` on mismatch).
- Caps `Content-Length`, serializes runs with `Mutex::try_lock()` (`429 Too Many Requests` when busy), and supports `--sandbox-includes <dir>` to confine `.include`/`.lib` paths via `fs::canonicalize`.
