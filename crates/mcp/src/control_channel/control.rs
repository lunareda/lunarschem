// SPDX-License-Identifier: GPL-3.0-or-later
//! Loopback control client, per-launch 256-bit `getrandom` bearer token,
//! and `0o600` runtime discovery file helpers (`#[cfg(not(target_arch = "wasm32"))]`).

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::protocol::MAX_RPC_LINE_BYTES;
use crate::server::{CommandBackend, LineRead, read_bounded_line, write_json_line};

const MAX_DISCOVERY_BYTES: u64 = 64 * 1024;
const CANNOT_CONNECT: &str = "failed to connect to control channel";
const APP_NOT_OPEN: &str = "LunarSchem is not open. Ask the user to open it and the design, then try again: this connection finds it by itself";
const DEFAULT_CONTROL_TIMEOUT: Duration = Duration::from_secs(10);

/// Generate a 256-bit (64-hex-char) random bearer token via OS CSPRNG.
pub fn generate_token() -> Result<String, String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("failed to generate random token: {e}"))?;
    let mut out = String::with_capacity(64);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    Ok(out)
}

/// Constant-time byte-slice comparison for bearer token verification.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (&lhs, &rhs) in a.iter().zip(b.iter()) {
        diff |= lhs ^ rhs;
    }
    diff == 0
}

/// Discovery record written by a running `lunarschem-desktop` instance.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionDiscovery {
    pub pid: u32,
    pub addr: String,
    pub token: String,
    pub version: String,
    pub started_unix_secs: u64,
}

/// Default per-user runtime directory for control channel discovery files.
#[must_use]
pub fn default_runtime_dir() -> PathBuf {
    // Git Bash sets these and the Start menu does not, so a command would miss the open app.
    if cfg!(windows) {
        return std::env::temp_dir().join("lunarschem-run");
    }
    if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("lunarschem");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".cache")
            .join("lunarschem")
            .join("run");
    }
    shared_runtime_dir()
}

/// For a user without a home. Everyone can make this folder.
fn shared_runtime_dir() -> PathBuf {
    std::env::temp_dir().join("lunarschem-run")
}

/// Default discovery file path (`<runtime_dir>/session.json`).
#[must_use]
pub fn default_session_file() -> PathBuf {
    default_runtime_dir().join("session.json")
}

/// Write a discovery JSON file with restrictive permissions (`0o600` on Unix).
pub fn write_discovery_file(path: &Path, info: &SessionDiscovery) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create runtime dir {}: {e}", parent.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Only its owner can do this. In a folder of someone else the token would be theirs to replace.
            let closed = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            if let Err(e) = closed
                && parent == shared_runtime_dir()
            {
                return Err(format!(
                    "{} is not a folder of yours: {e}",
                    parent.display()
                ));
            }
        }
    }

    let json = serde_json::to_string_pretty(info)
        .map_err(|e| format!("failed to serialize discovery info: {e}"))?;

    // A new file, and not where a link that waits under this name leads.
    let _ = fs::remove_file(path);
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let mut file = opts
        .open(path)
        .map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("failed to chmod {}: {e}", path.display()))?;
    }

    use std::io::Write as _;
    file.write_all(json.as_bytes())
        .map_err(|e| format!("failed to write {}: {e}", path.display()))
}

/// Read and parse a discovery JSON file under a 64 KiB size cap.
pub fn read_discovery_file(path: &Path) -> Result<SessionDiscovery, String> {
    let file = File::open(path).map_err(|e| {
        format!(
            "cannot open control session file {}: {e} (is lunarschem-desktop running?)",
            path.display()
        )
    })?;
    let mut buf = Vec::new();
    file.take(MAX_DISCOVERY_BYTES.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if buf.len() as u64 > MAX_DISCOVERY_BYTES {
        return Err(format!(
            "control session file {} exceeds size limit ({MAX_DISCOVERY_BYTES} bytes)",
            path.display()
        ));
    }
    serde_json::from_slice(&buf).map_err(|e| format!("invalid discovery JSON: {e}"))
}

/// Authenticated client talking to a running LunarSchem desktop control channel.
#[derive(Debug, Clone)]
pub struct ControlClient {
    addr: String,
    token: String,
    timeout: Duration,
    /// Where the app writes its address and token, which are new each time it starts.
    discovery: Option<PathBuf>,
}

impl ControlClient {
    #[must_use]
    pub fn new(addr: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            addr: addr.into(),
            token: token.into(),
            timeout: DEFAULT_CONTROL_TIMEOUT,
            discovery: None,
        }
    }

    /// Connect to the app that wrote `path`. As a [`CommandBackend`] it also finds the app again after a restart.
    pub fn from_discovery_file(path: &Path) -> Result<Self, String> {
        let info = read_discovery_file(path)?;
        let mut client = Self::new(info.addr, info.token);
        client.discovery = Some(path.to_path_buf());
        Ok(client)
    }

    pub fn from_default_discovery() -> Result<Self, String> {
        Self::from_discovery_file(&default_session_file())
    }

    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    #[must_use]
    pub fn addr(&self) -> &str {
        &self.addr
    }

    /// Ping the live desktop instance and return its metadata (`ok`, `pid`, `version`).
    pub fn ping(&self) -> Result<Value, String> {
        self.send_request("ping", json!({}), Some(self.timeout))
    }

    /// Execute one engine command (`Session::execute`) on the live desktop session. A simulation or a
    /// layout check takes minutes, so this waits until the app answers or closes the connection.
    pub fn execute(&self, command_id: &str, params: &Value) -> Result<Value, String> {
        self.send_request(
            "execute",
            json!({
                "id": command_id,
                "params": params,
            }),
            None,
        )
    }

    /// Turn to the app that runs now, when it is another one than before.
    fn find_restarted_app(&mut self) -> bool {
        let found = self
            .discovery
            .as_deref()
            .and_then(|path| read_discovery_file(path).ok())
            .filter(|info| info.addr != self.addr || info.token != self.token);
        let Some(info) = found else {
            return false;
        };
        self.addr = info.addr;
        self.token = info.token;
        true
    }

    fn send_request(
        &self,
        method: &str,
        params: Value,
        answer_within: Option<Duration>,
    ) -> Result<Value, String> {
        let sock_addr: SocketAddr = self
            .addr
            .parse()
            .map_err(|e| format!("invalid control address `{}`: {e}", self.addr))?;
        if !sock_addr.ip().is_loopback() {
            return Err(format!(
                "refusing non-loopback control address `{sock_addr}`"
            ));
        }

        let mut stream = TcpStream::connect_timeout(&sock_addr, self.timeout)
            .map_err(|e| format!("{CANNOT_CONNECT} {sock_addr}: {e}"))?;
        let _ = stream.set_read_timeout(answer_within);
        let _ = stream.set_write_timeout(Some(self.timeout));

        let req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "token": self.token,
            "method": method,
            "params": params,
        });
        write_json_line(&mut stream, &req)?;

        let mut reader = BufReader::new(&stream);
        let line = match read_bounded_line(&mut reader, MAX_RPC_LINE_BYTES)? {
            LineRead::Line(line) => line,
            LineRead::Eof => {
                return Err("control channel closed connection without response".to_owned());
            }
            LineRead::TooLong => {
                return Err("control channel response exceeded maximum line size".to_owned());
            }
            LineRead::InvalidUtf8 => {
                return Err("control channel response was not valid UTF-8".to_owned());
            }
        };

        let resp: Value = serde_json::from_str(&line)
            .map_err(|e| format!("invalid JSON from control channel: {e}"))?;
        if let Some(err) = resp.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("control channel returned error");
            return Err(msg.to_owned());
        }
        resp.get("result")
            .cloned()
            .ok_or_else(|| "missing `result` in control channel response".to_owned())
    }
}

impl CommandBackend for ControlClient {
    fn execute(&mut self, command_id: &str, params: &Value) -> Result<Value, String> {
        // Nothing was sent when there was no connection, so sending it again does nothing twice. While the app is
        // there it is kept, also when another window of the app was opened after it.
        let not_there = |answer: &Result<Value, String>| {
            answer
                .as_ref()
                .is_err_and(|why| why.starts_with(CANNOT_CONNECT))
        };
        let mut answer = ControlClient::execute(self, command_id, params);
        if not_there(&answer) && self.find_restarted_app() {
            answer = ControlClient::execute(self, command_id, params);
        }
        if not_there(&answer) && self.discovery.is_some() {
            return Err(APP_NOT_OPEN.to_owned());
        }
        answer
    }
}
