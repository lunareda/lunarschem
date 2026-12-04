# 45. Pluggable Script Hosts, `ferroschem.toml`, and Sandboxed Tcl Runtime

Just as [ADR 0002](../../plan/adr/0002-canonical-core-and-format-codecs.md) keeps `.sch`/`.sym` and `.fsch`/`.fsym` behind pluggable format codecs above a canonical `L0 core` domain model, [`crates/script`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/lib.rs) separates FerroSchem's canonical project & scripting traits from legacy `xschem` Tcl compatibility.

---

## 1. Canonical `ProjectConfig` (`ferroschem.toml`) & Trait Boundaries

[`project.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/project.rs) defines [`ProjectConfig`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/project.rs#L14-L21) (`[project]`, `[pdk]`, `[libraries]`, `[netlist]`, `[sim]`, `[scripts]`):
- Native FerroSchem projects use declarative TOML (`ferroschem.toml`).
- When a legacy project only has `xschemrc`, [`load_xschemrc`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/tcl/xschemrc.rs#L24-L37) populates the exact same `ProjectConfig` struct.
- If both exist, [`ProjectConfig::merge_overlay`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/project.rs#L78-L120) layers `ferroschem.toml` on top so native settings win cleanly.
- [`migrate_xschemrc_to_toml`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/tcl/xschemrc.rs#L40-L48) converts an existing `xschemrc` into `ferroschem.toml`.

[`host.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/host.rs) isolates all I/O and editor state behind traits:
- [`ScriptVfs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/host.rs#L8-L15): [`NativeVfs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/host.rs#L80-L125) on Desktop/CLI (enforcing bounded `Read::take`) vs. [`MemoryVfs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/host.rs#L19-L76) on `wasm32` and in unit tests.
- [`ScriptHost`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/host.rs#L129-L150) & [`ExprEvaluator`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/host.rs#L157-L164): pluggable callbacks so `xschem get`/`getprop`/`translate`/`raw value` and inline `tcleval(...)` / `lua(...)` expressions run without coupling `crates/script` to `engine` or `ui-egui`.

---

## 2. Feature-Gated `compat-xschem` Tcl Runtime

Inside `crates/script/Cargo.toml`, Tcl support sits behind the `compat-xschem` feature (enabled by default, cleanly removable via `--no-default-features`):
- [`eval.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/tcl/eval.rs) implements [`TclInterp`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/tcl/eval.rs#L41-L52): lexical/proc call frames (`upvar`, `uplevel`, `global`, `args`, default params), `if`/`foreach`/`for`/`while`/`switch`/`catch`/`subst`/`eval`, `{*}` expansion, step & call-depth limits, and hard sandbox blocking of `exec`/`open`/`socket`.
- [`builtins.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/tcl/builtins.rs) adds Tcl list ops (`list`, `lindex`, `lappend`, `lsearch`, `lsort`, `lrange`, `lassign`, `split`, `join`), `string`, `format`, `regexp`/`regsub` (`regex-lite`), virtualized `file`/`info`/`source`, live-variable `ev`/`ev7`/`ev0`/`to_eng`/`from_eng`, `rename`, and the `xschem` host bridge.
- Notice one subtle Tcl rule inside `expr` / `if`: `[...]` command substitutions run **before** `$var` reads are evaluated inside `expr`, preserving short-circuit safety in expressions like `[info exists env(PDK_ROOT)] && $env(PDK_ROOT) ne {}`.
