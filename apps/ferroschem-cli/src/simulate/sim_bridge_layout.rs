// SPDX-License-Identifier: GPL-3.0-or-later
//! DRC, LVS and extraction on `ferroschem-cli sim-bridge`, for the browser app.
//!
//! `POST /v1/verify/run` takes the message of `Session::verify_prepare_remote` and answers with the
//! message `RemoteRun::answered` reads. The check itself is the one the desktop app runs.
//!
//! A check can take many minutes. A tunnel or proxy between browser and bridge would give up on a
//! connection that says nothing for that long, so the answer starts at once and carries a space
//! every few seconds until the report follows; JSON allows spaces in front. For the same reason
//! a check that could not run is told in the answer, not by the HTTP status.
//!
//! When the browser goes away, as after Stop, the tool is ended.

use std::io::{self, ErrorKind, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ferrolayout_verify::{CellLibraries, Tool, ToolHost};
use ferroschem_engine::{
    answer_remote_cells, answer_remote_check, find_layout_tool, native_tool_host,
};
use serde_json::{Value, json};

/// How often the connection is looked at, and how often it gets a space.
const LOOK_EVERY: Duration = Duration::from_millis(250);
const SPACE_EVERY: Duration = Duration::from_secs(10);

/// The layout tools of this computer.
#[derive(Debug, Clone)]
pub(crate) struct LayoutBridge {
    /// `$PDK_ROOT`, or the folder of the PDKs the bridge was started with.
    pdk_root: Option<String>,
    /// The cell libraries of the PDKs. One question is answered at a time, as a big library takes memory.
    cells: Arc<Mutex<CellLibraries>>,
}

impl LayoutBridge {
    pub(crate) fn new(found_root: Option<&String>) -> Self {
        Self {
            pdk_root: native_tool_host()
                .var("PDK_ROOT")
                .or_else(|| found_root.cloned()),
            cells: Arc::new(Mutex::new(CellLibraries::new(Arc::new(native_tool_host())))),
        }
    }

    /// Which tools and PDKs there are, for `GET /health`. It needs no token, so it says no paths.
    pub(crate) fn health(&self) -> Value {
        let host = native_tool_host();
        let pdks: Vec<String> = self
            .pdk_root
            .iter()
            .flat_map(|root| host.list_dir(root))
            .filter(|n| {
                self.pdk_root
                    .as_ref()
                    .is_some_and(|r| Path::new(r).join(n).join("libs.tech").is_dir())
            })
            .collect();
        json!({
            "magic": find_layout_tool(Tool::Magic).is_some(),
            "klayout": find_layout_tool(Tool::Klayout).is_some(),
            "netgen": find_layout_tool(Tool::Netgen).is_some(),
            "pdks": pdks,
        })
    }

    /// `POST /v1/layout/cells`: the cell libraries of a PDK, or one cell of a library.
    pub(crate) fn cells(&self, body: &[u8]) -> Result<Value, String> {
        let files = self.cells.lock().unwrap_or_else(PoisonError::into_inner);
        let root = self.pdk_root.as_deref();
        answer_remote_cells(&files, &native_tool_host(), root, body)
    }

    /// Run the check in `body` and write its answer to `stream`, whose head was already sent.
    pub(crate) fn serve(&self, stream: &mut TcpStream, body: Vec<u8>) -> io::Result<()> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let host = Arc::new(native_tool_host().stoppable(Arc::clone(&stop)));
        let root = self.pdk_root.clone();
        let worker = std::thread::spawn(move || {
            let answer = CheckDir::create().map_or_else(
                |e| {
                    let message = format!("cannot create a folder for the check: {e}");
                    json!({ "refused": { "kind": "failed", "message": message } }).to_string()
                },
                |dir| answer_remote_check(host, &body, root.as_deref(), &|n, b| dir.store(n, b)),
            );
            let _ = tx.send(answer);
        });
        let mut last = Instant::now();
        let result = loop {
            match rx.recv_timeout(LOOK_EVERY) {
                Ok(answer) => break stream.write_all(answer.as_bytes()),
                Err(RecvTimeoutError::Disconnected) => {
                    break Err(io::Error::other("the check ended without an answer"));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if gone(stream) {
                break Err(ErrorKind::ConnectionAborted.into());
            }
            if last.elapsed() >= SPACE_EVERY {
                last = Instant::now();
                if let Err(e) = stream.write_all(b" ").and_then(|()| stream.flush()) {
                    break Err(e);
                }
            }
        };
        // Nobody waits for the check any more. The tool has to end before the next one starts.
        stop.store(true, Ordering::Relaxed);
        let _ = worker.join();
        result.and_then(|()| stream.flush())
    }
}

/// Whether the other side closed the connection.
fn gone(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return false;
    }
    let peeked = stream.peek(&mut [0u8; 1]);
    let _ = stream.set_nonblocking(false);
    match peeked {
        Ok(n) => n == 0,
        Err(e) => !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
    }
}

/// The folder a sent layout and netlist are kept in while they are checked.
struct CheckDir(PathBuf);

impl CheckDir {
    fn create() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ferroschem-bridge-{}-{nanos}-{n}",
            std::process::id()
        ));
        #[cfg_attr(not(unix), allow(unused_mut))] // only changed on Unix
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            // The design is nobody else's on a shared computer.
            builder.mode(0o700);
        }
        // Fails when the name is taken, so nobody can prepare the folder for us.
        builder.create(&dir)?;
        Ok(Self(dir))
    }

    fn store(&self, name: &str, bytes: &[u8]) -> io::Result<String> {
        let path = self.0.join(name);
        std::fs::write(&path, bytes)?;
        Ok(path.to_string_lossy().into_owned())
    }
}

impl Drop for CheckDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests;
