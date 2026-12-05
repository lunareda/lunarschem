// SPDX-License-Identifier: GPL-3.0-or-later
//! Toggleable, resizable, collapsible floating Script Console (`Ctrl+\``) for
//! running sandboxed Lua/Tcl macros (`script.eval`), starter circuit-generator
//! snippets, and Desktop-only opt-in Python scripts (`PythonRunnerUiState`).

use std::collections::VecDeque;

use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Align2, CursorIcon, FontId, Frame, Id, Key, Layout, Margin, Modifiers, Order, Pos2,
    Rect, RichText, Sense, Stroke, TextEdit, Vec2,
};
use serde_json::{Value, json};

use crate::app::FerroSchemUi;
use crate::icons::{IconId, icon_button, icon_label_button, paint_icon};
use crate::script_highlight::{highlight_script_layout_job, wrapped_line_number_offsets};
use crate::theme::UiTheme;
use crate::types::{PythonRunStatus, PythonScriptDelivery, ShellLayoutSnapshot, primary_mod_label};

const MAX_CONSOLE_LOG_ENTRIES: usize = 64;
const MAX_ENTRY_LINES: usize = 200;
const TAB_SPACES: &str = "    ";
const EDITOR_FONT_SIZE: f32 = 13.0;
const LOG_FONT_SIZE: f32 = 12.5;

/// Active inline/macro language selected in the Script Console.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScriptLang {
    #[default]
    Lua,
    Tcl,
}

impl ScriptLang {
    /// Machine-readable language slug passed to `script.eval`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lua => "lua",
            Self::Tcl => "tcl",
        }
    }

    /// Short display label shown on the Script Console mode toggle.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lua => "Lua",
            Self::Tcl => "Tcl",
        }
    }
}

/// Built-in starter circuit-generator or inspection snippet for the Script Console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptSnippet {
    pub id: &'static str,
    pub label: &'static str,
    pub lang: ScriptLang,
    pub code: &'static str,
}

const LUA_RC_LOWPASS_SNIPPET: &str = r#"-- Build a simulatable RC Low-Pass filter using built-in fundamentals
ferroschem.place("devices/vsource.sym", {-140, 20}, { props = { name = "V1", value = "dc 0 ac 1" } })
ferroschem.place("devices/gnd.sym", {-140, 50})
ferroschem.place("devices/res.sym", {40, -40}, { rot = 3, props = { name = "R1", value = "10k" } })
ferroschem.place("devices/capa.sym", {120, 20}, { props = { name = "C1", value = "100p" } })
ferroschem.place("devices/gnd.sym", {120, 80})
ferroschem.place("devices/code_shown.sym", {-140, -110}, { props = { name = "SPICE", value = ".ac dec 20 10 10Meg" } })

ferroschem.add_wire({-140, -10}, {-140, -40}, { lab = "VIN" })
ferroschem.add_wire({-140, -40}, {10, -40}, { lab = "VIN" })
ferroschem.add_wire({70, -40}, {160, -40}, { lab = "VOUT" })
ferroschem.add_wire({120, -40}, {120, -10}, { lab = "VOUT" })
ferroschem.add_wire({120, 50}, {120, 80}, { lab = "0" })

local nets = ferroschem.nets()
print("Built RC low-pass with " .. #nets.nets .. " nets")
return { instances = #ferroschem.list_instances(), nets = #nets.nets }
"#;

const LUA_DIVIDER_SNIPPET: &str = r#"-- Generate a 3-resistor ladder divider and print SPICE netlist
local values = { "1k", "2k", "3k" }
ferroschem.add_wire({0, -30}, {40, -30}, { lab = "VIN" })
for i, val in ipairs(values) do
    local y = (i - 1) * 60
    ferroschem.place("devices/res.sym", {0, y}, { props = { name = "R" .. i, value = val } })
    local net = (i == #values) and "0" or ("N" .. i)
    ferroschem.add_wire({0, y + 30}, {40, y + 30}, { lab = net })
end
local spice = ferroschem.netlist_spice({})
print(spice.spice)
return { resistors = #values }
"#;

const LUA_INSPECT_SNIPPET: &str = r#"-- Inspect active sheet instances and connectivity
local insts = ferroschem.list_instances()
local nets = ferroschem.nets()
print("Instances: " .. #insts .. ", Nets: " .. #nets.nets)
for _, inst in ipairs(insts) do
    print("  " .. (inst.name or "?") .. " -> " .. (inst.symbol or "?"))
end
return { instances = #insts, nets = #nets.nets }
"#;

const TCL_PDK_VARS_SNIPPET: &str = r#"# Inspect loaded PDK variables and hierarchy path
puts "sim_sch_path = [xschem get sim_sch_path]"
foreach v {SKYWATER_MODELS GF180MCU_MODELS IHP_MODELS} {
    if {[info exists ::$v]} {
        puts "$v = [set ::$v]"
    }
}
expr {1 + 2}
"#;

const TCL_ENG_MATH_SNIPPET: &str = r#"# Engineering notation helpers (matching xschem)
set r [expr {[from_eng 10k] * 2}]
set c [from_eng 100p]
set fc [expr {1.0 / (2.0 * 3.141592653589793 * $r * $c)}]
puts "R = [to_eng $r] ohm"
puts "fc = [to_eng $fc] Hz"
to_eng $fc
"#;

const STARTER_SNIPPETS: &[ScriptSnippet] = &[
    ScriptSnippet {
        id: "lua_rc_lowpass",
        label: "Lua: Build RC Low-Pass",
        lang: ScriptLang::Lua,
        code: LUA_RC_LOWPASS_SNIPPET,
    },
    ScriptSnippet {
        id: "lua_divider",
        label: "Lua: Resistor Ladder + SPICE",
        lang: ScriptLang::Lua,
        code: LUA_DIVIDER_SNIPPET,
    },
    ScriptSnippet {
        id: "lua_inspect",
        label: "Lua: Inspect Instances & Nets",
        lang: ScriptLang::Lua,
        code: LUA_INSPECT_SNIPPET,
    },
    ScriptSnippet {
        id: "tcl_pdk_vars",
        label: "Tcl: Inspect PDK Vars & Path",
        lang: ScriptLang::Tcl,
        code: TCL_PDK_VARS_SNIPPET,
    },
    ScriptSnippet {
        id: "tcl_eng_math",
        label: "Tcl: RC Cutoff (from_eng / to_eng)",
        lang: ScriptLang::Tcl,
        code: TCL_ENG_MATH_SNIPPET,
    },
];

/// Return all built-in starter snippets exposed in the Script Console `Snippets` menu.
#[must_use]
pub const fn starter_snippets() -> &'static [ScriptSnippet] {
    STARTER_SNIPPETS
}

/// One execution entry appended to the Script Console output log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptLogEntry {
    pub id: u64,
    pub header: String,
    pub is_error: bool,
    pub lines: Vec<String>,
}

/// Persistent workspace-wide state for the floating Script Console UI.
#[derive(Debug, Clone)]
pub struct ScriptConsoleUiState {
    pub open: bool,
    pub collapsed: bool,
    pub focus_editor_pending: bool,
    pub lang: ScriptLang,
    pub lua_draft: String,
    pub tcl_draft: String,
    pub editor_fraction: f32,
    pub log: VecDeque<ScriptLogEntry>,
    pub(crate) next_log_id: u64,
    pub(crate) expanded_pos: Option<Pos2>,
    pub(crate) collapsed_pos: Option<Pos2>,
}

impl Default for ScriptConsoleUiState {
    fn default() -> Self {
        Self {
            open: false,
            collapsed: false,
            focus_editor_pending: false,
            lang: ScriptLang::Lua,
            lua_draft: LUA_RC_LOWPASS_SNIPPET.to_owned(),
            tcl_draft: TCL_PDK_VARS_SNIPPET.to_owned(),
            editor_fraction: 0.54,
            log: VecDeque::new(),
            next_log_id: 1,
            expanded_pos: None,
            collapsed_pos: None,
        }
    }
}

impl ScriptConsoleUiState {
    /// Immutable view of the code buffer for the active [`ScriptLang`].
    #[must_use]
    pub fn active_draft(&self) -> &str {
        match self.lang {
            ScriptLang::Lua => &self.lua_draft,
            ScriptLang::Tcl => &self.tcl_draft,
        }
    }

    /// Mutable view of the code buffer for the active [`ScriptLang`].
    pub fn active_draft_mut(&mut self) -> &mut String {
        match self.lang {
            ScriptLang::Lua => &mut self.lua_draft,
            ScriptLang::Tcl => &mut self.tcl_draft,
        }
    }

    /// Switch language and load `code` into that language's draft buffer.
    pub fn load_code(&mut self, lang: ScriptLang, code: impl Into<String>) {
        self.lang = lang;
        *self.active_draft_mut() = code.into();
    }

    /// Append a bounded entry to the console output log.
    pub fn push_log(&mut self, header: impl Into<String>, is_error: bool, lines: Vec<String>) {
        let id = self.next_log_id;
        self.next_log_id = self.next_log_id.saturating_add(1);
        let bounded = if lines.len() > MAX_ENTRY_LINES {
            let mut trimmed: Vec<String> = lines.into_iter().take(MAX_ENTRY_LINES).collect();
            trimmed.push("... (output truncated)".to_owned());
            trimmed
        } else {
            lines
        };
        if self.log.len() >= MAX_CONSOLE_LOG_ENTRIES {
            self.log.pop_front();
        }
        self.log.push_back(ScriptLogEntry {
            id,
            header: header.into(),
            is_error,
            lines: bounded,
        });
    }

    /// Clear all entries in the console output log.
    pub fn clear_log(&mut self) {
        self.log.clear();
    }

    /// Toggle between the full resizable window and the single-line collapsed title card.
    pub fn set_collapsed(&mut self, collapsed: bool) {
        if self.collapsed != collapsed {
            self.collapsed = collapsed;
            if !collapsed {
                self.focus_editor_pending = true;
            }
        }
    }

    /// Record an asynchronous Desktop `.py` script completion or failure in the log.
    pub fn log_python_outcome(
        &mut self,
        run_id: u64,
        outcome: &Result<PythonScriptDelivery, String>,
    ) {
        match outcome {
            Ok(delivery) => {
                let status = if delivery.cancelled {
                    format!("[py #{run_id}] cancelled after {} ms", delivery.duration_ms)
                } else {
                    let code_str = delivery
                        .exit_code
                        .map_or_else(|| "signal".to_owned(), |c| c.to_string());
                    format!(
                        "[py #{run_id}] exit={code_str} ({} ms)",
                        delivery.duration_ms
                    )
                };
                let mut lines = collect_nonempty_lines(&delivery.stdout, "");
                lines.extend(collect_nonempty_lines(&delivery.stderr, "stderr: "));
                let is_error =
                    delivery.cancelled || delivery.exit_code.is_some_and(|code| code != 0);
                self.push_log(status, is_error, lines);
            }
            Err(message) => {
                self.push_log(format!("[py #{run_id}] error"), true, vec![message.clone()]);
            }
        }
    }
}

fn collect_nonempty_lines(raw: &str, prefix: &str) -> Vec<String> {
    raw.lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            if prefix.is_empty() {
                l.to_owned()
            } else {
                format!("{prefix}{l}")
            }
        })
        .collect()
}

fn format_json_result(val: &Value) -> String {
    match val {
        Value::Null => "null".to_owned(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn insert_tab_at_cursor(ctx: &egui::Context, editor_id: Id, draft: &mut String) {
    if let Some(mut state) = TextEdit::load_state(ctx, editor_id)
        && let Some(range) = state.cursor.char_range()
    {
        let char_idx = range.primary.index.min(draft.chars().count());
        let byte_idx = draft
            .char_indices()
            .nth(char_idx)
            .map_or(draft.len(), |(b, _)| b);
        draft.insert_str(byte_idx, TAB_SPACES);
        let next_pos = char_idx + TAB_SPACES.chars().count();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(next_pos))));
        state.store(ctx, editor_id);
    } else {
        draft.push_str(TAB_SPACES);
    }
}

impl FerroSchemUi {
    /// Open and expand the floating Script Console, requesting focus on its code editor.
    pub fn open_script_console(&mut self) {
        if self.script_console.open && self.script_console.collapsed {
            self.script_console.set_collapsed(false);
        } else {
            self.script_console.open = true;
            self.script_console.collapsed = false;
            self.script_console.focus_editor_pending = true;
        }
    }

    /// Toggle the floating Script Console (`Ctrl+\``):
    /// closed -> open & expanded; collapsed -> expand & focus; expanded -> hide.
    pub fn toggle_script_console(&mut self) {
        if !self.script_console.open {
            self.script_console.open = true;
            self.script_console.collapsed = false;
            self.script_console.focus_editor_pending = true;
        } else if self.script_console.collapsed {
            self.script_console.set_collapsed(false);
        } else {
            self.script_console.open = false;
        }
    }

    /// Request the host to pick a `.lua` or `.tcl` script file to load and execute.
    pub fn request_open_script_file(&mut self) {
        self.platform_requests
            .push(crate::tabs::PlatformRequest::OpenScriptFileDialog);
    }

    /// Load a user-selected `.lua` or `.tcl` script into the console and run it immediately.
    pub fn deliver_script_file_and_run(&mut self, name: &str, code: &str) {
        let lower = name.trim().to_ascii_lowercase();
        let lang = if lower.ends_with(".tcl") {
            ScriptLang::Tcl
        } else {
            ScriptLang::Lua
        };
        self.open_script_console();
        self.script_console.load_code(lang, code);
        self.run_script_console();
    }

    /// Execute the active Script Console buffer through `Session::execute("script.eval", ...)`
    /// and append stdout, return value, and summary metadata to the console output log.
    pub fn run_script_console(&mut self) {
        let lang = self.script_console.lang;
        let code = self.script_console.active_draft().to_owned();
        if code.trim().is_empty() {
            self.script_console.push_log(
                format!("[{}] empty script", lang.label()),
                true,
                vec!["Enter a script before running.".to_owned()],
            );
            return;
        }

        let res = self.session.execute(
            "script.eval",
            &json!({
                "lang": lang.as_str(),
                "code": code,
                "label": format!("{} Console", lang.label()),
            }),
        );

        match res {
            Ok(val) => {
                self.sync_from_revision();
                let mut lines = Vec::new();
                if let Some(arr) = val.get("stdout").and_then(Value::as_array) {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            lines.push(s.to_owned());
                        } else {
                            lines.push(item.to_string());
                        }
                    }
                }
                if let Some(result_val) = val.get("result")
                    && !result_val.is_null()
                {
                    lines.push(format!("=> {}", format_json_result(result_val)));
                }
                let cmds = val
                    .get("commands_executed")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let mutated = val.get("mutated").and_then(Value::as_bool).unwrap_or(false);
                let header = if mutated {
                    format!("[{}] ok ({cmds} cmds, schematic updated)", lang.label())
                } else {
                    format!("[{}] ok ({cmds} cmds)", lang.label())
                };
                self.script_console.push_log(header, false, lines);
            }
            Err(err) => {
                self.script_console.push_log(
                    format!("[{}] error", lang.label()),
                    true,
                    vec![err.to_string()],
                );
            }
        }
    }
}

fn clamp_pos_in_canvas(pos: Pos2, canvas_rect: Rect, width: f32, height: f32) -> Pos2 {
    let max_x = (canvas_rect.right() - width - 8.0).max(canvas_rect.left() + 8.0);
    let max_y = (canvas_rect.bottom() - height - 8.0).max(canvas_rect.top() + 8.0);
    Pos2::new(
        pos.x.clamp(canvas_rect.left() + 8.0, max_x),
        pos.y.clamp(canvas_rect.top() + 8.0, max_y),
    )
}

/// Render the resizable, collapsible floating Script Console window (or collapsed title card).
pub fn show_script_console(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    if !ui_state.script_console.open {
        return;
    }

    if ui_state.script_console.collapsed {
        show_collapsed_title_card(ui_state, ctx, theme, canvas_rect, layout);
        return;
    }

    show_expanded_console_window(ui_state, ctx, theme, canvas_rect, layout);
}

fn show_collapsed_title_card(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    const COLLAPSED_W: f32 = 224.0;
    const COLLAPSED_H: f32 = 38.0;

    let fallback = Pos2::new(
        (canvas_rect.center().x - COLLAPSED_W * 0.5).max(canvas_rect.left() + 12.0),
        layout
            .nav_pill_rect
            .map_or(canvas_rect.bottom() - 96.0, |r| {
                r.top() - COLLAPSED_H - 10.0
            })
            .max(canvas_rect.top() + 56.0),
    );
    let default_pos = clamp_pos_in_canvas(
        ui_state
            .script_console
            .collapsed_pos
            .unwrap_or_else(|| ui_state.script_console.expanded_pos.unwrap_or(fallback)),
        canvas_rect,
        COLLAPSED_W,
        COLLAPSED_H,
    );

    let mut expand_clicked = false;
    let mut close_clicked = false;

    let mut win = egui::Window::new("Script Console Collapsed")
        .id(Id::new("floating_script_console_collapsed"))
        .title_bar(false)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .constrain_to(canvas_rect)
        .default_pos(default_pos)
        .fixed_size(Vec2::new(COLLAPSED_W, COLLAPSED_H))
        .frame(theme.card_frame());
    if let Some(pos) = ui_state.script_console.collapsed_pos {
        win = win.current_pos(clamp_pos_in_canvas(
            pos,
            canvas_rect,
            COLLAPSED_W,
            COLLAPSED_H,
        ));
    }

    let inner = win.show(ctx, |ui| {
        ui.set_width(COLLAPSED_W - 22.0);
        ui.horizontal(|ui| {
            let (icon_rect, icon_resp) =
                ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
            paint_icon(ui.painter(), icon_rect, IconId::Terminal, theme.accent);
            icon_resp.on_hover_cursor(CursorIcon::Grab);

            let title_resp = ui
                .add(egui::Label::new(RichText::new("Script Console").strong()).selectable(false))
                .on_hover_cursor(CursorIcon::Grab);
            layout.register_rect("script_console.title", title_resp.rect);

            ui.add(
                egui::Label::new(
                    RichText::new(ui_state.script_console.lang.label())
                        .small()
                        .color(theme.text_muted),
                )
                .selectable(false),
            )
            .on_hover_cursor(CursorIcon::Grab);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close_resp = icon_button(
                    ui,
                    IconId::Close,
                    "Close [Esc / Ctrl+`]",
                    theme.text_muted,
                    true,
                );
                if close_resp.clicked() {
                    close_clicked = true;
                }
                layout.register_rect("script_console.close", close_resp.rect);

                let expand_resp = icon_button(
                    ui,
                    IconId::ChevronDown,
                    "Expand Script Console",
                    theme.text_primary,
                    true,
                );
                if expand_resp.clicked() {
                    expand_clicked = true;
                }
                layout.register_rect("script_console.collapse", expand_resp.rect);
            });
        });
    });

    if let Some(win_resp) = inner {
        ui_state.script_console.collapsed_pos = Some(win_resp.response.rect.min);
        layout.script_console_rect = Some(win_resp.response.rect);
    }

    if expand_clicked {
        ui_state.script_console.set_collapsed(false);
    }
    if close_clicked {
        ui_state.script_console.open = false;
    }
}

fn show_expanded_console_window(
    ui_state: &mut FerroSchemUi,
    ctx: &egui::Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let default_w = (canvas_rect.width() * 0.50).clamp(360.0, 620.0);
    let default_h = (canvas_rect.height() * 0.48).clamp(260.0, 440.0);
    let top_limit = layout
        .ribbon_rect
        .map_or(canvas_rect.top() + 56.0, |r| r.bottom() + 8.0);
    let bottom_y = layout
        .nav_pill_rect
        .map_or(canvas_rect.bottom() - 56.0, |r| r.top() - 10.0);
    let fallback_pos = clamp_pos_in_canvas(
        Pos2::new(
            (canvas_rect.center().x - default_w * 0.5).max(canvas_rect.left() + 12.0),
            (bottom_y - default_h).max(top_limit),
        ),
        canvas_rect,
        default_w,
        default_h,
    );

    let editor_id = Id::new("script_console_code_editor");
    let editor_has_focus = ctx.memory(|m| m.has_focus(editor_id));
    let mod_key = primary_mod_label();
    let run_shortcut = editor_has_focus
        && ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::Enter)
                || i.consume_key(Modifiers::CTRL, Key::Enter)
        });
    if editor_has_focus && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
        insert_tab_at_cursor(ctx, editor_id, ui_state.script_console.active_draft_mut());
    }

    let mut run_clicked = run_shortcut;
    let mut run_lua_file_clicked = false;
    let mut run_py_clicked = false;
    let mut cancel_py_clicked = false;
    let mut collapse_clicked = false;
    let mut close_clicked = false;
    let mut clear_clicked = false;
    let mut picked_snippet: Option<(ScriptLang, &'static str)> = None;

    let win = egui::Window::new("Script Console")
        .id(Id::new("floating_script_console"))
        .title_bar(false)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .movable(true)
        .constrain_to(canvas_rect)
        .default_pos(fallback_pos)
        .default_size(Vec2::new(default_w, default_h))
        .min_size(Vec2::new(340.0, 220.0))
        .max_size(Vec2::new(
            (canvas_rect.width() - 16.0).max(360.0),
            (canvas_rect.height() - 16.0).max(240.0),
        ))
        .frame(theme.card_frame())
        .show(ctx, |ui| {
            ui.set_min_width(316.0);

            // Header bar: icon, draggable title, language switcher, snippets menu, collapse, close.
            ui.horizontal(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                paint_icon(ui.painter(), icon_rect, IconId::Terminal, theme.accent);
                let title_resp = ui
                    .add(
                        egui::Label::new(RichText::new("Script Console").strong())
                            .selectable(false),
                    )
                    .on_hover_cursor(CursorIcon::Grab);
                layout.register_rect("script_console.title", title_resp.rect);

                ui.separator();
                for lang in [ScriptLang::Lua, ScriptLang::Tcl] {
                    let selected = ui_state.script_console.lang == lang;
                    let resp = ui.selectable_label(selected, lang.label());
                    if resp.clicked() {
                        ui_state.script_console.lang = lang;
                    }
                    layout
                        .register_rect(format!("script_console.lang.{}", lang.as_str()), resp.rect);
                }

                let snippets_resp = ui.menu_button("Snippets", |ui| {
                    for snippet in starter_snippets() {
                        if ui.button(snippet.label).clicked() {
                            picked_snippet = Some((snippet.lang, snippet.code));
                            ui.close_menu();
                        }
                        layout.register(format!("script_console.snippet.{}", snippet.id));
                    }
                });
                layout.register_rect("script_console.snippets", snippets_resp.response.rect);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close_resp = icon_button(
                        ui,
                        IconId::Close,
                        "Close [Esc / Ctrl+`]",
                        theme.text_muted,
                        true,
                    );
                    if close_resp.clicked() {
                        close_clicked = true;
                    }
                    layout.register_rect("script_console.close", close_resp.rect);

                    let collapse_resp = icon_button(
                        ui,
                        IconId::ChevronUp,
                        "Collapse to Title Card",
                        theme.text_primary,
                        true,
                    );
                    if collapse_resp.clicked() {
                        collapse_clicked = true;
                    }
                    layout.register_rect("script_console.collapse", collapse_resp.rect);
                });
            });

            ui.separator();

            // Split remaining vertical space between code editor and output log.
            let avail_h = ui.available_height().max(168.0);
            let split_avail = (avail_h - 68.0).max(100.0);
            let min_editor = 60.0_f32.min(split_avail * 0.4);
            let max_editor = (split_avail - 48.0).max(min_editor);
            let editor_h = (split_avail * ui_state.script_console.editor_fraction)
                .clamp(min_editor, max_editor);
            let log_h = (split_avail - editor_h).max(48.0);

            let editor_font = FontId::monospace(EDITOR_FONT_SIZE);
            let active_lang = ui_state.script_console.lang;
            let theme_snapshot = *theme;

            // Rich syntax-highlighted code editor + wrap-aware line-number gutter.
            Frame::new()
                .fill(theme.surface_base)
                .stroke(Stroke::new(1.0_f32, theme.border_subtle))
                .corner_radius(egui::CornerRadius::same(4))
                .inner_margin(Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("script_console_editor_scroll")
                        .auto_shrink([false, false])
                        .min_scrolled_height(editor_h)
                        .max_height(editor_h)
                        .show(ui, |ui| {
                            let digits = ui_state
                                .script_console
                                .active_draft()
                                .split('\n')
                                .count()
                                .max(1)
                                .to_string()
                                .len()
                                .max(2);
                            let gutter_w = (digits as f32) * (EDITOR_FONT_SIZE * 0.62) + 8.0;
                            let mut layouter = |ui: &egui::Ui, buf: &str, wrap_width: f32| {
                                let job = highlight_script_layout_job(
                                    active_lang,
                                    buf,
                                    wrap_width,
                                    editor_font.clone(),
                                    &theme_snapshot,
                                );
                                ui.fonts(|f| f.layout_job(job))
                            };

                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (gutter_rect, _) = ui
                                    .allocate_exact_size(Vec2::new(gutter_w, 1.0), Sense::hover());
                                let draft = ui_state.script_console.active_draft_mut();
                                let output = TextEdit::multiline(draft)
                                    .id(editor_id)
                                    .frame(false)
                                    .font(editor_font.clone())
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(1)
                                    .layouter(&mut layouter)
                                    .show(ui);
                                if ui_state.script_console.focus_editor_pending {
                                    output.response.request_focus();
                                    ui_state.script_console.focus_editor_pending = false;
                                }
                                layout.register_rect("script_console.editor", output.response.rect);

                                let line_top = gutter_rect.top();
                                let line_bottom =
                                    output.response.rect.bottom().max(gutter_rect.bottom());
                                ui.painter().line_segment(
                                    [
                                        Pos2::new(gutter_rect.right() - 1.0, line_top),
                                        Pos2::new(gutter_rect.right() - 1.0, line_bottom),
                                    ],
                                    Stroke::new(1.0_f32, theme.border_subtle),
                                );
                                for (line_no, rel_y) in wrapped_line_number_offsets(&output.galley)
                                {
                                    ui.painter().text(
                                        Pos2::new(
                                            gutter_rect.right() - 5.0,
                                            output.galley_pos.y + rel_y,
                                        ),
                                        Align2::RIGHT_TOP,
                                        line_no.to_string(),
                                        editor_font.clone(),
                                        theme.text_muted,
                                    );
                                }
                            });
                        });
                });

            ui.add_space(4.0);

            // Action toolbar: Run [mod+Enter], Desktop-only Run .py... / Cancel, Clear.
            ui.horizontal(|ui| {
                let run_resp = icon_label_button(
                    ui,
                    IconId::Play,
                    &format!("Run [{mod_key}Enter]"),
                    false,
                    theme.accent,
                );
                if run_resp.clicked() {
                    run_clicked = true;
                }
                layout.register_rect("script_console.run", run_resp.rect);

                let run_lua_resp =
                    icon_label_button(ui, IconId::Upload, "Run .lua...", false, theme.text_primary)
                        .on_hover_text("Pick and run a local .lua or .tcl script file");
                if run_lua_resp.clicked() {
                    run_lua_file_clicked = true;
                }
                layout.register_rect("script_console.run_lua", run_lua_resp.rect);

                if ui_state.web_sim.is_none() {
                    match &ui_state.python_runner.status {
                        PythonRunStatus::Running { script_name, .. } => {
                            ui.label(
                                RichText::new(format!("Running {script_name}..."))
                                    .small()
                                    .color(theme.accent),
                            );
                            let cancel_resp = icon_label_button(
                                ui,
                                IconId::Stop,
                                "Cancel .py",
                                false,
                                theme.danger,
                            );
                            if cancel_resp.clicked() {
                                cancel_py_clicked = true;
                            }
                            layout.register_rect("script_console.cancel_python", cancel_resp.rect);
                        }
                        _ => {
                            let py_resp = icon_label_button(
                                ui,
                                IconId::Upload,
                                "Run .py...",
                                false,
                                theme.text_primary,
                            );
                            if py_resp.clicked() {
                                run_py_clicked = true;
                            }
                            layout.register_rect("script_console.run_python", py_resp.rect);
                        }
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let clear_resp =
                        icon_label_button(ui, IconId::Trash, "Clear", false, theme.text_muted);
                    if clear_resp.clicked() {
                        clear_clicked = true;
                    }
                    layout.register_rect("script_console.clear", clear_resp.rect);
                });
            });

            // Draggable horizontal divider between editor/toolbar and output log.
            let (split_rect, split_resp) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().max(60.0), 8.0),
                Sense::click_and_drag(),
            );
            layout.register_rect("script_console.splitter", split_rect);
            if split_resp.hovered() || split_resp.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            }
            let grip_color = if split_resp.dragged() || split_resp.hovered() {
                theme.accent
            } else {
                theme.border_subtle
            };
            ui.painter().line_segment(
                [
                    Pos2::new(split_rect.left() + 4.0, split_rect.center().y),
                    Pos2::new(split_rect.right() - 4.0, split_rect.center().y),
                ],
                Stroke::new(1.0_f32, theme.border_subtle),
            );
            ui.painter().line_segment(
                [
                    Pos2::new(split_rect.center().x - 22.0, split_rect.center().y),
                    Pos2::new(split_rect.center().x + 22.0, split_rect.center().y),
                ],
                Stroke::new(2.5_f32, grip_color),
            );
            if split_resp.dragged() {
                let next_editor_h = editor_h + split_resp.drag_delta().y;
                ui_state.script_console.editor_fraction =
                    (next_editor_h / split_avail).clamp(0.20, 0.80);
            }

            // Full-width scrollable output log with comfortable monospace font size.
            let log_font = FontId::monospace(LOG_FONT_SIZE);
            egui::ScrollArea::vertical()
                .id_salt("script_console_log_scroll")
                .auto_shrink([false, false])
                .min_scrolled_height(log_h)
                .max_height(log_h)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if ui_state.script_console.log.is_empty() {
                        ui.label(
                            RichText::new("Output from Lua, Tcl, and Python scripts appears here.")
                                .font(log_font.clone())
                                .color(theme.text_muted),
                        );
                        return;
                    }
                    for entry in &ui_state.script_console.log {
                        let hdr_color = if entry.is_error {
                            theme.danger
                        } else {
                            theme.accent
                        };
                        ui.label(
                            RichText::new(&entry.header)
                                .font(log_font.clone())
                                .color(hdr_color),
                        );
                        for line in &entry.lines {
                            let line_color = if entry.is_error {
                                theme.danger
                            } else {
                                theme.text_primary
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(line).font(log_font.clone()).color(line_color),
                                )
                                .wrap(),
                            );
                        }
                    }
                });
        });

    if let Some(inner) = win {
        ui_state.script_console.expanded_pos = Some(inner.response.rect.min);
        layout.script_console_rect = Some(inner.response.rect);
    }

    if let Some((lang, code)) = picked_snippet {
        ui_state.script_console.load_code(lang, code);
        ui_state.script_console.focus_editor_pending = true;
    }
    if clear_clicked {
        ui_state.script_console.clear_log();
    }
    if run_clicked {
        ui_state.run_script_console();
    }
    if run_lua_file_clicked {
        ui_state.request_open_script_file();
    }
    if run_py_clicked {
        ui_state.request_run_python_script(None, 30_000);
    }
    if cancel_py_clicked {
        ui_state.request_cancel_python_script();
    }
    if collapse_clicked {
        ui_state.script_console.set_collapsed(true);
    }
    if close_clicked {
        ui_state.script_console.open = false;
    }
}
