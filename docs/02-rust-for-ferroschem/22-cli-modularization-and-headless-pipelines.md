# 22. CLI Modularization and Headless Verification Pipelines

Milestone M5 Phase 1 turns [`apps/ferroschem-cli`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-cli/src/main.rs) from a single 743-line file into a clean, modular headless pipeline capable of **creating or opening a circuit, running command batches, exporting between `.sch`/`.sym` and `.fsch`/`.fsym`, rendering PNG/SVG previews, and generating SPICE netlists** without opening any dialogs.

---

## 1. EDA Mental Model: The Headless Edit → Netlist → Render Loop

In automated verification and CI workflows, an engineer or AI agent often wants to:
1. **Construct or modify** a schematic deterministically (`exec --new` or `exec <input>` with `--cmd` / `--batch`).
2. **Seed symbol libraries before placement** so `sch.instance.place` can read `template=` defaults and assign auto-designators (`R1`, `C1`, …).
3. **Verify the result in one atomic run** (`-o <out.fsch>` + `--render <out.png>` + `--netlist <out.spice>`), failing cleanly **before writing any output files** if any command step errors.
4. **Convert formats losslessly** (`export input.sch -o out.fsch`) using the same `doc.export` command exposed by `L2 ferroschem-engine`.

---

## 2. Rust Patterns in This Slice

### A. Splitting a Binary Crate into `pub(crate)` Submodules
Before M5, `apps/ferroschem-cli/src/main.rs` exceeded 700 lines. Moving shared file/library loading into [`assets.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroschem/apps/ferroschem-cli/src/assets.rs) and each subcommand into its own module (`render.rs`, `netlist.rs`, `export.rs`, `exec.rs`) keeps every file focused (~150–400 lines) while sharing helpers via `pub(crate)` without polluting a public library API.

### B. Bounded Stdin & File Reading with `Read::take`
Untrusted or malformed batch payloads must never exhaust memory:
```rust
let limit = max_bytes.saturating_add(1);
reader
    .take(limit)
    .read_to_end(&mut buf)
    .map_err(|e| format!("failed to read input: {e}"))?;
if buf.len() as u64 > max_bytes {
    return Err(format!("input exceeds maximum allowed size ({max_bytes} bytes)"));
}
```
Reading `max_bytes + 1` bytes via `std::io::Read::take` lets us detect oversized inputs in one pass without panicking or allocating unbounded buffers.

### C. Preloading Referenced Symbols Before `edit.batch`
`Session::execute("sch.instance.place", ...)` looks up symbols in `session.library` at placement time. [`preload_symbols_from_commands`](file:///Users/me/Workspace/GitHub_Repos/ferroschem/apps/ferroschem-cli/src/assets.rs) scans planned `sch.instance.place` calls (including steps nested inside `edit.batch`) and registers matching `.sym`/`.fsym` files from `--lib` directories *before* execution starts.

### D. Testing CLIs Two Ways: `impl Read` Injection + `CARGO_BIN_EXE_*`
1. **In-process unit tests** call `run_exec_with_stdin(&args, batch_json.as_bytes())` directly—no subprocess overhead and deterministic stdin testing.
2. **End-to-end binary tests** in [`apps/ferroschem-cli/tests/cli_exec_export.rs`](file:///Users/me/Workspace/GitHub_Repos/ferroeda/ferroschem/apps/ferroschem-cli/tests/cli_exec_export.rs) spawn `env!("CARGO_BIN_EXE_ferroschem-cli")` against isolated temp directories (cleaned up via a `Drop` guard) to verify real exit codes, stdout JSON, PNG magic bytes, and SPICE output.
