// SPDX-License-Identifier: GPL-3.0-or-later
//! The options of `lunarschem-cli serve`.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use lunarschem_mcp::control::generate_token;

pub(crate) const DEFAULT_SERVE_PORT: u16 = 17411;
/// Keeps the same key, and so the same link, from one run to the next.
const TOKEN_ENV: &str = "LUNARSCHEM_SERVE_TOKEN";
const MIN_TOKEN_CHARS: usize = 16;

#[derive(Debug)]
pub(crate) struct ServeOptions {
    pub(crate) folder: PathBuf,
    pub(crate) host: IpAddr,
    pub(crate) port: u16,
    pub(crate) token: String,
    pub(crate) web_dir: Option<PathBuf>,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) timeout_ms: Option<u64>,
    pub(crate) trust_hdl: bool,
    pub(crate) json: bool,
}

/// Read the options; `None` when the user asked for help.
pub(crate) fn parse_serve_args(args: &[String]) -> Result<Option<ServeOptions>, String> {
    let mut folder: Option<PathBuf> = None;
    let mut host = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let mut port = DEFAULT_SERVE_PORT;
    let mut token = std::env::var(TOKEN_ENV).ok().filter(|t| !t.is_empty());
    let mut web_dir = None;
    let mut lib_dirs = Vec::new();
    let mut timeout_ms = None;
    let mut trust_hdl = false;
    let mut json = false;

    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || {
            rest.next()
                .cloned()
                .ok_or_else(|| format!("missing value after `{arg}`"))
        };
        match arg.as_str() {
            "--host" => {
                let text = value()?;
                host = if text == "localhost" {
                    IpAddr::V4(Ipv4Addr::LOCALHOST)
                } else {
                    text.parse().map_err(|_| {
                        format!(
                            "`--host {text}`: give an IP address of this computer, `localhost`, \
                             or 0.0.0.0 for all of them"
                        )
                    })?
                };
            }
            "--port" => {
                let text = value()?;
                port = text
                    .parse()
                    .map_err(|_| format!("invalid `--port` `{text}`"))?;
            }
            "--token" => token = Some(value()?),
            "--web-dir" => web_dir = Some(PathBuf::from(value()?)),
            "--lib" => lib_dirs.push(PathBuf::from(value()?)),
            "--timeout" => {
                let seconds: u64 = value()?
                    .parse()
                    .map_err(|_| "invalid `--timeout` seconds".to_owned())?;
                timeout_ms = Some(seconds.saturating_mul(1_000));
            }
            "--trust-hdl" => trust_hdl = true,
            "--json" => json = true,
            "--help" | "-h" => return Ok(None),
            flag if flag.starts_with('-') => return Err(format!("unknown flag `{flag}`")),
            dir if folder.is_none() => folder = Some(PathBuf::from(dir)),
            extra => return Err(format!("one folder at a time: `{extra}` is a second one")),
        }
    }
    let token = match token {
        Some(token) => {
            let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
            if token.len() < MIN_TOKEN_CHARS || !token.chars().all(plain) {
                return Err(format!(
                    "the key needs at least {MIN_TOKEN_CHARS} letters, digits, `-` or `_`"
                ));
            }
            token
        }
        None => generate_token()?,
    };
    let folder = folder
        .or_else(|| crate::workspace::globals::workspace_dir().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    Ok(Some(ServeOptions {
        folder,
        host,
        port,
        token,
        web_dir,
        lib_dirs,
        timeout_ms,
        trust_hdl,
        json,
    }))
}
