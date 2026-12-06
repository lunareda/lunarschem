# 05. Dual-Tier Behavioral & Compiled Custom Models

Schematic capture is not limited to built-in resistors, capacitors, and PDK transistors. Analog and mixed-signal designers regularly build custom behavioral macromodels (ideal comparators, voltage-controlled oscillators, limiters, integrators) and compact device models (Verilog-A compact MOSFETs or custom XSPICE code models).

FerroSchem supports these through a **two-tier architecture** so portable equations run everywhere—including inside WebAssembly `ngspice-wasm`—while compiled binary models integrate safely on Desktop, CLI, and opt-in Local Bridge (`sim-bridge`).

---

## Tier 1: Portable SPICE `B`-Source Behavioral Blocks (Desktop + Web `ngspice-wasm`)

SPICE `B`-sources (`ASRC`) are part of `ngspice`'s core solver, requiring zero external compilers or dynamic libraries:

- **`devices/bsource.sym` (Two-terminal `V=` / `I=` source):** Evaluates any bounded algebraic, differential/integral (`ddt`, `idt`), piecewise-linear (`pwl`), or hyperbolic (`tanh`, `sin`, `pwr`) equation referencing schematic node voltages `V(net)` or branch currents `I(vdev)` and parameters `{gain}`.
- **Multi-Pin Behavioral Primitives (`bsource_diff`, `comparator_ideal`, `bsource_limiter`):** Expose dedicated schematic pins (`inp`, `inm`, `outp`, `outm`, `ref`) so netlisted `B` cards automatically bind `@#n:net_name` without hardcoding net names in `func`.
- **Multi-Line Continuation:** Long equations edited interactively are normalized with leading `+ ` SPICE continuation lines and checked for unbalanced parentheses/braces, bad probe arity, and shell/control-card injections before `ngspice` ever runs.

---

## Tier 2: Verilog-A (`.va`) → OpenVAF → OSDI (`.osdi`)

Modern compact models (such as PSP103, HiSIM, or custom user Verilog-A blocks) compile `.va` analog equations once into an **Open Simulator Device Interface (`.osdi`)** shared library using OpenVAF:

1. **Interface Inspection:** Parsing `module <name>(...); ... parameter ... endmodule` extracts ordered pins (directions + disciplines like `electrical`) and default model parameters, generating a native `.fsym` symbol whose `format` emits an `N`-device card:
   ```spice
   N1 IN 0 my_va_res
   .model my_va_res va_res r=4k
   ```
2. **Pre-Load Staging (`pre_osdi`):** `ngspice` loads compiled `.osdi` libraries via `pre_osdi /path/to/model.osdi` in a sanitized `.spiceinit` before parsing the circuit deck.
3. **Host-Separated Compilation:** Because `.osdi` libraries are native shared objects (`dlopen`), Web `ngspice-wasm` strips `pre_osdi` directives with diagnostics, while Web Local Power Mode can offload compilation (`POST /v1/veriloga/compile`) and execution (`POST /v1/sim/run`) to `ferroschem-cli sim-bridge`.

---

## Tier 3: Optional Native XSPICE Code Models (`.cm`)

For legacy or C-based XSPICE primitives compiled as `.cm` shared objects, native `codemodel <path.cm>` directives are allowlist-sanitized into `.spiceinit` and strictly scoped to explicit allowlisted source directories on Desktop/CLI.
