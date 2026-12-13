// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli mcp` subcommand: JSON-RPC 2.0 MCP server over stdio, either
//! standalone (`--open` / `--lib`) or live-attached (`--connect` / `--connect-session`).

use ferroschem_files::AssetSearch;
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;

use ferroschem_engine::{NativeLibraryProvider, Session};
use ferroschem_mcp::{CommandBackend, McpServer};
use ferroschem_sim::NativeNgspiceBackend;
use serde_json::Value;

use crate::assets::{
    autoload_hierarchy_for_netlist, autoload_referenced_symbols, build_search_dirs,
    open_session_from_file, preload_symbols_from_commands,
};
use crate::connect::build_control_client;
use crate::print_usage;

pub(crate) struct McpCliArgs {
    pub(crate) open: Option<PathBuf>,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
    pub(crate) connect: bool,
    pub(crate) connect_session: Option<PathBuf>,
    pub(crate) addr: Option<String>,
    pub(crate) token: Option<String>,
}

pub(crate) fn parse_mcp_args(args: &[String]) -> Result<McpCliArgs, String> {
    let mut open: Option<PathBuf> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
    let mut connect = false;
    let mut connect_session: Option<PathBuf> = None;
    let mut addr: Option<String> = None;
    let mut token: Option<String> = None;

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
    })
}

struct CliMcpBackend {
    session: Session,
    search_dirs: AssetSearch,
    loaded_files: BTreeSet<String>,
}

impl CommandBackend for CliMcpBackend {
    fn execute(&mut self, command_id: &str, params: &Value) -> Result<Value, String> {
        if matches!(command_id, "sch.instance.place" | "edit.batch") {
            let planned = [(command_id.to_owned(), params.clone())];
            preload_symbols_from_commands(
                &mut self.session,
                &planned,
                &self.search_dirs,
                &mut self.loaded_files,
            )?;
        }

        if matches!(
            command_id,
            "netlist.spice" | "netlist.verilog" | "netlist.vhdl"
        ) && params
            .get("hierarchical")
            .and_then(Value::as_bool)
            .unwrap_or(true)
        {
            autoload_hierarchy_for_netlist(
                &mut self.session,
                &self.search_dirs,
                &mut self.loaded_files,
            )?;
        }

        let result = self
            .session
            .execute(command_id, params)
            .map_err(|e| e.to_string())?;

        if matches!(
            command_id,
            "doc.load" | "sch.instance.place" | "edit.batch" | "hier.descend"
        ) {
            autoload_referenced_symbols(
                &mut self.session,
                &self.search_dirs,
                &mut self.loaded_files,
            )?;
        }

        Ok(result)
    }
}

pub(crate) fn run_mcp(args: &[String]) -> Result<(), String> {
    let parsed = parse_mcp_args(args)?;
    if parsed.connect {
        let client = build_control_client(
            parsed.connect_session.as_deref(),
            parsed.addr.as_deref(),
            parsed.token.as_deref(),
        )?;
        let mut server = McpServer::new(client);
        return server.serve_io(io::stdin().lock(), io::stdout().lock());
    }

    let (mut session, search_dirs, loaded_files) = if let Some(path) = parsed.open.as_deref() {
        open_session_from_file(path, &parsed.lib_dirs, &parsed.descend_path)?
    } else {
        let mut session = Session::new();
        session.set_library_provider(Some(std::sync::Arc::new(NativeLibraryProvider::discover(
            &parsed.lib_dirs,
        ))));
        (
            session,
            build_search_dirs(None, &parsed.lib_dirs),
            BTreeSet::new(),
        )
    };
    session.set_sim_backend(Some(Box::new(NativeNgspiceBackend::default())));
    session.set_tool_host(Some(std::sync::Arc::new(ferroschem_verify::NativeToolHost)));

    let backend = CliMcpBackend {
        session,
        search_dirs,
        loaded_files,
    };
    let mut server = McpServer::new(backend);
    server.serve_io(io::stdin().lock(), io::stdout().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mcp_cli_flags() -> Result<(), String> {
        let parsed = parse_mcp_args(&[
            "--open".into(),
            "top.sch".into(),
            "--lib".into(),
            "devices".into(),
            "--descend".into(),
            "x1".into(),
        ])?;
        assert_eq!(parsed.open, Some(PathBuf::from("top.sch")));
        assert_eq!(parsed.lib_dirs, vec![PathBuf::from("devices")]);
        assert_eq!(parsed.descend_path, vec!["x1".to_owned()]);
        assert!(!parsed.connect);

        let connected = parse_mcp_args(&["--connect-session".into(), "/tmp/session.json".into()])?;
        assert!(connected.connect);
        assert_eq!(
            connected.connect_session,
            Some(PathBuf::from("/tmp/session.json"))
        );

        assert!(parse_mcp_args(&["--connect".into(), "--open".into(), "a.sch".into()]).is_err());
        assert!(parse_mcp_args(&["--descend".into(), "x1".into()]).is_err());
        assert!(parse_mcp_args(&["--unknown".into()]).is_err());
        Ok(())
    }
}
