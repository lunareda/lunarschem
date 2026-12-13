# Chapter 69: The Start Page, Its Menu Card and Recent Files

Phase 6 of [the UI components plan](../../plan/ui-components-plan.md) gave the start page the same
frame as the schematic view. This chapter explains how it is put together in `crates/ui-egui/src/home/`
and how the recent files list became something the host keeps.

## 1. Mental model

Home is drawn in three parts, each a normal egui panel:

1. **The top bar.** `app/frame.rs` calls the same `show_top_app_bar` on Home as in the workspace, so the
   File menu, the tabs of open documents and the theme picker are always there. On Home the Home button
   reads as selected and Save, Undo and Redo are disabled. A click on a tab goes back to its document.
2. **The menu card** (`home/mod.rs`, `show_menu_card`): a `SidePanel` whose own frame is just the page
   colour, with a `card_frame()` inside it, so the menu floats like the Browser does. Its header is a
   `CardHeader` (`components/card_header.rs`) with a fold chevron.
3. **The page** in a `CentralPanel`, chosen by `HomeSection`: Start, Recents, Examples, Libraries,
   Environment, Preferences, Shortcuts, About.

## 2. Folding to an icon rail

Whether the menu is folded is one `bool`, but two rules decide it:

```rust
let folded = if narrow {
    !ui_state.home_ui.menu_open_narrow   // under 720 pt: folded unless opened
} else {
    ui_state.home_menu_collapsed         // the user's choice, saved
};
```

The saved choice lives in the saved layout (`SavedLayout::home_menu_collapsed`), so both hosts keep it
without new code. The narrow override is not saved: widening the window brings back the user's choice.
Folded entries are icons with tooltips; the control ids (`home.nav.<label>`) stay the same either way.

## 3. The status line

The Start page used to end with four tall status cards. Now one card says, for example, "8 of 9 tools
ready · OpenVAF missing" (`home/status_line.rs`). `summary` is a pure function over the tool list, which
is why it has a unit test and the drawing code does not. The chevron expands the rows in place; the full
cards moved to the Environment page and the libraries row to the Libraries page.

## 4. Recent files the host keeps

`RecentDocEntry` gained `opened_at` and `pinned`, both `#[serde(default)]`, so stored lists from before
still load, and `missing`, which is `#[serde(skip)]` because it is a fact about the disk, not a choice.

- `app/recents.rs` holds the list logic: a pin survives the file being opened again, pinned entries are
  never trimmed, and `recents_in_display_order` sorts with a *stable* sort so newest-first order stays
  inside each group.
- `ui-egui` has no clock (it also runs in the browser), so `FerroSchemUi::clock` is a plain `fn() -> u64`
  that each host sets: `SystemTime` on desktop, `js_sys::Date` on the web.
- The desktop keeps the list in `prefs.json` under `recent`. Each entry is decoded on its own with
  `filter_map`, so one damaged entry costs only itself.

## 5. Asking the host, never the disk

`ui-egui` never touches the file system. When Home opens it sets a flag; the desktop's `RecentHost`
(`apps/ferroschem-desktop/src/hosts/recent_host.rs`) sees it with `take_recent_missing_check` and answers with
`mark_missing_recents(|id| Path::new(id).is_file())`. A card with no preview asks once through
`take_recent_preview_requests`; the host reads the file on a worker thread (capped at 4 MB), sends the
text back over an `mpsc` channel, and wakes the UI with `request_repaint`. The preview is built from the
text on the UI thread. Nothing is written to disk.

## 6. Buttons over a clickable card

A whole card is one click target, added *after* its contents. Buttons placed inside the contents would
lose to it, because egui gives a click to the widget added last. So the pin and remove buttons are made
with `ui.interact` after the card, at the card's corner, and painted by hand. They do not take part in
layout, so the grid does not move when they appear on hover.
