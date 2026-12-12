# Chapter 72: Text Roles, One Preferences Body and a Palette That Remembers

Phase 9 of [the UI components plan](../../plan/ui-components-plan.md) polished the everyday parts of the
app: smaller headings and a 13 pt default, font sizes set by role, the command palette with icons and
shortcuts, Preferences reachable from a top bar gear, Run or Stop in the top bar and a hint on an empty
document. This chapter walks through the Rust ideas behind it.

## 1. Mental model

- **`style/typography.rs`** owns the sizes: the base size, Compact, and three role overrides. Every other
  size is derived from those in one function.
- **`style/text_roles.rs`** turns a role into a `FontId` for code that paints text itself, such as the
  waveform plot.
- **`home/prefs.rs`** draws the Preferences body once; the Home page and the floating dialog both call it.
- **`shell/command_palette.rs`**, **`shell/top_sim.rs`**, **`shell/preferences_panel.rs`** and
  **`shell/empty_hint.rs`** are thin: each looks things up in the tool table (`shell/tools.rs`) and acts
  through `tool_actions::run`, so the toolbar, the palette and the top bar never disagree.

## 2. `Option<f32>` as "follow the base size"

A role size is either chosen by the user or follows the base size:

```rust
pub struct TypographyConfig {
    pub ui_size: f32,
    pub compact: bool,
    #[serde(default)]
    pub header_size: Option<f32>,
    // sub_header_size and label_size alike
}
```

`None` means Auto. One method, `roles()`, resolves all of them at once into a `TextRoles` value, and every
caller reads from that, so there is no second place where a scale can drift. The Preferences row turns an
Auto checkbox into `None` or `Some(current)`, so unticking Auto starts the slider where the text already
is.

`#[serde(default)]` on each new field means a settings file written before phase 9 still loads: a missing
field is simply Auto.

## 3. Moving stored settings forward exactly once

The old default was 14 pt in Inter. A user who never touched it should get the new 13 pt default in the
egui font; a user who chose 14 pt on purpose cannot be told apart, so the plan accepts moving both. A
version number makes it happen once:

```rust
pub const TYPOGRAPHY_VERSION: u32 = 1;

pub fn migrate_typography(stored_version: u32, ui_font: &mut String, ui_size: &mut f32) {
    if stored_version >= TYPOGRAPHY_VERSION {
        return;
    }
    // 14 becomes 13, inter becomes classic_egui
}
```

The desktop and web stores both save `typography_version`, so a user who picks 14 pt again after the
move keeps it. The function takes plain `&mut` values rather than a whole settings struct, so both hosts,
with different structs, share it.

## 4. One body, two frames

The Preferences settings used to be drawn inside the Home page function. Splitting the frame from the body
gives one function with two callers:

```rust
pub(crate) fn show_home_preferences(...) { /* page title */ preferences_body(ui_state, ui, theme, layout); }
// shell/preferences_panel.rs draws a dialog header, a scroll area, then the same preferences_body
```

A test opens Preferences with Ctrl/Cmd+, over a document and from the gear on Home and checks that the
same controls are drawn both times.

## 5. A list row that leaves room for an icon

`ListRow` gained `icon(Option<IconId>)`. Calling it with `None` still reserves the space, so labels line
up whether or not a command has an icon. A `section` label draws a small muted heading above the first
row of each group without changing row indices, so arrow keys and Enter keep working exactly as before.

The palette orders rows with a pure function, which is what the unit test checks:

```rust
fn order_entries(entries: Vec<PaletteEntry>, recent: &[String], show_recent: bool)
    -> Vec<(PaletteEntry, String)>
```

Recent commands come first, in the order they were used, but only while the search is empty. The rest
are sorted by category with a stable sort, so commands keep their engine order inside a group.

## 6. Acting through the tool table

The top bar's Run button does not call the simulator itself. It finds the `sim.run` tool and asks
`tool_actions::enabled` and `tool_actions::run`, the same calls the quick bar makes. The empty-document
hint does the same for Part Search, Wire, Pin, Line and Rect. When a tool's rules change, every button
that shows it changes with it.

## 7. Practice

1. Give the command palette a "Clear recent" entry and decide whether it belongs in the engine.
2. Add a fifth text role for menu items and list every place that should use it.
3. Why does the empty-document hint step aside while a drawing tool is active?
