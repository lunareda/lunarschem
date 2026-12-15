# Chapter 94: AI Providers in Preferences and a Clean Chat Panel

Chapters 92 and 93 added two kinds of AI tool found on the user's computer. They lived in the
Assistant panel, next to the endpoint form, the key field and the chat. That made the panel a
settings page with a chat at the bottom. This chapter moves every setting into Preferences > AI,
keeps one saved list of providers, and leaves the panel with a provider picker, a model picker and
the conversation. It also covers the engine changes that make the model's first edits land where
they should.

## One list of providers

`crates/assistant/src/providers.rs` holds `AiSettings`: a list of `AiProvider` values, the id of the
active one and the panel's Compact switch. A provider is one of three kinds, written as a tagged
enum so the saved JSON names its kind:

```rust
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AiProviderKind {
    Endpoint { protocol: ProviderKind, endpoint_url: String },
    LocalRunner { runner_id: String, endpoint_url: String, needs_key: bool },
    CodingAssistant { assistant_id: String },
}
```

Every provider has `show_in_chat`, a model list and the picked model. `config_for` turns a provider
and model into the `AssistantConfig` the chat session uses, and returns `None` for a coding
assistant, which has its own session (chapter 93).

Endpoints are the ones the user adds. The first keeps the old key slot, so a key saved before this
change still works; later ones get a slot of their own under `ferroschem.assistant.provider.`.
Runners and coding assistants come from Detect. `merge_detection` adds what a look-up found and
keeps what the user chose: a re-detect never switches a provider back on, never changes its picked
model, and never removes one. A runner joins the chat picker on its own only when it is ready with
a model; one that needs a key or has no models is listed but off. Removing a found tool switches it
off instead, since the next look-up would bring it back.

`repair_active` is the one rule that keeps the panel honest: the active provider must be shown in
chat. When the user switches the active one off, the first provider still shown takes its place,
and an open coding assistant session ends with it.

## Saved with the other preferences

The desktop's `DesktopPreferences` and the web build's stored preferences gained an `ai` field that
is the whole `AiSettings`. Reading is tolerant: a file from before this change, or one whose `ai`
value does not parse, opens with an empty list and every other preference intact. Keys are not in
this file. They stay in the keychain (desktop) or browser storage (web), and the panel asks for a
slot at most once per launch (`request_secret_slot` keeps the set of slots already asked for).

Auto mode is not saved. It is the engine's review setting turned off (`ai.config.set
review_before_apply false`), and each launch starts in Review on purpose: edits that apply without
a look should be a choice made in the session where they happen.

## The panel

The panel now draws, from top to bottom:

- a provider picker with only the providers shown in chat, and a model picker for the active one
  (a coding assistant has none); with nothing set up, one "Set up AI" button that opens
  Preferences > AI;
- a Review / Auto switch and a Compact switch;
- the conversation as bubbles: the user's on the right, answers on the left with Copy, and Retry
  on the last answer; tool calls as single quiet lines; a spinner while a turn runs;
- four starter prompts when the chat is empty;
- the composer, where Enter sends and Shift+Enter starts a new line.

Enter is taken before the text field sees it. The field's id is known, so the panel checks focus
and calls `consume_key(Modifiers::NONE, Key::Enter)`. That call ignores an extra Shift, so the panel
looks at the key event first and leaves Shift+Enter to the field as a new line.

The field stays editable while an answer is on its way; only sending waits. egui takes the keyboard
focus away from a disabled widget, and with no field focused the next words typed are canvas
shortcuts: "r" rotates the selected part.

A bubble is drawn in a row so it can sit left or right. Text in a row does not wrap by itself, so
`bubbles.rs` lays the text out to the bubble's width first and stacks the footer below it.

Answers are Markdown. [`markdown/parse.rs`](../../crates/ui-egui/src/assistant/markdown/parse.rs)
turns them, with `pulldown-cmark` (MIT), into a small list of blocks (headings, paragraphs, nested
lists, quotes, code, rules, tables), and [`markdown.rs`](../../crates/ui-egui/src/assistant/markdown.rs)
draws those with the theme colours and text roles; a code block has its
own Copy button, while the bubble's Copy still copies the raw text. Model output is treated as
hostile: raw HTML shows as plain text, an image shows as its alt text and is never loaded, only
`http`, `https` and `mailto` links open (in a new tab), and the text, nesting, block count and
table size are capped. A link is one section of the paragraph's text layout, so a click finds the
glyph under the pointer and opens that section's address. The parse is kept in egui's frame cache,
so an unchanged answer is not parsed again on every repaint, and a half-streamed answer with an
open code fence is just a code block that runs to the end. The user's own messages stay plain.

Picking a coding assistant in the provider picker starts it; picking anything else ends it. The
assistant's own conversation uses the same bubbles. A coding assistant still asks before it uses
its own tools, in either mode, because those tools reach files outside the schematic.

## Edits that land where they should

The first hand test showed three problems with a model's first edit: its `edit_batch` call failed,
it put a capacitor on top of a resistor, and its wires stopped short of the pins.

**Batch steps.** The schema for `edit.batch` and `ai.proposal.stage` listed `commands` as an array
of anything. Models filled it with every shape they knew: `{"command": ..., "arguments": ...}`,
`{"tool": "sch_wire_add", "input": "{...}"}`, parameters next to the id. `normalize_batch_item` in
`crates/engine/src/changes/review.rs` now reads the common spellings of the id and the parameters,
parses parameters sent as a JSON string, and maps tool names with underscores to their dotted
command ids. The schema now types each item as `{id, params}` with an example, and any error shows
that example.

**Placement.** `sch.instance.place` takes `pos: "auto"` (the default when `pos` is left out) and an
optional `near` instance. `auto_place` in `crates/engine/src/editing/placement.rs` tries spots
beside `near` (right, below, left, above), or to the right of the drawing, in rings that grow by
one grid step, and keeps the first one whose bounds, with a margin, touch no other instance and no
wire.

**Pins.** A wire end may be a pin reference, `"R1:2"` or `{"pin": "C1:1"}`. `resolve_pin_ref`
matches the pin by name first and then by its 1-based number, and an unknown pin lists the pins the
instance has. Pin ends are not snapped to the grid, since the pin itself is the target, and a wire
with a pin end finds its own way round the parts by default (chapter 19). `doc.instances` now returns each instance's
bounds and its pins with their positions, so the model can read where things are before it draws.

**Names.** `sch.instance.place` refuses a `name` another part already has and suggests a free one,
because a pin reference such as `"R2:1"` must mean one part. The place tool passes
`name_in_use: "next"` to number the parts on instead. Net labels and ports may share a name.

The system prompt says all of this in a few lines: place without `pos` and with `near`, wire to pin
references, read `doc.instances` first.

## Tests

- `crates/engine/tests/ai_placement.rs`: placed parts never overlap, wires end exactly on pins by
  every reference form, a wire between any two pins shorts no part and joins no other net, a name is
  used once, and batches in the shapes models send apply as one undo step.
- `crates/assistant/src/providers.rs` unit tests: endpoint ids and slots, the active rule, and
  merging look-ups.
- `crates/ui-egui/tests/assistant_providers.rs`: a look-up fills the list, the picker offers only
  what is shown, picking a provider and model sets the chat up, the panel holds no settings fields,
  and auto mode, Retry, Enter, Shift+Enter, typing during a turn and the starters work.
- The desktop preferences test saves and reloads the list, its switches and the active provider.
- `crates/ui-egui/src/assistant/markdown/parse.rs` unit tests: the main block types parse into the
  render model, HTML and images stay text and unsafe links do not open, and an open fence, deep
  nesting and a huge answer parse within the caps without a panic.
