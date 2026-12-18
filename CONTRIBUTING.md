# Contributing to FerroSchem

Thank you for helping build FerroSchem. Every contribution must keep user designs safe, preserve clean crate layering, and respect open-source licensing.

## Development Workflow

1. Check [`AGENTS.md`](./AGENTS.md) and [`plan/architecture.md`](./plan/architecture.md) for engineering invariants.
2. Keep core, format, netlist, render, sim, and engine crates free of OS/UI dependencies (`wasm32-unknown-unknown` must compile cleanly).
3. Put user-facing actions in `crates/engine` as JSON commands before wiring UI controls in `crates/ui-egui`.
4. Never use `unwrap()`, `expect()`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, or `unsafe` in non-test code.
5. Do not add commercial EDA/CAD product names or trademarks anywhere in source, comments, tests, or documentation.

## Required Checks Before Opening a PR

Run the full check suite from the repository root:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets
cargo test --workspace
cargo xtask layers
cargo xtask brand-check
cargo xtask ui-components
```

If you edit UI layouts, test Desktop (`1280x800`), narrow Mobile Portrait (`390x844`), and Mobile Landscape (`844x420`) viewports, and ensure Web builds cleanly via `cargo check -p ferroschem-web --target wasm32-unknown-unknown`.

## Licensing & Attribution

- New source files must start with `SPDX-License-Identifier: GPL-3.0-or-later`.
- Only submit original code or GPL-3.0-or-later compatible dependencies (`MIT`, `Apache-2.0`, `BSD`, `MPL-2.0`).
- Document any ported reference logic in [`ATTRIBUTION.md`](./ATTRIBUTION.md).
- Keep the **Developer Certificate of Origin / GPL-3.0-or-later** terms in mind: by submitting a contribution, you agree to license it under `GPL-3.0-or-later`.
