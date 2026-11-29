// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli connect` subcommand for inspecting and driving a live
//! `ferroschem-desktop` window over its authenticated localhost control channel.

use std::path::PathBuf;

use ferroschem_mcp::ControlClient;
use serde_json::Value;

use crate::print_usage;

pub(crate) struct ConnectCliArgs {
    pub(crate) session_file: Option<PathBuf>,
    pub(crate) addr: Option<String>,
    pub(crate) token: Option<String>,
    pub(crate) ping: bool,
    pub(crate) command_id: Option<String>,
    pub(crate) params: Value,
}

pub(crate) fn parse_connect_args(args: &[String]) -> Result<ConnectCliArgs, String> {
    let mut session_file: Option<PathBuf> = None;
    let mut addr: Option<String> = None;
    let mut token: Option<String> = None;
    let mut ping = false;
    let mut command_id: Option<String> = None;
    let mut params: Option<Value> = None;

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "--session" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing path after `--session`".to_owned())?;
                session_file = Some(PathBuf::from(val));
            }
            "--addr" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing address after `--addr`".to_owned())?;
                addr = Some(val.clone());
            }
            "--token" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing bearer token after `--token`".to_owned())?;
                token = Some(val.clone());
            }
            "--ping" => {
                ping = true;
            }
            "--help" | "-h" => {
                print_usage();
                return Err("help requested".to_owned());
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag `{flag}`"));
            }
            positional => {
                if command_id.is_none() {
                    command_id = Some(positional.to_owned());
                } else if params.is_none() {
                    let val = serde_json::from_str::<Value>(positional)
                        .map_err(|e| format!("invalid JSON params `{positional}`: {e}"))?;
                    params = Some(val);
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
    if session_file.is_some() && addr.is_some() {
        return Err("cannot pass both `--session` and `--addr`/`--token`".to_owned());
    }
    if ping && command_id.is_some() {
        return Err("cannot pass both `--ping` and `<cmd-id>`".to_owned());
    }
    if !ping && command_id.is_none() {
        return Err("provide `--ping` or `<cmd-id> [<json>]`".to_owned());
    }

    Ok(ConnectCliArgs {
        session_file,
        addr,
        token,
        ping,
        command_id,
        params: params.unwrap_or(Value::Null),
    })
}

pub(crate) fn build_control_client(
    session_file: Option<&std::path::Path>,
    addr: Option<&str>,
    token: Option<&str>,
) -> Result<ControlClient, String> {
    if let (Some(a), Some(t)) = (addr, token) {
        Ok(ControlClient::new(a, t))
    } else if let Some(path) = session_file {
        ControlClient::from_discovery_file(path)
    } else {
        ControlClient::from_default_discovery()
    }
}

pub(crate) fn run_connect(args: &[String]) -> Result<(), String> {
    let parsed = parse_connect_args(args)?;
    let client = build_control_client(
        parsed.session_file.as_deref(),
        parsed.addr.as_deref(),
        parsed.token.as_deref(),
    )?;

    let out = if parsed.ping {
        client.ping()?
    } else if let Some(cmd_id) = parsed.command_id.as_deref() {
        client.execute(cmd_id, &parsed.params)?
    } else {
        return Err("missing `--ping` or `<cmd-id>`".to_owned());
    };

    let pretty = serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?;
    println!("{pretty}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_connect_cli_flags_and_validates_combinations() -> Result<(), String> {
        let ping_args = parse_connect_args(&[
            "--session".into(),
            "/tmp/session.json".into(),
            "--ping".into(),
        ])?;
        assert!(ping_args.ping);
        assert_eq!(
            ping_args.session_file,
            Some(PathBuf::from("/tmp/session.json"))
        );

        let cmd_args = parse_connect_args(&[
            "--addr".into(),
            "127.0.0.1:12345".into(),
            "--token".into(),
            "abc".into(),
            "sch.wire.add".into(),
            r#"{"a":[0,0],"b":[10,0]}"#.into(),
        ])?;
        assert_eq!(cmd_args.command_id.as_deref(), Some("sch.wire.add"));
        assert_eq!(cmd_args.params, json!({ "a": [0, 0], "b": [10, 0] }));

        assert!(
            parse_connect_args(&["--addr".into(), "127.0.0.1:1".into(), "--ping".into()]).is_err()
        );
        assert!(parse_connect_args(&["--ping".into(), "sch.wire.count".into()]).is_err());
        assert!(parse_connect_args(&[]).is_err());
        Ok(())
    }
}
