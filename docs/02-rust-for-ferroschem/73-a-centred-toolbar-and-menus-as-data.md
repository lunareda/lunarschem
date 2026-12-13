# Chapter 73: A Centred Toolbar and Menus as Data

Phase 10 of [the UI components plan](../../plan/ui-components-plan.md) moved the floating toolbar card to
the middle of the canvas and, on the Mac desktop app, put the menus in the system menu bar. This chapter
walks through the Rust and egui ideas behind both, and one first-frame trap found on the way.

## 1. Mental model

- **`shell/ribbon.rs`** draws the toolbar card in an `egui::Area` that hangs from the top centre of the
  canvas. The full card is at least 640 pt wide and grows with its contents up to the canvas width less a
  12 pt margin; menus only and the folded card shrink around their own content.
- **`shell/native_menu.rs`** turns the toolbar menus into plain data (`NativeMenu`, `NativeItem`,
  `NativeCommand`) from the same tool table (`shell/tools.rs`). It knows nothing about any system menu.
- **`apps/ferroschem-desktop/src/mac_menu.rs`** is compiled only on macOS. It draws that data with the
  `muda` crate and sends a chosen item back as a command id.

## 2. Centring an area whose size is not known yet

An `Area` is placed by a pivot point. With `Align2::CENTER_TOP`, the position given is where the middle
of the card's top edge goes:

```rust
Area::new(Id::new("floating_ribbon"))
    .pivot(Align2::CENTER_TOP)
    .fixed_pos(Pos2::new(canvas_rect.center().x, canvas_rect.top() + gap))
    .default_size(egui::Vec2::new(MIN_CARD_WIDTH.min(max_outer), 32.0))
```

To centre something, egui must know its width, and it only knows that after drawing it once. So the first
time an area appears, egui runs a hidden *sizing pass* with a guessed size. The trap: during that pass
the area already claims the guessed rectangle for clicks, and egui's hit testing uses the previous
frame's rectangles. The default guess is large, so a click on the canvas in the very next frame landed on
the invisible card. A short `default_size` keeps the guess at the top of the canvas. A headless test that
clicks after one warm-up frame caught it; a person would never notice one frame.

The minimum width only applies to the full card:

```rust
if ui_state.toolbar_prefs.quick_bar_shown {
    ui.set_min_width(MIN_CARD_WIDTH.min(room));
}
```

## 3. Keeping an open menu on top

Dropdowns and floating panels share `Order::Foreground`, and egui raises whichever area was clicked last.
A menu item that opens a floating panel would then hide its own menu under the new panel. One line keeps
an open dropdown above them for as long as it is open:

```rust
ctx.move_to_top(shown.response.layer_id);
```

## 4. Menus as data, drawn by the host

The app library stays free of platform code: it describes the menus and runs commands by id.

```rust
pub fn native_menus(&self) -> Vec<NativeMenu>;
pub fn run_native_command(&mut self, id: &str); // queued, run on the next frame
```

Commands are queued because running a tool needs the `egui::Context` (copy and paste use the clipboard),
which the host does not have when the menu event arrives. `FerroSchemUi::ui` drains the queue first thing
each frame.

The derived `PartialEq` on the data does the change tracking. Each frame the Mac host builds the menus
again and compares them with what it showed; if only labels, enabled or checked states changed, it updates
those items, and only when the list of ids changes (a symbol has no Simulate menu) does it rebuild:

```rust
let menus = ui.native_menus();
if menus == self.shown {
    return;
}
```

## 5. `#[cfg(target_os = "macos")]` on modules, fields and statements

The menu crate is a macOS-only dependency in `Cargo.toml`:

```toml
[target.'cfg(target_os = "macos")'.dependencies]
muda = { version = "0.17", default-features = false }
```

and everything that touches it carries the same attribute: the `mod mac_menu;` line, the `mac_menu` field
on `DesktopApp`, and the statements that install and sync it. On Linux and Windows those lines do not
exist, so the app keeps its in-window File menu with no runtime check at all. Menu items carry no key
equivalents: egui already handles every shortcut, and a key handled by both would run twice.

## 6. Checks

- `cargo test -p ferroschem-ui-egui native_menu` checks that the menus match the toolbar's and that a
  queued command runs.
- `ribbon_wrap::fold_button_steps_through_menus_only_to_folded` covers the three fold steps.
- The Mac module was compile-checked with `cargo check --target aarch64-apple-darwin`; the menu bar itself
  needs a hand check on a Mac.
