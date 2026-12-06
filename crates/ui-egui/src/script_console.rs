// SPDX-License-Identifier: GPL-3.0-or-later
//! State and execution controller for the floating Script Console (`Ctrl+\``).

use std::collections::VecDeque;

use egui::Pos2;
use serde_json::{Value, json};

use crate::app::FerroSchemUi;
pub use crate::script_console_ui::show_script_console;
use crate::script_snippets::{LUA_RC_LOWPASS_SNIPPET, TCL_PDK_VARS_SNIPPET};
pub use crate::script_snippets::{ScriptLang, ScriptSnippet, starter_snippets};
use crate::types::PythonScriptDelivery;

const MAX_CONSOLE_LOG_ENTRIES: usize = 64;
const MAX_ENTRY_LINES: usize = 200;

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
    pub editor_has_focus: bool,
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
            editor_has_focus: false,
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
            if collapsed {
                self.editor_has_focus = false;
            } else {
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
            self.script_console.editor_has_focus = false;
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
                    && result_val.as_str() != Some("")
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
