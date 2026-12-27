// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli mcp` subcommand: JSON-RPC 2.0 MCP server over stdio, either
//! standalone (`--open` / `--lib`) or live-attached (`--connect` / `--connect-session`).

use std::io;
use std::path::PathBuf;

use lunarschem_mcp::{CommandBackend, McpServer};

use crate::connect::build_control_client;
use crate::print_usage;

mod backend;

use backend::CliMcpBackend;

pub(crate) struct McpCliArgs {
    pub(crate) open: Option<PathBuf>,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
    pub(crate) connect: bool,
    pub(crate) connect_session: Option<PathBuf>,
    pub(crate) addr: Option<String>,
    pub(crate) token: Option<String>,
    /// `--assistant`: serve an AI coding assistant (see `McpServer::assistant_only`).
    pub(crate) assistant: bool,
}

pub(crate) fn parse_mcp_args(args: &[String]) -> Result<McpCliArgs, String> {
    let mut open: Option<PathBuf> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
    let mut connect = false;
    let mut connect_session: Option<PathBuf> = None;
    let mut addr: Option<String> = None;
    let mut token: Option<String> = None;
    let mut assistant = false;

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "--open" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing path after `--open`".to_owned())?;
                if open.is_some() {
                    return Err("`--open` specified more than once".to_owned());
                }
                open = Some(PathBuf::from(val));
            }
            "--lib" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing directory after `--lib`".to_owned())?;
                lib_dirs.push(PathBuf::from(val));
            }
            "--descend" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing instance name after `--descend`".to_owned())?;
                descend_path.push(val.clone());
            }
            "--connect" => {
                connect = true;
            }
            "--assistant" => {
                assistant = true;
            }
            "--connect-session" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing path after `--connect-session`".to_owned())?;
                connect = true;
                connect_session = Some(PathBuf::from(val));
            }
            "--addr" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing address after `--addr`".to_owned())?;
                connect = true;
                addr = Some(val.clone());
            }
            "--token" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing bearer token after `--token`".to_owned())?;
                connect = true;
                token = Some(val.clone());
            }
            "--help" | "-h" => {
                print_usage();
                return Err("help requested".to_owned());
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag `{flag}`"));
            }
            positional => {
                if open.is_none() {
                    open = Some(PathBuf::from(positional));
                } else {
                    return Err(format!("unexpected positional argument `{positional}`"));
                }
            }
        }
        i += 1;
    }

    if addr.is_some() != token.is_some() {
        return Err("`--addr` and `--token` must be provided together".to_owned());
    }
    if connect_session.is_some() && addr.is_some() {
        return Err("cannot pass both `--connect-session` and `--addr`/`--token`".to_owned());
    }
    if connect && (open.is_some() || !descend_path.is_empty()) {
        return Err("cannot combine `--connect*` with `--open` or `--descend`".to_owned());
    }
    if !descend_path.is_empty() && open.is_none() {
        return Err("`--descend` requires `--open <file>`".to_owned());
    }

    Ok(McpCliArgs {
        open,
        lib_dirs,
        descend_path,
        connect,
        connect_session,
        addr,
        token,
        assistant,
    })
}

pub(crate) fn run_mcp(args: &[String]) -> Result<(), String> {
    let parsed = parse_mcp_args(args)?;
    if parsed.connect {
        let client = build_control_client(
            parsed.connect_session.as_deref(),
            parsed.addr.as_deref(),
            parsed.token.as_deref(),
        )?;
        return serve(McpServer::new(client), parsed.assistant);
    }

    let backend = CliMcpBackend::start(
        parsed.open.as_deref(),
        parsed.lib_dirs,
        &parsed.descend_path,
    )?;
    serve(McpServer::new(backend), parsed.assistant)
}

fn serve<B: CommandBackend>(server: McpServer<B>, assistant: bool) -> Result<(), String> {
    let mut server = if assistant {
        server.assistant_only()
    } else {
        server
    };
    server.serve_io(io::stdin().lock(), io::stdout().lock())
}

#[cfg(test)]
mod tests;
