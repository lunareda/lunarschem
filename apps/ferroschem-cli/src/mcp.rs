// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli mcp` subcommand: JSON-RPC 2.0 MCP server over stdio with
//! automatic `--lib` symbol/subcircuit preloading.

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;

use ferroschem_engine::Session;
use ferroschem_mcp::{CommandBackend, McpServer};
use serde_json::Value;

use crate::assets::{
    autoload_hierarchy_for_netlist, autoload_referenced_symbols, build_search_dirs,
    open_session_from_file, preload_symbols_from_commands,
};
use crate::print_usage;

pub(crate) struct McpCliArgs {
    pub(crate) open: Option<PathBuf>,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
}

pub(crate) fn parse_mcp_args(args: &[String]) -> Result<McpCliArgs, String> {
    let mut open: Option<PathBuf> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();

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

    if !descend_path.is_empty() && open.is_none() {
        return Err("`--descend` requires `--open <file>`".to_owned());
    }

    Ok(McpCliArgs {
        open,
        lib_dirs,
        descend_path,
    })
}

struct CliMcpBackend {
    session: Session,
    search_dirs: Vec<PathBuf>,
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

        if command_id == "netlist.spice"
            && params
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
    let (session, search_dirs, loaded_files) = if let Some(path) = parsed.open.as_deref() {
        open_session_from_file(path, &parsed.lib_dirs, &parsed.descend_path)?
    } else {
        (
            Session::new(),
            build_search_dirs(None, &parsed.lib_dirs),
            BTreeSet::new(),
        )
    };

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

        let bare = parse_mcp_args(&["--lib".into(), "libs".into()])?;
        assert!(bare.open.is_none());
        assert_eq!(bare.lib_dirs, vec![PathBuf::from("libs")]);

        assert!(parse_mcp_args(&["--descend".into(), "x1".into()]).is_err());
        assert!(parse_mcp_args(&["--unknown".into()]).is_err());
        Ok(())
    }
}
