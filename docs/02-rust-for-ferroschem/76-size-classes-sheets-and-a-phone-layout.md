# Chapter 76: Size Classes, Sheets and a Phone Layout

[The mobile plan](../../plan/mobile-browser-layout.md) turned FerroSchem's web build into something
that works in a phone browser, upright and sideways, without touching the laptop and tablet layout.
This chapter walks through the Rust and egui ideas behind it. The decision itself is recorded in
[ADR 0022](../../plan/adr/0022-size-classes-and-the-sheet-component.md).

## 1. Mental model

Two questions decide how a frame looks, and they are kept apart on purpose:

- **Which layout?** `SizeClass` in `crates/ui-egui/src/style/layout.rs`, read from the window size in
  points. A window below 600 pt wide or 480 pt tall is a `Phone`; anything else is `Regular`. A phone
  held sideways is the phone class with the width larger than the height (`SizeClass::sideways`).
- **How big are things?** `InputMode`, `Pointer` or `Touch`, read from the events of each frame.
  Touch mode makes text and bars bigger in both size classes, so a tablet used with fingers gets
  bigger targets and keeps its layout.

Everything phone-shaped hangs off those two values:

| Piece | File | Phone upright | Phone sideways |
|---|---|---|---|
| Top bar | `shell/mod.rs` | 44 pt in touch mode, More menu | 36 pt at most |
| Page tab strip | `shell/phone_pages.rs` | 44 pt | 36 pt |
| Tool dock | `shell/phone.rs` | five slots along the bottom | the same five in a rail on the right |
| Selection bar | `shell/phone.rs` | a row above the dock | a column beside the rail |
| Sheets | `components/sheet.rs` | rise from the bottom, three stops | open from the right, up to 360 pt wide |
| Pages | `components/page.rs` | the whole screen below the top bar | the same |

## 2. One place reads the window size

No widget measures the window itself. `SizeClass::of_ctx(ctx)` and `SizeClass::sideways_ctx(ctx)` are
the only readers, and both work from `ctx.screen_rect()`:

```rust
pub fn of(size: Vec2) -> Self {
    if size.x < PHONE_MAX_WIDTH || size.y < PHONE_MAX_HEIGHT {
        Self::Phone
    } else {
        Self::Regular
    }
}

pub fn sideways(size: Vec2) -> bool {
    Self::of(size) == Self::Phone && size.x > size.y
}
```

The functions take a plain `Vec2`, so a unit test can ask "is 844 × 390 sideways?" without a context
or a frame. The height rule is what catches a sideways phone: it is 800 pt wide but only 360 to 430 pt
tall, so a width rule alone would give it the tablet layout.

One subtlety: a window you pin out of the main one is a separate OS window, often small. Measured on
its own it would count as a phone. Code that lays out a panel inside such a window asks the main
window's flag instead (`ui_state.panels.phone()`, set once a frame in `app/frame.rs`), which is why
the waveform viewer does not read `is_phone(ctx)`.

## 3. Input mode as a tiny state machine

```rust
pub fn after(self, events: &[Event]) -> Self
```

`InputMode::after` is a pure function from the old mode and one frame's events to the new mode: any
`Event::Touch` switches to touch, and a pointer move or wheel turn with no touch in the same frame
switches back. Browsers send a pointer move with every touch, so "touch wins inside a frame" is the
rule that keeps the mode steady. The app keeps the mode in `FerroSchemUi::input_mode` and stores it
in egui's temporary memory with `InputMode::store`, so widgets deep in the tree can read it with
`InputMode::of_ctx` without the value being threaded through every call.

## 4. Panels are laid out in the order they are added

egui's `TopBottomPanel` and `SidePanel` each take a strip from what is left of the screen, in the
order the frame adds them. `CentralPanel` gets the rest. The phone layout leans on that:

```rust
show_top_app_bar(...);          // top strip
show_page_tabs(...);            // next strip down, only with pages open
show_phone_dock(...);           // bottom strip, or a right strip when sideways
let canvas = self.show_canvas(...); // whatever is left
```

Turning the dock into a rail is then only a matter of which panel `show_phone_dock` adds:

```rust
if is_sideways(ctx) {
    egui::SidePanel::right("phone_rail")
        .exact_width(RAIL_WIDTH)
        .resizable(false)
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| dock_slots(ui_state, ui, ctx, theme, layout, size));
        });
    return;
}
egui::TopBottomPanel::bottom("phone_dock")
    .exact_height(DOCK_HEIGHT)
    .show(ctx, |ui| {
        ui.horizontal_centered(|ui| dock_slots(ui_state, ui, ctx, theme, layout, size));
    });
```

`dock_slots` draws the five buttons into whatever layout its `Ui` has. A `vertical_centered` ui stacks
them; a `horizontal_centered` one lines them up. The buttons, their ids and what they do are written
once. The selection bar uses the same trick with a closure that draws its buttons, called inside a
vertical or a horizontal `ScrollArea`.

## 5. Floating controls as anchored `Area`s

The selection bar and the round Fit button float over the canvas. Each is an `egui::Area` with a
**pivot** and a fixed position: the pivot says which corner of the area sits on that position.

```rust
// Upright: centred on the canvas's bottom edge.
.pivot(Align2::CENTER_BOTTOM)
.fixed_pos(egui::pos2(canvas.center().x, canvas.bottom() - MARGIN))

// Sideways: halfway down the canvas's right edge, beside the rail.
.pivot(Align2::RIGHT_CENTER)
.fixed_pos(egui::pos2(canvas.right() - MARGIN, canvas.center().y))
```

The Fit button is placed after the bar and keeps clear of it, using the rect the bar returned this
frame: above it when upright, to its left when sideways. Positions come from rects already laid out,
so nothing is guessed from the window size.

## 6. One `Sheet` component, two shapes

`components/sheet.rs` draws every sheet on a phone: Browser, Inspector, ERC, Find, Tools, the part
picker, the canvas menu and the waveform viewer's sheets. It is built on `Overlay`, the one surface
the `ui-components` guard allows to float above everything, so no call site opens a raw window.

`Overlay` knows four placements, kept in a private enum:

```rust
enum Place {
    Centre,
    TopCentre { top: f32, width: f32 },
    Bottom { height: f32 },
    Right { width: f32, shift: f32 },
}
```

A bottom sheet rests at three stops. Each `SheetStop` computes its height from the bounds it is given,
so the stops follow the screen and the keyboard:

```rust
fn height(self, bounds: Rect) -> f32 {
    let full = (bounds.height() - FULL_GAP).max(0.0);
    match self {
        Self::Peek => PEEK_HEIGHT.min(full),
        Self::Half => (bounds.height() * 0.5).clamp(PEEK_HEIGHT.min(full), full),
        Self::Full => full,
    }
}
```

Dragging the grip keeps the height under the finger in `SheetMemory::dragged`; when the drag stops
the sheet snaps to the nearest stop, or closes if it was pulled below most of the peek height.

Sideways, the screen is too short for stops, so the same `Sheet` opens from the right instead. It
decides that itself, unless the caller says otherwise with `.side(bool)`:

```rust
let side = self.side.unwrap_or_else(|| SizeClass::sideways_ctx(ctx));
let overlay = if side {
    Overlay::right(self.id, bounds, width, memory.shifted.unwrap_or(0.0))
} else {
    Overlay::bottom(self.id, bounds, height)
};
```

A side sheet has one size, at most `SIDE_SHEET_MAX_WIDTH` (360 pt) wide and as tall as its bounds. A
drag on its grip pulls it right (`SheetMemory::shifted`); let go past 40% of its width and it closes,
otherwise it slides back. Because every caller goes through `Sheet`, all of them got side sheets with
no change at the call sites.

### Where a sheet's state lives

`Sheet` is rebuilt every frame from its arguments, like any egui widget. What has to survive between
frames (the stop it rests at, a drag under way) goes into egui's temporary memory under the sheet's
`Id`:

```rust
let memory_id = self.id.with("sheet");
let mut memory = ctx.data(|d| d.get_temp::<SheetMemory>(memory_id)).unwrap_or(...);
// ... draw, update `memory` ...
ctx.data_mut(|d| d.insert_temp(memory_id, memory));
```

`Sheet::forget` removes the entry, so a sheet that was closed opens at its first stop next time. The
app's own state only records *which* sheet is open; how it is dragged is the widget's business.

## 7. Bounds, not the screen

A sheet is given its bounds by the caller: `shell::phone::sheet_bounds` returns the space from the top
of the canvas down to the bottom of the screen, or to the top of the on-screen keyboard while it
shows. The web build reads the keyboard's height from the browser's visual viewport each frame and
stores it in `FerroSchemUi::keyboard_inset`, converted from CSS pixels to egui points. Sideways, the
bounds also reach over the rail to the screen's right edge, so a side sheet covers the rail the way a
bottom sheet covers the dock.

Since the sheet only ever sees its bounds, a test can check "the sheet stays above the keyboard" by
setting `keyboard_inset` and reading the rect the sheet reported, with no browser involved.

## 8. Pages

A form or a floating window on a phone becomes a `Page` (`components/page.rs`): an `Overlay` that
fills its bounds, with a title row holding Back and the page's own actions. Several open pages share a
strip of tabs under the top bar (`shell/phone_pages.rs`), with the canvas as the first tab; each tab
fills the strip's height so its close mark sits in the same row.

## 9. Testing a layout without measuring pixels

`CLAUDE.md` rules out sweeps over window sizes and pixel checks. The phone tests in
`crates/ui-egui/tests/phone_chrome.rs` and `phone_waveforms.rs` instead drive the real app headless at
one upright size (390 × 844) and one sideways size (844 × 390) and assert relations between the
rects each control registers in `ShellLayoutSnapshot::control_rects`:

```rust
let rail = phone.rect("phone.rail").ok_or("no rail")?;
let canvas = phone.app.last_layout.canvas_rect.ok_or("no canvas")?;
assert!(canvas.right() <= rail.left() + 0.5, "the rail sits beside the canvas");
```

"Is beside", "is stacked under", "does not overlap" and "is no wider than the cap" survive a change of
font or margin; "is at x = 780" would not. Taps and drags are fed in as `Event::PointerButton` and
`Event::PointerMoved`, and touch mode is set with `app.input_mode = InputMode::Touch`.

None of this replaces trying it on a real phone: the headless tests cannot see a browser's own bars,
the notch, or how a thumb reaches the rail.
