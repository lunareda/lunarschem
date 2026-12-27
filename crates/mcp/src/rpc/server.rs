// SPDX-License-Identifier: GPL-3.0-or-later
//! Transport-agnostic MCP JSON-RPC 2.0 server loop (`BufRead`/`Write`) over any
//! [`CommandBackend`].

use std::io::{BufRead, Write};

use lunarschem_engine::{
    Session, assistant_param_refusal, command_edits, is_assistant_allowed_command,
};
use serde_json::{Value, json};

use crate::protocol::{
    ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND, ERR_PARSE, MAX_RPC_LINE_BYTES,
    add_note, format_tool_error, format_tool_result, jsonrpc_err, jsonrpc_ok,
    negotiate_protocol_version, tool_name_to_command_id,
};
use crate::tools::{
    FIND_COMMANDS, OPEN_FILE, RUN_COMMAND, SAVE_FILE, batch_steps, find_commands, listed_tools,
    unlisted_settings,
};

/// Abstraction over a local [`Session`] or a remote live UI control client.
pub trait CommandBackend {
    fn execute(&mut self, command_id: &str, params: &Value) -> Result<Value, String>;

    /// Whether it opens and saves files itself. One that forwards to the app does not: there the
    /// person opens and saves.
    fn has_files(&self) -> bool {
        false
    }

    /// Answer the tool `open_file`.
    fn open_file(&mut self, _params: &Value) -> Result<Value, String> {
        Err("this server opens no files".to_owned())
    }

    /// Answer the tool `save_file`.
    fn save_file(&mut self, _params: &Value) -> Result<Value, String> {
        Err("this server saves no files".to_owned())
    }
}

impl CommandBackend for Session {
    fn execute(&mut self, command_id: &str, params: &Value) -> Result<Value, String> {
        Session::execute(self, command_id, params).map_err(|e| e.to_string())
    }
}

/// Stateful MCP JSON-RPC 2.0 server backed by a [`CommandBackend`].
pub struct McpServer<B: CommandBackend> {
    backend: B,
    initialized: bool,
    max_line_bytes: usize,
    assistant_only: bool,
}

impl<B: CommandBackend> McpServer<B> {
    #[must_use]
    pub const fn new(backend: B) -> Self {
        Self {
            backend,
            initialized: false,
            max_line_bytes: MAX_RPC_LINE_BYTES,
            assistant_only: false,
        }
    }

    /// Serve an AI coding assistant the way the built-in assistant is served:
    /// only commands [`is_assistant_allowed_command`] permits are listed or run,
    /// and every document change becomes one `edit.batch` tagged `"source": "ai"`,
    /// so it waits in review-before-apply when that is on. Without this mode the
    /// server trusts its caller like any other command-line user.
    #[must_use]
    pub const fn assistant_only(mut self) -> Self {
        self.assistant_only = true;
        self
    }

    #[must_use]
    pub const fn with_max_line_bytes(mut self, max_bytes: usize) -> Self {
        self.max_line_bytes = max_bytes;
        self
    }

    #[must_use]
    pub const fn backend(&self) -> &B {
        &self.backend
    }

    pub const fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    #[must_use]
    pub const fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Handle a single parsed JSON-RPC 2.0 request or notification.
    /// Returns `None` for notifications that must not emit a response.
    pub fn handle_request(&mut self, request: &Value) -> Option<Value> {
        let Some(obj) = request.as_object() else {
            return Some(jsonrpc_err(
                Value::Null,
                ERR_INVALID_REQUEST,
                "JSON-RPC request must be an object",
                None,
            ));
        };

        let id = obj.get("id").cloned();

        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return id.map(|req_id| {
                jsonrpc_err(
                    req_id,
                    ERR_INVALID_REQUEST,
                    "`jsonrpc` must be \"2.0\"",
                    None,
                )
            });
        }

        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return id.map(|req_id| {
                jsonrpc_err(req_id, ERR_INVALID_REQUEST, "missing string `method`", None)
            });
        };

        // Notifications have no `id` field and never produce a JSON-RPC response.
        let Some(req_id) = id else {
            if method == "notifications/initialized" {
                self.initialized = true;
            }
            return None;
        };

        let params = obj.get("params").unwrap_or(&Value::Null);
        match method {
            "initialize" => {
                let requested_version = params.get("protocolVersion").and_then(Value::as_str);
                let version = negotiate_protocol_version(requested_version);
                self.initialized = true;
                Some(jsonrpc_ok(
                    req_id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": {
                            "tools": {
                                "listChanged": false
                            }
                        },
                        "serverInfo": {
                            "name": "lunarschem",
                            "version": env!("CARGO_PKG_VERSION"),
                        },
                        "instructions": self.instructions(),
                    }),
                ))
            }
            "ping" => Some(jsonrpc_ok(req_id, json!({}))),
            "tools/list" => {
                let tools = listed_tools(self.assistant_only, self.offers_files());
                Some(jsonrpc_ok(req_id, json!({ "tools": tools })))
            }
            "tools/call" => Some(self.handle_tools_call(req_id, params)),
            other => Some(jsonrpc_err(
                req_id,
                ERR_METHOD_NOT_FOUND,
                format!("unknown JSON-RPC method `{other}`"),
                None,
            )),
        }
    }

    fn handle_tools_call(&mut self, req_id: Value, params: &Value) -> Value {
        let Some(params_obj) = params.as_object() else {
            return jsonrpc_err(
                req_id,
                ERR_INVALID_PARAMS,
                "`tools/call` params must be an object",
                None,
            );
        };
        let Some(tool_name) = params_obj.get("name").and_then(Value::as_str) else {
            return jsonrpc_err(
                req_id,
                ERR_INVALID_PARAMS,
                "missing string `params.name`",
                None,
            );
        };
        let mut arguments = match params_obj.get("arguments") {
            None | Some(Value::Null) => Value::Null,
            Some(v) if v.is_object() => v.clone(),
            Some(_) => {
                return jsonrpc_err(
                    req_id,
                    ERR_INVALID_PARAMS,
                    "`params.arguments` must be a JSON object",
                    None,
                );
            }
        };

        let command_id = match tool_name {
            FIND_COMMANDS => {
                let found = find_commands(&arguments, self.assistant_only);
                return jsonrpc_ok(req_id, format_tool_result(FIND_COMMANDS, &found));
            }
            OPEN_FILE | SAVE_FILE if self.offers_files() => {
                let done = if tool_name == OPEN_FILE {
                    self.backend.open_file(&arguments)
                } else {
                    self.backend.save_file(&arguments)
                };
                let answer = match done {
                    Ok(result) => format_tool_result(tool_name, &result),
                    Err(err) => format_tool_error(err),
                };
                return jsonrpc_ok(req_id, answer);
            }
            RUN_COMMAND => {
                let Some(id) = arguments.get("id").and_then(Value::as_str) else {
                    return jsonrpc_ok(
                        req_id,
                        format_tool_error("give the command's `id`; find_commands lists them"),
                    );
                };
                let Some(command_id) = tool_name_to_command_id(id) else {
                    return jsonrpc_ok(req_id, format_tool_error(self.no_such_command(id)));
                };
                arguments = arguments.get("params").cloned().unwrap_or(Value::Null);
                if !arguments.is_object() && !arguments.is_null() {
                    return jsonrpc_ok(req_id, format_tool_error("`params` must be an object"));
                }
                command_id
            }
            _ => {
                let Some(command_id) = tool_name_to_command_id(tool_name) else {
                    return jsonrpc_err(
                        req_id,
                        ERR_INVALID_PARAMS,
                        format!("unknown tool `{tool_name}`"),
                        None,
                    );
                };
                command_id
            }
        };
        let notes = unlisted_settings(command_id, &arguments);

        if command_id == "script.eval" {
            if !arguments.is_object() {
                arguments = Value::Object(serde_json::Map::new());
            }
            if let Some(obj) = arguments.as_object_mut() {
                obj.insert("source".to_owned(), Value::String("ai".to_owned()));
            }
        }

        let mut answer = self.run(command_id, &arguments);
        for note in notes {
            add_note(&mut answer, note);
        }
        jsonrpc_ok(req_id, answer)
    }

    /// Run a command, held to the assistant's limits when they are on.
    fn run(&mut self, command_id: &str, arguments: &Value) -> Value {
        if self.assistant_only {
            if !is_assistant_allowed_command(command_id) {
                return format_tool_error(format!(
                    "`{command_id}` is kept for the user; an assistant may not run it"
                ));
            }
            if let Some(why) = assistant_param_refusal(command_id, arguments) {
                return format_tool_error(why);
            }
            if let Some(batch) = assistant_batch(command_id, arguments) {
                return match self.backend.execute("edit.batch", &batch) {
                    Ok(result) => format_tool_result("edit.batch", &result),
                    Err(err) => format_tool_error(err),
                };
            }
        }
        match self.backend.execute(command_id, arguments) {
            Ok(result) => {
                let mut answer = format_tool_result(command_id, &result);
                if let Some(note) = self.missing_symbols(command_id, arguments) {
                    add_note(&mut answer, note);
                }
                answer
            }
            Err(err) => format_tool_error(self.explained(command_id, err)),
        }
    }

    /// Say what to do where a command's own words are about something an agent does not see.
    fn explained(&self, command_id: &str, why: String) -> String {
        if command_id.starts_with("sim.") && why.contains("plot must declare at least 1 variable") {
            return "there is nothing to simulate: no part of the open sheet is in its netlist. netlist_spice shows it".to_owned();
        }
        if command_id.starts_with("hdl.") && why.contains("expected `files` or `project_dir`") {
            let open = if self.offers_files() {
                "Open the project's folder with open_file"
            } else {
                "Ask the user to open the project in the app"
            };
            return format!("no project is open, so there are no Verilog or VHDL sources. {open}");
        }
        if command_id == "hdl.layout.report" && why.contains("give `out_dir`") {
            return "give `out_dir`, the full path of the folder of a layout run, such as /home/me/project/layout/counter".to_owned();
        }
        why
    }

    /// A part whose symbol nobody has is placed all the same, as a sheet from elsewhere may have one. An
    /// agent that made the name up has to hear of it at once.
    fn missing_symbols(&mut self, command_id: &str, arguments: &Value) -> Option<String> {
        const PLACE: &str = "sch.instance.place";
        let mut placed = Vec::new();
        let symbol = |params: &Value| params.get("symbol")?.as_str().map(str::to_owned);
        if command_id == PLACE {
            placed.extend(symbol(arguments));
        } else if command_id == "edit.batch" {
            for step in batch_steps(arguments) {
                if step.get("id").and_then(Value::as_str) == Some(PLACE) {
                    placed.extend(step.get("params").and_then(symbol));
                }
            }
        }
        if placed.is_empty() {
            return None;
        }
        let checked = self.backend.execute("erc.run", &Value::Null).ok()?;
        let unknown: Vec<&str> = checked
            .get("issues")?
            .as_array()?
            .iter()
            .filter(|issue| issue.get("rule").and_then(Value::as_str) == Some("unresolved_symbol"))
            .filter_map(|issue| issue.get("message")?.as_str())
            .filter(|message| placed.iter().any(|name| message.contains(name.as_str())))
            .collect();
        (!unknown.is_empty()).then(|| {
            format!(
                "Note: {}. The part has no pins and is not in the netlist. Delete it and use the `id` of a lib_search match.",
                unknown.join("; ")
            )
        })
    }

    fn no_such_command(&self, id: &str) -> String {
        let found = find_commands(&json!({ "query": id }), self.assistant_only);
        let close: Vec<&str> = found
            .get("commands")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|command| command.get("id")?.as_str())
            .collect();
        if close.is_empty() {
            format!("there is no command `{id}`; find_commands lists them")
        } else {
            format!(
                "there is no command `{id}`; close to it: {}",
                close.join(", ")
            )
        }
    }

    /// An assistant gets no files of this computer.
    fn offers_files(&self) -> bool {
        self.backend.has_files() && !self.assistant_only
    }

    /// How the tools fit together, which a client gives its agent with them.
    fn instructions(&self) -> String {
        // An assistant may not start the layout checks.
        let checks = if self.assistant_only {
            "; the user runs DRC and LVS"
        } else {
            ", DRC and LVS"
        };
        let mut text = format!(
            "LunarSchem draws, simulates and lays out circuits. Work in this order. \
             1. Find parts with lib_search and never make up a symbol's name. \
             2. Place and wire them in one edit_batch, with wire ends such as \"R1:P\". \
             3. Check with erc_run, net_list and view_render before you simulate. \
             4. Run sim_run, then sim_measure and sim_plot_render. \
             5. For a layout: open the cell's own schematic, layout_batch, then layout_probe{checks}. \
             Commands without a tool of their own: find_commands shows them and run_command runs them. \
             A run that did not finish is not a pass: read `status`, `problems` and `diagnostics`.",
        );
        if self.assistant_only {
            text.push_str(
                " Your edits may wait for the user's review: an answer with \"staged\": true has changed nothing yet.",
            );
        } else if self.offers_files() {
            text.push_str(
                " Start with open_file, and end with save_file: edits are only in memory until then.",
            );
        } else {
            text.push_str(
                " You work in the app that the user has open; the user opens and saves the files.",
            );
        }
        text
    }

    /// Parse and handle one newline-delimited JSON-RPC frame.
    pub fn handle_line(&mut self, line: &str) -> Option<Value> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(Value::Array(batch)) if !batch.is_empty() => {
                let answers: Vec<Value> = batch
                    .iter()
                    .filter_map(|request| self.handle_request(request))
                    .collect();
                (!answers.is_empty()).then_some(Value::Array(answers))
            }
            Ok(val) => self.handle_request(&val),
            Err(err) => Some(jsonrpc_err(
                Value::Null,
                ERR_PARSE,
                format!("invalid JSON: {err}"),
                None,
            )),
        }
    }

    /// Serve newline-delimited JSON-RPC 2.0 messages over `reader` and `writer` until EOF.
    pub fn serve_io<R: BufRead, W: Write>(
        &mut self,
        mut reader: R,
        mut writer: W,
    ) -> Result<(), String> {
        loop {
            match read_bounded_line(&mut reader, self.max_line_bytes)? {
                LineRead::Eof => break Ok(()),
                LineRead::TooLong => {
                    let err_resp = jsonrpc_err(
                        Value::Null,
                        ERR_INVALID_REQUEST,
                        format!(
                            "JSON-RPC line exceeds maximum size ({} bytes)",
                            self.max_line_bytes
                        ),
                        None,
                    );
                    write_json_line(&mut writer, &err_resp)?;
                }
                LineRead::InvalidUtf8 => {
                    let err_resp = jsonrpc_err(
                        Value::Null,
                        ERR_PARSE,
                        "JSON-RPC line is not valid UTF-8",
                        None,
                    );
                    write_json_line(&mut writer, &err_resp)?;
                }
                LineRead::Line(line) => {
                    if let Some(resp) = self.handle_line(&line) {
                        write_json_line(&mut writer, &resp)?;
                    }
                }
            }
        }
    }
}

/// The `edit.batch` parameters that carry an assistant's document change, or
/// `None` for a command that changes no document (and for `script.eval`, which
/// stages its own changes once tagged).
fn assistant_batch(command_id: &str, arguments: &Value) -> Option<Value> {
    if command_id == "script.eval" {
        return None;
    }
    if command_id == "edit.batch" {
        let mut params = arguments.clone();
        if let Some(obj) = params.as_object_mut() {
            obj.insert("source".to_owned(), Value::String("ai".to_owned()));
        }
        return Some(params);
    }
    command_edits(command_id).then(|| {
        let params = if arguments.is_object() {
            arguments.clone()
        } else {
            json!({})
        };
        json!({
            "label": format!("AI: {command_id}"),
            "source": "ai",
            "commands": [{ "id": command_id, "params": params }],
        })
    })
}

pub enum LineRead {
    Eof,
    Line(String),
    TooLong,
    InvalidUtf8,
}

pub fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> Result<LineRead, String> {
    let mut buf = Vec::new();
    loop {
        let avail = reader
            .fill_buf()
            .map_err(|e| format!("failed to read JSON-RPC input: {e}"))?;
        if avail.is_empty() {
            if buf.is_empty() {
                return Ok(LineRead::Eof);
            }
            break;
        }

        if let Some(nl_pos) = avail.iter().position(|&b| b == b'\n') {
            let segment_len = nl_pos + 1;
            if buf.len().saturating_add(segment_len) > max_bytes {
                reader.consume(segment_len);
                return Ok(LineRead::TooLong);
            }
            buf.extend_from_slice(&avail[..nl_pos]);
            reader.consume(segment_len);
            break;
        }

        let avail_len = avail.len();
        if buf.len().saturating_add(avail_len) > max_bytes {
            reader.consume(avail_len);
            drain_until_newline(reader)?;
            return Ok(LineRead::TooLong);
        }
        buf.extend_from_slice(avail);
        reader.consume(avail_len);
    }

    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    match String::from_utf8(buf) {
        Ok(line) => Ok(LineRead::Line(line)),
        Err(_) => Ok(LineRead::InvalidUtf8),
    }
}

fn drain_until_newline<R: BufRead>(reader: &mut R) -> Result<(), String> {
    loop {
        let avail = reader
            .fill_buf()
            .map_err(|e| format!("failed to drain oversized line: {e}"))?;
        if avail.is_empty() {
            return Ok(());
        }
        if let Some(nl_pos) = avail.iter().position(|&b| b == b'\n') {
            reader.consume(nl_pos + 1);
            return Ok(());
        }
        let n = avail.len();
        reader.consume(n);
    }
}

pub fn write_json_line<W: Write>(writer: &mut W, value: &Value) -> Result<(), String> {
    let line = serde_json::to_string(value).map_err(|e| format!("serialize error: {e}"))?;
    writeln!(writer, "{line}").map_err(|e| format!("failed to write JSON-RPC output: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("failed to flush JSON-RPC output: {e}"))
}
