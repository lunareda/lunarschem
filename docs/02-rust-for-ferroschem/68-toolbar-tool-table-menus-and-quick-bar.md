# Chapter 68: The Toolbar, Its Tool Table, Menus and Quick Bar

The decision is in [ADR 0017](../../plan/adr/0017-toolbar-card-with-menus-and-a-quick-bar.md). This
chapter explains how the canvas toolbar in `crates/ui-egui/src/shell/` is put together, and why one
`const` table drives four different views of the same tools.

## 1. Mental model

The toolbar is a small card floating over the top of the canvas. It has three rows:

1. **Menu row:** Document, View, Edit, Inspect, Simulate, then command search, the customise gear and fold.
2. **Quick bar:** icon buttons in groups (View, Parts, Power, Wire, Draw, Modify, Clipboard, Inspect,
   Simulate, Document, Panels) that the user chooses.
3. **Context strip:** options for whatever is active right now, such as the wire elbow or the rotation of
   the part being placed. It only shows when there is something to say.

Every tool appears in exactly one menu, may also appear on the quick bar, and may fall into the overflow
menu when the canvas is narrow. That is four places, and all four read the same table.

| File | Holds |
|---|---|
| `tools.rs` | The `TOOLS` table, `ToolGroup`, `DEFAULT_QUICK_BAR` |
| `tool_actions.rs` | What a tool does, its live label, enabled rule and selected state |
| `toolbar_prefs.rs` | The user's quick bar, stored in the saved layout |
| `ribbon.rs` | The card, menu row, quick bar, overflow and keyboard |
| `ribbon_menus.rs` | Menu rows, the overflow list and the customise popover |
| `ribbon_context.rs` | The context strip |

## 2. Data in a `const`, behaviour in a `match`

A tool is plain data:

```rust
pub struct Tool {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: Option<IconId>,
    pub shortcut: Option<&'static str>,
    pub menu: ToolMenu,
    pub group: ToolGroup,
    pub docs: Docs,
    pub rect_id: Option<&'static str>,
}
```

`TOOLS` is a `pub const TOOLS: &[Tool]`, so it costs nothing at run time and can be searched with ordinary
iterator code (`TOOLS.iter().filter(|t| t.menu == menu)`). The table has `#[rustfmt::skip]` so each tool
stays on one line and reads like a spreadsheet.

What a tool does needs `&mut FerroSchemUi`, which a `const` cannot hold. So behaviour lives in
`tool_actions.rs` as `match tool.id { ... }` functions: `run`, `enabled`, `selected`, `label`. `enabled`
returns `Result<(), &'static str>`: the error is the reason, which becomes the tooltip of the greyed-out
button. One test checks that every quick bar default is in a menu and no id appears twice.

## 3. Prefs that never fail to load

The quick bar is kept as `ToolbarPrefs` inside `SavedLayout` under a `toolbar` key. Loading follows the
same rule as the panel layout: `from_value` returns a value, never an error. Unknown ids (a tool renamed in
a later version, or a file edited by hand) are dropped, duplicates removed, and an empty result gives the
defaults. A broken prefs file can make the toolbar plain, but it can never stop the app from starting.

## 4. Fitting a narrow canvas

Immediate mode has no layout pass that measures first, so `ribbon.rs` estimates each group's width from
the button size plus item spacing. Groups that would not fit go into an overflow menu (`»`). Below 480 pt
the menu row and context strip switch from `ui.horizontal` to `ui.horizontal_wrapped`, so the card hugs its
content on wide canvases and wraps only when it has to.

## 5. Menus and the keyboard

`components::menu::dropdown` draws a menu as an `Area` under its anchor, with the card frame. The toolbar
keeps `ToolbarMenuState { open, cursor, customise, overflow }` in the app, not in egui memory, so tests can
open a menu by setting `toolbar_menu.open`. F10 opens the first menu with the cursor on its first item;
Left and Right switch menus, Up and Down move, Enter runs, Esc closes. Esc only closes the menu when no
combo popup inside it is open, so the inner popup closes first.

## 6. Control ids

Headless tests click by id. Tools that existed in the old ribbon keep their `ribbon.*` ids through
`rect_id`; new tools register `toolbar.<id>`, menus `toolbar.menu.<name>`, the gear `toolbar.customise`.
A test that needs a tool which is not on the quick bar opens its menu first, the same way a person would.
