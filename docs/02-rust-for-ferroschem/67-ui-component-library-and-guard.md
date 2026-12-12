# Chapter 67: The UI Component Library and Its Guard

The plan is in [the UI components plan](../../plan/ui-components-plan.md). This chapter explains how the
shared widgets in `crates/ui-egui/src/components/` are built, why they look the way they do in
immediate-mode Rust, and how `cargo xtask ui-components` keeps the rest of the UI on them.

## 1. Mental model

Before this refactor every panel drew its own tabs, search boxes, combo boxes and lists. Each one
behaved a little differently: some lists took arrow keys and some did not, some search boxes cleared
on Esc. The component library gives every panel one widget per job:

| Job | Component | File |
|---|---|---|
| Pick one of a few choices shown side by side | `Segmented` | `segmented.rs` |
| Filter or search | `SearchBox` | `search_box.rs` |
| Pick one of many | `Select`, `layer_picker` | `select.rs` |
| A list you move through with the keyboard | `SelectList`, `list_row` | `select_list.rs` |
| Label and value rows, edit-then-commit fields | `Form`, `DraftField` | `form.rs` |
| A part of a panel that folds | `Section` | `section.rs` |
| Netlist, script, logs | `CodeView` | `code_view.rs` |
| Badges, status dots, empty states | `status.rs` | `status.rs` |
| Panels, dialogs, toasts, menus | `PanelHost`, `Dialog`, `ToastStack`, `menu` | earlier chapters |

A component owns its look and its keyboard behaviour. The caller owns the data and decides what a
change means.

## 2. Builders that borrow, responses that report

Every component follows the same shape:

```rust
let picked = Segmented::new(Some(current))
    .option(Mode::Dc, "DC")
    .option(Mode::Tran, "Transient")
    .show(ui, theme);
if let Some(mode) = picked.changed_from(&current) {
    // send the command that changes the mode
}
```

`new` takes the current value, the chained methods fill in options, and `show` draws and returns a
small response struct. The builder holds borrows such as `&'a mut String` (in `SearchBox`) for only as
long as the chain lives, so the borrow checker lets the caller use the same state right after
`show`. Nothing is stored between frames except what egui keeps by id (focus, open menus), which is
why the same component can be drawn in a docked panel, a floating card or an OS window.

The response reports *what happened* (`changed`, `submitted`, `activated`) instead of changing app
state itself. That keeps the command-first rule: the panel turns a pick into a command for the
engine, and undo, the assistant and scripts all see the same change.

## 3. Keyboard behaviour in one place

`SelectList` is the clearest example. Arrow keys move the selection and skip disabled rows, Enter
activates the selected row (or the first enabled one), and a keyboard move scrolls the row into view
with `scroll_to_me`. The component picker, the command palette and the browser used to do this three
different ways. `SearchBox` does the same for text: Esc clears the text and keeps focus, and a panel
that wants Esc to close it as well asks for `keep_text_on_escape` and handles the second press itself.

## 4. Control ids stay put

Headless tests find controls by id through `ShellLayoutSnapshot` (`layout.register(id)` and
`register_rect`). When a widget moved onto a component, the panel kept registering the old id, for
example `prefs.theme` or `picker.item.3`, so tests and the localhost control channel kept working.

## 5. The guard

`cargo xtask ui-components` (`xtask/src/ui_guard.rs`) walks `crates/ui-egui/src` and fails on
`Window::new(`, `Area::new(` and raw `Color32` constructors or named colours. It skips:

- `components/` and `style/`, where the widgets and theme tokens are defined;
- `canvas/` and `waveform/paint.rs`, whose colours come from the canvas and trace palettes;
- everything after `#[cfg(test)]`;
- a line that carries `ui-components: allow: <reason>`, or the line after such a comment.

The few allowed lines today each say why: a colour used only to measure text, a canvas marker
colour, a trace colour swatch, the movable axis dialog, the floating toolbar and the navigation pill.
Syntax colours for code views moved into the theme as `UiTheme::syntax()`, so a new theme can bring
its own.

The scan is a plain line search, not a parser. That is a deliberate trade: it runs in well under a
second, has no dependencies, and a false hit costs one comment with a reason, which is also the
documentation a reviewer wants.

## 6. Testing components

Each component has one unit test of behaviour, never of colours or pixels: a click picks and the
arrows move (`Segmented`), Esc clears and keeps focus (`SearchBox`), arrows skip disabled rows and
Enter activates (`SelectList`), a draft commits on Enter only when it changed (`DraftField`). They run
a real `egui::Context` with synthetic key events, the same way as the headless UI tests in
[chapter 12](./12-egui-immediate-mode-and-headless-ui-testing.md).
