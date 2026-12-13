# Chapter 74: A Status Bar and a Startup Layout

This round finished item 9.5 of [the UI components plan](../../plan/ui-components-plan.md), the optional
bottom status bar, and added a Startup setting from the hand test: the app can open with a clean canvas,
with the layout left last time, or with a custom pick of panels and toolbar fold. This chapter walks
through the Rust ideas behind both.

## 1. Mental model

- **`shell/status_bar.rs`** draws the bottom bar from the same group functions as the floating pill
  (`shell/nav_pill.rs`), so the two can never drift apart. A setting picks one or the other.
- **`app/startup.rs`** holds the Startup setting (`StartupLayout`) and `apply_startup_layout`, which the
  desktop and web hosts call once at launch, after the stored layout is restored.
- **`home/prefs_startup.rs`** draws the Startup section of Preferences.

## 2. One set of draw functions, two hosts

The pill already drew each item (zoom, fit, grid, pointer position) with a small function. Making those
`pub(super)` let the status bar reuse them in a list of groups:

```rust
const GROUPS: [Group; 11] = [
    group(show_run_state),
    group(show_save_state),
    group(show_selection),
    // ... zoom, fit, grid, spacing ...
    extra(show_position),
    extra(show_hint),
];
```

`show_fitted` is the toolbar's routine that drops optional groups when space runs out, so a narrow
window keeps the important items without any new code. The bar sits in an
`egui::TopBottomPanel::bottom`, which takes its height out of the central panel, so the canvas fit
needs no change. When the bar is on, the pill's rectangle is set to a zero-height strip along the
canvas bottom, so anything that steers around the pill still finds a value.

## 3. A startup policy applied once, after the restore

The stored layout is still restored as before, so Remember last layout needs no code at all. The other
two choices are applied on top of it:

```rust
const fn target(self) -> Option<Self> {
    match self.mode {
        StartupMode::Remember => None,
        StartupMode::Clean => Some(Self { /* side cards collapsed, menus only */ }),
        StartupMode::Custom => Some(self),
    }
}
```

Returning `Option<Self>` lets one `let Some(target) = ... else { return };` cover Remember, and Clean is
just a fixed custom layout, so both go through the same steps: open each side card if needed, collapse
or expand it through `set_panel_collapsed` (which records the choice the same way a click would, so the
dock rules do not undo it), open or close the console, and set the toolbar fold.

The hosts call it from their launch code, not from `apply_to_ui`, because the settings tests call
`apply_to_ui` on their own and expect the stored layout back unchanged. The web build only applies it when nothing was opened while the
browser storage was still loading, so a window the user already worked in keeps its layout.

`StartupLayout` keeps the custom choices even while another mode is picked, so switching to Custom and
back loses nothing. It derives `Serialize` and `Deserialize` with `#[serde(default)]`, so the web build
stores it as a field and the desktop build writes it as one JSON value; settings saved before it existed
load as Clean.

## 4. Things to remember

- Share draw functions between two hosts instead of copying them.
- Apply a startup policy once, after restoring, and let "remember" be the policy that does nothing.
- Go through the same method a click uses, so other rules see a user's choice.
