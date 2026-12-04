# 44. Tcl Dodekalogue Parser, Bounded `expr`, and `xschem` Engineering Helpers

In open-source PDKs (`sky130A`, `ihp-sg13g2`, `gf180mcuD`), component values, parasitic formulas, and startup library setup (`xschemrc`) are written in **Tcl** (`tcleval(...)`, `[to_eng [ev { ... }]]`, `$::SKYWATER_MODELS`). Because FerroSchem runs natively on Desktop/CLI **and** inside `wasm32` browsers without a C `libtcl` dependency, `L1` [`crates/script`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/lib.rs) implements a pure-Rust, sandboxed Tcl engine.

---

## 1. Tcl's Dodekalogue (12 Rules) in Plain English

Unlike C or Rust, Tcl has **no keywords**—everything is a command followed by space-separated words:

```tcl
set dircolor(sky130_fd_pr$) blue
append XSCHEM_LIBRARY_PATH :[file dirname [file normalize [info script]]]
R=[to_eng [ev { 0.125 * @L / @W / @mult }]]
```

Three quoting rules control substitution in [`parser.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/tcl/parser.rs):
- **`{...}` Braces:** Preserve literal text *without* expanding `$var` or `[cmd]` (only `\\\n` continuations fold to a space, and `\{` / `\}` keep brace depth balanced).
- **`"..."` Double Quotes:** Keep spaces inside one word while expanding `$var`, `$arr(key)`, and `[cmd]`.
- **`[...]` Command Substitution:** Recursively parse and execute an inner Tcl script up to the matching `]` (unless escaped as `\[` / `\]`, as in `$devpath\[gm\]`).

We model each word as a Rust algebraic enum:
- `Word::Braced(String)` vs. `Word::Parts(Vec<WordPart>)` (`Literal`, `Var(VarRef)`, `CommandSub(Script)`),
- Bounded by [`ScriptLimits`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/lib.rs#L14-L35) (`max_script_bytes`, `max_commands`, `max_nesting_depth`) so malformed or deeply nested inputs return `ScriptError` cleanly instead of overflowing the stack.

---

## 2. Bounded Precedence-Climbing `expr` Evaluator

[`expr.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/tcl/expr.rs) tokenizes numbers (`0x`, `0o`, `0b`, `.29`, `1e-6`), booleans (`true`/`yes`/`on`), strings, variables (`$W`, `$env(MULT)`), and operators; [`expr_eval.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/tcl/expr_eval.rs) evaluates them with recursive-descent precedence climbing:

1. **Right-associative `**` above unary `-`:** `-2 ** 2 == -4`, while `2 ** -3 == 0.125`.
2. **Tcl integer `/` floor division:** `-3 / 2 == -2` and `-3 % 2 == 1` when both operands are `Int`; `0` divisors return `Err(ScriptError::DivideByZero)`.
3. **Short-circuit `eval: bool` flag:** In `&&`, `||`, and `cond ? then : else`, untaken branches are still syntax- and depth-checked, but variable reads and divisions are skipped (`0 && (1 / 0) == 0`).

---

## 3. `xschem` Engineering Helpers (`from_eng`, `to_eng`, `ev`, `ev7`, `ev0`)

[`eng.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/script/src/tcl/eng.rs) ports `xschem.tcl`'s exact engineering math helpers:
- `from_eng("2.5meg")` → `2.5e6`, `from_eng("0.15u")` → `1.5e-7`.
- `to_eng` formats values using `format_sig_figs` (C `%.<pr>g` rules via IEEE-754 `{:.prec$e}` rounding) and `xschem`'s exact `0.1` threshold (`0.25` stays `"0.25"`, while `0.05` becomes `"50m"`).
- `ev` / `ev7` / `to_eng` return the original expression string verbatim if an unexpanded symbol (e.g. `2 * W_N`) cannot be evaluated yet, while `ev0` falls back to `"0"`.
