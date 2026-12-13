# 36. Layered Symbol Libraries, `OnceLock`, and Lazy PDK Discovery

> **Phase:** M8 Teaching Phase 3A (`crates/engine/src/library/`, `crates/sim/src/config.rs`, `apps/ferroschem-cli`, `apps/ferroschem-desktop`, `crates/ui-egui/src/home/samples.rs`)

## 1. EDA & Architecture Concept: Layered Libraries (`Project > PDK/User > Built-in`)

Real schematic editors resolve symbols from multiple places at once:
1. **Project library (`Session.library`):** Design-local overrides, embedded/uploaded companion `.sym`/`.fsym` files, and subcircuit sheets.
2. **External PDKs & user search paths (`LibraryProvider` / `Session.external_symbols`):** Open-source semiconductor PDKs (`Sky130`, `GF180MCU`, `IHP SG13G2` under `$PDK_ROOT`), `$XSCHEM_LIBRARY_PATH`, or `--lib <dir>`.
3. **Built-in Fundamental Library (`builtin_fundamentals()`):** 28 always-available GPL-3.0-or-later primitives (passives, independent/dependent sources, diode/BJTs/MOSFETs/ideal op-amp, power/ports, `bus_tap`, `ammeter`, `code_shown`, `code`, `title`).

Keeping these three tiers separate instead of pre-loading built-ins into `Session.library` gives us three concrete wins:
- **Zero per-tab memory duplication:** Open 20 tabs and the 28 built-in symbols stay parsed once per process.
- **Clean project overrides:** A user's custom `res.sym` in `Session.library` wins automatically without mutating or shadowing the shared built-in catalog.
- **Clean web persistence:** Offline workspace storage only saves user companion symbols rather than bloating `IndexedDB` with built-in symbols.

---

## 2. Rust Pattern 1: Zero-`unsafe` Process-Wide Singletons with `std::sync::OnceLock`

In [`crates/engine/src/library/fundamentals.rs`](../../crates/engine/src/library/fundamentals.rs), the 28 `.fsym` symbol files are embedded at compile time with `include_str!` (so both desktop and `wasm32` targets carry them with zero disk I/O), and parsed **once** on first access via `std::sync::OnceLock`:

```rust
static BUILTIN_FUNDAMENTALS: OnceLock<BuiltinFundamentals> = OnceLock::new();

pub fn builtin_fundamentals() -> &'static BuiltinFundamentals {
    BUILTIN_FUNDAMENTALS.get_or_init(build_builtin_fundamentals)
}
```

Why `OnceLock`?
- **Thread-safe & panic-free:** `OnceLock::get_or_init` synchronizes initialization across threads without `unsafe` or `lazy_static` dependencies.
- **No `unwrap()`:** Any parse issue is collected in `parse_errors` and asserted in unit tests rather than panicking inside production code.

---

## 3. Rust Pattern 2: Bridging `&self` `SymbolResolver` and Lazy `&mut self` Loading

PDKs like Sky130 contain hundreds of `.sym` files. Parsing every symbol's graphics eagerly at startup slows down launch and wastes memory, so [`NativeLibraryProvider`](../../crates/engine/src/library/native_pdk.rs) performs a bounded directory scan (`MAX_SCAN_DEPTH = 6`, `MAX_INDEXED_SYMBOLS = 10_000`, `MAX_SYM_BYTES = 2 MiB`) and only peeks at header metadata (`type=`, `description=`) to build `CatalogEntry` rows.

However, `SymbolResolver::resolve_symbol(&self, symbol_ref: &str) -> Option<&Symbol>` takes `&self` (needed during immutable rendering, netlisting, and selection queries). We bridge immutable lookup and lazy disk parsing with a two-step pattern on `Session`:
1. [`Session::ensure_symbol_loaded(&mut self, sym_ref: &str) -> bool`](../../crates/engine/src/lib.rs) is called at mutation/load boundaries (`doc.load`, `sch.instance.place`, `lib.inspect`), materializing any external symbol on demand from `LibraryProvider::load_symbol` into `Session.external_symbols`.
2. [`Session::resolver(&self) -> SessionResolver<'_>`](../../crates/engine/src/lib.rs) constructs a lightweight `Copy` handle borrowing `(&self.library, &self.external_symbols, &builtin_fundamentals().memory)` that implements `SymbolResolver` in strict precedence order.

To avoid re-scanning `$PDK_ROOT` whenever the user opens a new tab, `Session` holds `Option<Arc<dyn LibraryProvider>>`, and [`FerroSchemUi::set_library_provider`](../../crates/ui-egui/src/app/mod.rs) shares that `Arc` across every open and newly created tab in $O(1)$.

---

## 4. Safe PDK Model Variable Expansion Before Sandbox Validation

Open-source PDK schematics often reference SPICE models with variables such as `.lib $::SKYWATER_MODELS/models/sky130.lib.spice tt` or `.include ${PDK_ROOT}/...`. In [`expand_pdk_model_vars`](../../crates/sim/src/deck/config.rs):
- Only `.lib` / `.include` / `.inc` directives **outside** `.control`..`.endc` blocks are rewritten.
- Any environment variable containing control characters or newlines is rejected with a diagnostic so a malicious environment variable cannot inject extra SPICE or `.control` shell commands.
- `Session::prepare_sim_deck` runs `expand_pdk_model_vars` **before** `prepare_deck` and `NativeNgspiceBackend::run`, guaranteeing that `validate_deck_safety` and `--sandbox-includes` always inspect the final resolved paths.

---

## 5. Self-Check & Verification

- `cargo test -p ferroschem-engine` verifies all 28 built-in `.fsym` symbols parse with non-empty bounds and round-trip through xschem `.sym`, verifies `lib.list`/`lib.search`/`lib.inspect` (including PNG preview), layered precedence, and `NativeLibraryProvider` discovery.
- `cargo test -p ferroschem-ui-egui --test samples_sim` runs live `ngspice` end-to-end across all 5 ready-to-simulate built-in samples (`rc_lowpass`, `divider_fsch`, `rlc_bandpass`, `opamp_inverting`, `nmos_common_source`).
- `cargo test -p ferroschem-cli --test sim_cli` verifies `ferroschem-cli lib list`, `lib search`, and `lib inspect --png`.
