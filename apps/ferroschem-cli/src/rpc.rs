// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli rpc` — stateful newline-delimited JSON-RPC 2.0 server over stdio.
//!
//! Speaks the same `ping` / `execute` JSON-RPC 2.0 protocol as `ControlServer`
//! (plus `shutdown` for clean process exit), enabling `python/ferroschem/`'s
//! `ferroschem.headless()` client to drive one persistent in-memory `Session`.

use ferroschem_files::AssetSearch;
use std::collections::BTreeSet;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferroschem_engine::{NativeLibraryProvider, Session};
use ferroschem_mcp::protocol::{
    ERR_COMMAND_FAILED, ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND, ERR_PARSE,
    MAX_RPC_LINE_BYTES, jsonrpc_err, jsonrpc_ok,
};
use ferroschem_mcp::{LineRead, read_bounded_line, write_json_line};
use ferroschem_sim::NativeNgspiceBackend;
use serde_json::{Value, json};

use crate::assets::{
    autoload_hierarchy_for_netlist, autoload_referenced_symbols, autoload_subcircuit_for_instance,
    build_search_dirs, open_session_from_file_with_project, preload_symbols_from_commands,
};
use crate::print_usage;

pub(crate) struct RpcCliArgs {
    pub(crate) open_file: Option<PathBuf>,
    pub(crate) doc_name: Option<String>,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
    pub(crate) rcfile: Option<PathBuf>,
    pub(crate) project: Option<PathBuf>,
    pub(crate) no_rcfile: bool,
    pub(crate) help_only: bool,
}

fn next_flag_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("missing value after `{flag}`"))
}

pub(crate) fn parse_rpc_args(args: &[String]) -> Result<RpcCliArgs, String> {
    let mut open_file: Option<PathBuf> = None;
    let mut explicit_new = false;
    let mut doc_name: Option<String> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
    let mut rcfile: Option<PathBuf> = None;
    let mut project: Option<PathBuf> = None;
    let mut no_rcfile = false;

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "--open" => {
                open_file = Some(PathBuf::from(next_flag_value(args, &mut i, "--open")?));
            }
            "--new" => explicit_new = true,
            "--name" => doc_name = Some(next_flag_value(args, &mut i, "--name")?),
            "--lib" => lib_dirs.push(PathBuf::from(next_flag_value(args, &mut i, "--lib")?)),
            "--descend" => descend_path.push(next_flag_value(args, &mut i, "--descend")?),
            "--rcfile" => rcfile = Some(PathBuf::from(next_flag_value(args, &mut i, "--rcfile")?)),
            "--project" => {
                project = Some(PathBuf::from(next_flag_value(args, &mut i, "--project")?));
            }
            "--no-rcfile" => no_rcfile = true,
            "--help" | "-h" => {
                print_usage();
                return Ok(RpcCliArgs {
                    open_file: None,
                    doc_name: None,
                    lib_dirs: Vec::new(),
                    descend_path: Vec::new(),
                    rcfile: None,
                    project: None,
                    no_rcfile: false,
                    help_only: true,
                });
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag `{flag}`"));
            }
            positional => {
                return Err(format!("unexpected positional argument `{positional}`"));
            }
        }
        i += 1;
    }

    if explicit_new && open_file.is_some() {
        return Err("cannot pass both `--open` and `--new`".to_owned());
    }

    Ok(RpcCliArgs {
        open_file,
        doc_name,
        lib_dirs,
        descend_path,
        rcfile,
        project,
        no_rcfile,
        help_only: false,
    })
}

pub(crate) fn run_rpc(args: &[String]) -> Result<(), String> {
    let parsed = parse_rpc_args(args)?;
    if parsed.help_only {
        return Ok(());
    }

    let (mut session, search_dirs, mut loaded_files) =
        if let Some(input) = parsed.open_file.as_deref() {
            open_session_from_file_with_project(
                input,
                &parsed.lib_dirs,
                &parsed.descend_path,
                parsed.rcfile.as_deref(),
                parsed.project.as_deref(),
                parsed.no_rcfile,
            )?
        } else {
            let mut session = Session::new();
            crate::assets::load_project_files(
                &mut session,
                Path::new("."),
                parsed.rcfile.as_deref(),
                parsed.project.as_deref(),
                parsed.no_rcfile,
            )?;
            let mut effective_lib_dirs = parsed.lib_dirs.clone();
            for dir in session.resolve_project_lib_dirs(Path::new(".")) {
                if !effective_lib_dirs.iter().any(|existing| existing == &dir) {
                    effective_lib_dirs.push(dir);
                }
            }
            session.set_library_provider(Some(Arc::new(NativeLibraryProvider::discover(
                &effective_lib_dirs,
            ))));
            let name = parsed
                .doc_name
                .clone()
                .unwrap_or_else(|| "Untitled.fsch".to_owned());
            session
                .execute(
                    "doc.load",
                    &json!({ "text": "(ferroschem_sch (version 1))\n", "name": name }),
                )
                .map_err(|e| e.to_string())?;
            let search_dirs = build_search_dirs(None, &effective_lib_dirs);
            (session, search_dirs, BTreeSet::new())
        };

    session.set_sim_backend(Some(Box::new(NativeNgspiceBackend::default())));
    session.set_tool_host(Some(std::sync::Arc::new(ferroschem_verify::NativeToolHost)));

    let stdin = io::stdin();
    let stdout = io::stdout();
    serve_rpc_io(
        &mut session,
        &search_dirs,
        &mut loaded_files,
        stdin.lock(),
        stdout.lock(),
        MAX_RPC_LINE_BYTES,
    )
}

pub(crate) fn serve_rpc_io<R: BufRead, W: Write>(
    session: &mut Session,
    search_dirs: &AssetSearch,
    loaded_files: &mut BTreeSet<String>,
    mut reader: R,
    mut writer: W,
    max_line_bytes: usize,
) -> Result<(), String> {
    loop {
        match read_bounded_line(&mut reader, max_line_bytes)? {
            LineRead::Eof => return Ok(()),
            LineRead::TooLong => {
                let resp = jsonrpc_err(
                    Value::Null,
                    ERR_INVALID_REQUEST,
                    format!("JSON-RPC line exceeds maximum size ({max_line_bytes} bytes)"),
                    None,
                );
                write_json_line(&mut writer, &resp)?;
            }
            LineRead::InvalidUtf8 => {
                let resp = jsonrpc_err(
                    Value::Null,
                    ERR_PARSE,
                    "JSON-RPC line is not valid UTF-8",
                    None,
                );
                write_json_line(&mut writer, &resp)?;
            }
            LineRead::Line(line) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let (resp, should_shutdown) =
                    handle_rpc_line(session, search_dirs, loaded_files, trimmed);
                write_json_line(&mut writer, &resp)?;
                if should_shutdown {
                    return Ok(());
                }
            }
        }
    }
}

fn handle_rpc_line(
    session: &mut Session,
    search_dirs: &AssetSearch,
    loaded_files: &mut BTreeSet<String>,
    line: &str,
) -> (Value, bool) {
    let val: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(err) => {
            return (
                jsonrpc_err(Value::Null, ERR_PARSE, format!("invalid JSON: {err}"), None),
                false,
            );
        }
    };
    let Some(obj) = val.as_object() else {
        return (
            jsonrpc_err(
                Value::Null,
                ERR_INVALID_REQUEST,
                "RPC request must be a JSON object",
                None,
            ),
            false,
        );
    };
    let req_id = obj.get("id").cloned().unwrap_or(Value::Null);

    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return (
            jsonrpc_err(
                req_id,
                ERR_INVALID_REQUEST,
                "`jsonrpc` must be \"2.0\"",
                None,
            ),
            false,
        );
    }

    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return (
            jsonrpc_err(req_id, ERR_INVALID_REQUEST, "missing string `method`", None),
            false,
        );
    };

    match method {
        "ping" => (
            jsonrpc_ok(
                req_id,
                json!({
                    "ok": true,
                    "pid": std::process::id(),
                    "version": env!("CARGO_PKG_VERSION"),
                }),
            ),
            false,
        ),
        "shutdown" => (jsonrpc_ok(req_id, json!({ "ok": true })), true),
        "execute" => {
            let Some(params_obj) = obj.get("params").and_then(Value::as_object) else {
                return (
                    jsonrpc_err(
                        req_id,
                        ERR_INVALID_PARAMS,
                        "`execute` params must be an object",
                        None,
                    ),
                    false,
                );
            };
            let Some(command_id) = params_obj
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (
                    jsonrpc_err(
                        req_id,
                        ERR_INVALID_PARAMS,
                        "missing non-empty string `params.id`",
                        None,
                    ),
                    false,
                );
            };
            let cmd_params = params_obj.get("params").cloned().unwrap_or(Value::Null);

            if !search_dirs.is_empty() {
                if let Err(err) = preload_symbols_from_commands(
                    session,
                    &[(command_id.to_owned(), cmd_params.clone())],
                    search_dirs,
                    loaded_files,
                ) {
                    return (jsonrpc_err(req_id, ERR_COMMAND_FAILED, err, None), false);
                }
                if command_id == "hier.descend"
                    && let Some(inst_name) = cmd_params.get("instance").and_then(Value::as_str)
                {
                    let _ = autoload_subcircuit_for_instance(
                        session,
                        search_dirs,
                        inst_name,
                        loaded_files,
                    );
                }
                if matches!(
                    command_id,
                    "netlist.spice"
                        | "netlist.verilog"
                        | "netlist.vhdl"
                        | "sim.prepare"
                        | "sim.run"
                ) && let Err(err) =
                    autoload_hierarchy_for_netlist(session, search_dirs, loaded_files)
                {
                    return (jsonrpc_err(req_id, ERR_COMMAND_FAILED, err, None), false);
                }
            }

            match session.execute(command_id, &cmd_params) {
                Ok(result) => {
                    if !search_dirs.is_empty()
                        && matches!(
                            command_id,
                            "doc.load"
                                | "sch.instance.place"
                                | "edit.batch"
                                | "ai.proposal.approve"
                                | "script.eval"
                                | "hier.descend"
                        )
                        && let Err(err) =
                            autoload_referenced_symbols(session, search_dirs, loaded_files)
                    {
                        return (jsonrpc_err(req_id, ERR_COMMAND_FAILED, err, None), false);
                    }
                    (jsonrpc_ok(req_id, result), false)
                }
                Err(err) => (
                    jsonrpc_err(req_id, ERR_COMMAND_FAILED, err.to_string(), None),
                    false,
                ),
            }
        }
        other => (
            jsonrpc_err(
                req_id,
                ERR_METHOD_NOT_FOUND,
                format!("unknown RPC method `{other}`"),
                None,
            ),
            false,
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn parses_rpc_flags_and_rejects_conflicting_inputs() -> Result<(), String> {
        let parsed = parse_rpc_args(&[
            "--new".into(),
            "--name".into(),
            "demo.fsch".into(),
            "--lib".into(),
            "/tmp/libs".into(),
            "--no-rcfile".into(),
        ])?;
        assert!(parsed.open_file.is_none());
        assert_eq!(parsed.doc_name.as_deref(), Some("demo.fsch"));
        assert_eq!(parsed.lib_dirs, vec![PathBuf::from("/tmp/libs")]);
        assert!(parsed.no_rcfile);

        assert!(parse_rpc_args(&["--new".into(), "--open".into(), "a.sch".into()]).is_err());
        assert!(parse_rpc_args(&["unexpected".into()]).is_err());
        Ok(())
    }

    #[test]
    fn serve_rpc_io_keeps_state_handles_errors_and_shuts_down() -> Result<(), String> {
        let requests = [
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"execute","params":{"id":"sch.wire.add","params":{"a":[0,0],"b":[40,0],"lab":"VIN"}}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"execute","params":{"id":"sch.wire.count","params":{}}}"#,
            r#"{"bad": json"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"unknown"}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"shutdown"}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"ping"}"#,
        ]
        .join("\n");

        let mut session = Session::new();
        let mut loaded = BTreeSet::new();
        let mut out = Vec::new();
        serve_rpc_io(
            &mut session,
            &AssetSearch::default(),
            &mut loaded,
            Cursor::new(requests.as_bytes()),
            &mut out,
            MAX_RPC_LINE_BYTES,
        )?;

        let text = String::from_utf8(out).map_err(|e| e.to_string())?;
        let responses: Vec<Value> = text
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;

        // Shutdown stopped before processing id=6.
        assert_eq!(responses.len(), 6);
        assert_eq!(responses[0]["id"], json!(1));
        assert_eq!(responses[0]["result"]["ok"], json!(true));
        assert_eq!(responses[2]["id"], json!(3));
        assert_eq!(responses[2]["result"], json!(1));
        assert_eq!(responses[3]["error"]["code"], json!(ERR_PARSE));
        assert_eq!(responses[4]["error"]["code"], json!(ERR_METHOD_NOT_FOUND));
        assert_eq!(responses[5]["id"], json!(5));
        assert_eq!(responses[5]["result"]["ok"], json!(true));
        Ok(())
    }
}
