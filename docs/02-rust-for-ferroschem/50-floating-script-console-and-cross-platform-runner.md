# 50. The Floating Script Console, Pure-Rust Syntax Highlighting & Cross-Platform File Runner

## Concept & Mental Model

### EDA Context: Interactive Circuit Scripting Inside the Workspace
In addition to inline `tcleval(...)` / `lua(...)` expressions and external `python/ferroschem/` sweeps, analog designers often want an in-app scratchpad where they can:
- Generate parameterized schematics (`RC` filters, resistor ladders, testbenches) in Lua and revert the whole run with one `Undo`.
- Inspect PDK environment variables (`SKYWATER_MODELS`, `IHP_MODELS`) or test engineering notation (`[from_eng 10k]`, `[to_eng ...]`) in Tcl.
- Load and run `.lua`/`.tcl` scripts identically on Desktop and Web, or run opt-in `.py` scripts on Desktop while seeing all `stdout`/`stderr` in one resizable log pane.

### Rust & `egui` Pattern: Resizable `Window`, Collapsed Title Card, `LayoutJob` Highlighting & `PlatformRequest`
1. **Resizable `egui::Window` + Independent Collapsed Title Card Position:**
   [`show_script_console`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/script_console.rs) uses `egui::Window::new("Script Console").title_bar(false).resizable(true).constrain_to(canvas_rect)` (`expanded_pos`) when expanded, and a compact movable `egui::Window` (`floating_script_console_collapsed`) with independent `collapsed_pos` memory when collapsed (`ChevronUp`/`ChevronDown`). Making the `"Script Console"` title `.selectable(false)` (with `CursorIcon::Grab`) lets users drag either state directly by its title without losing the other state's parked position or window size.
2. **Zero-Dependency `LayoutJob` Highlighting & Wrap-Aware Gutter (`script_highlight.rs`):**
   `egui::TextEdit::layouter` expects a closure `FnMut(&Ui, &str, f32) -> Arc<Galley>` where `job.text` matches the input `&str` byte-for-byte. [`highlight_script_layout_job`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/script_highlight.rs) scans Lua/Tcl comments, strings, numbers, `$var` expansions, keywords, and `ferroschem`/`xschem` built-ins using UTF-8-safe `char::len_utf8` steps and colors derived from `UiTheme` (dark and light aware). [`wrapped_line_number_offsets`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/script_highlight.rs) walks `output.galley.rows` and `prev.ends_with_newline` so line numbers align strictly to each logical line's first rendered row (leaving soft-wrapped continuation rows blank in the gutter).
3. **Pre-Consumed Shortcuts & `Tab` Indentation:**
   - `` `Ctrl+` `` and `Esc` are handled in [`crates/ui-egui/src/actions.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/actions.rs) *before* `ctx.wants_keyboard_input()`, so the console toggles or closes even while the editor is focused.
   - `Ctrl+Enter` / `Cmd+Enter` and `Tab` are consumed via `ctx.input_mut(|i| i.consume_key(...))` *before* `TextEdit::multiline` renders, preventing stray newlines or focus loss and inserting 4 spaces at the active caret via `TextEdit::load_state` / `CCursorRange`.
4. **Full-Width Log, Draggable Splitter & Host-Abstracted `Run .lua...`:**
   - Setting `.auto_shrink([false, false])` and `ui.set_min_width(ui.available_width())` keeps the output scrollbar pinned to the right edge, while a `Sense::click_and_drag()` splitter adjusts `editor_fraction` (`0.20..=0.80`).
   - Clicking `Run File...` emits [`PlatformRequest::OpenScriptFileDialog`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/tabs.rs), fulfilled by [`NativeFileDialogs::pick_open_script_file`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-desktop/src/platform_io.rs) on Desktop and `ferroschem_fs_open_script` (`<input accept=".lua,.tcl">`) in [`apps/ferroschem-web/src/file_io_wasm.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/file_io_wasm.rs), both capped at `1 MiB` UTF-8 before calling `FerroSchemUi::deliver_script_file_and_run`.

---

## Code Walkthrough

- **Highlighter & Wrap-Aware Gutter:** [`crates/ui-egui/src/script_highlight.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/script_highlight.rs) (`highlight_script_layout_job`, `wrapped_line_number_offsets`).
- **Console State, Window & Splitter:** [`crates/ui-egui/src/script_console.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/script_console.rs), [`script_console_ui.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/script_console_ui.rs), and [`script_snippets.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/script_snippets.rs) (`ScriptConsoleUiState`, `ScriptLang`, `STARTER_SNIPPETS`, `show_script_console`, `run_script_console`, `deliver_script_file_and_run`).
- **Top Bar, Shortcuts & Palette:** [`crates/ui-egui/src/shell.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/shell.rs) (`top.script_console`), [`icons.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/icons.rs) (`IconId::Terminal`), [`actions.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/actions.rs) (`` `Ctrl+` ``, `Esc`, `script.eval` palette entry), and [`home.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/src/home.rs).
- **Desktop & Web Script Pickers:** [`apps/ferroschem-desktop/src/platform_io.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-desktop/src/platform_io.rs) and [`apps/ferroschem-web/src/{file_io,file_io_wasm,bridge}.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/src/bridge.rs) (`script_console_*` snapshot fields + `set_script_console` / `eval_script` bridge hooks).

---

## Verification

- `cargo test -p ferroschem-ui-egui`: unit test verifying exact `job.text == src` preservation and `wrapped_line_number_offsets` alignment for Lua, Tcl, and UTF-8 + 7 Tier 2 headless `egui::Context` tests in [`crates/ui-egui/tests/script_console.rs`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/crates/ui-egui/tests/script_console.rs).
- `cargo test -p ferroschem-desktop` & `cargo test -p ferroschem-web`: Desktop `OpenScriptFileDialog` test + [`web_script_console_bridge_and_lua_file_picker_round_trip`](file:///Users/me/Workspace/GitHub_Repos/ferro-eda/ferroschem/apps/ferroschem-web/tests/bridge.rs).
- `cargo check --target wasm32-unknown-unknown -p ferroschem-web` & `cargo xtask layers`: clean `wasm32` compile and strict 5-layer boundary.
