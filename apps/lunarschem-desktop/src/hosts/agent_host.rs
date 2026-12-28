// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs one AI coding assistant as a child process and speaks the Agent Client
//! Protocol with it over its standard input and output.
//!
//! The protocol itself is [`AcpClient`] in the assistant crate; this file only
//! starts the process, moves lines between it and the client on two threads,
//! keeps the end of its error output, and stops it. The assistant is given one
//! tool server: `lunarschem-cli mcp --connect-session <file> --assistant`,
//! attached to this window through the control channel, so its edits to the
//! schematic wait in review-before-apply like the built-in assistant's.

use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use lunarschem_assistant::acp::{AcpClient, AcpEvent, AgentMcpServer, FormReply};
use lunarschem_assistant::local::LocalCatalog;
use lunarschem_mcp::server::{LineRead, read_bounded_line};

use crate::hosts::env_probe::find_executable;
use crate::hosts::local_tools_host::find_assistant_program;

/// Longest line read from the assistant.
const MAX_AGENT_LINE_BYTES: usize = 4 * 1024 * 1024;
/// How much of the assistant's error output is kept to explain a failed start.
const MAX_STDERR_TAIL: usize = 2048;
/// How long to wait for the rest of the error output once the assistant's answers ended.
const LAST_WORDS_WAIT: Duration = Duration::from_millis(500);

enum FromAgent {
    Line(String),
    Closed,
}

/// A running assistant process and its protocol state.
pub(crate) struct AgentProcess {
    child: Child,
    to_agent: Sender<String>,
    from_agent: Receiver<FromAgent>,
    stderr_tail: Arc<Mutex<String>>,
    client: AcpClient,
    finished: bool,
}

impl AgentProcess {
    /// Start assistant `assistant_id` from the built-in tool list in folder `cwd`.
    pub(crate) fn start(
        assistant_id: &str,
        cwd: &Path,
        control_discovery: Option<&Path>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        let catalog = LocalCatalog::builtin().map_err(|e| e.to_string())?;
        let spec = catalog
            .assistant(assistant_id)
            .ok_or_else(|| format!("unknown coding assistant `{assistant_id}`"))?;
        let program = find_assistant_program(spec)
            .ok_or_else(|| format!("{} is not installed on this computer", spec.name))?;
        let discovery = control_discovery.ok_or_else(|| {
            "the control channel is off (--no-control), so an assistant cannot reach the schematic"
                .to_owned()
        })?;
        let cli = find_cli().ok_or_else(|| {
            "lunarschem-cli was not found next to LunarSchem or on the PATH".to_owned()
        })?;
        let tool_server = AgentMcpServer {
            name: "lunarschem".to_owned(),
            command: cli.display().to_string(),
            args: vec![
                "mcp".to_owned(),
                "--connect-session".to_owned(),
                discovery.display().to_string(),
                "--assistant".to_owned(),
            ],
        };
        Self::launch(&program, &spec.args, cwd, tool_server, wake)
            .map_err(|e| format!("could not start {}: {e}", spec.name))
    }

    /// Start `program` with `args` in `cwd` and open a session that offers
    /// `tool_server`.
    pub(crate) fn launch(
        program: &Path,
        args: &[String],
        cwd: &Path,
        tool_server: AgentMcpServer,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        let mut child = lunarschem_toolpaths::launch::without_window(&mut Command::new(program))
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("its input and output could not be connected".to_owned());
        };

        let to_agent = spawn_writer(stdin);
        let (from_tx, from_agent) = mpsc::channel();
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        let last_words = spawn_stderr_tail(stderr, Arc::clone(&stderr_tail));
        spawn_reader(stdout, from_tx, last_words, wake);

        let mut client = AcpClient::new(cwd.display().to_string(), vec![tool_server]);
        let first = client.start(env!("CARGO_PKG_VERSION"));
        let _ = to_agent.send(first);
        Ok(Self {
            child,
            to_agent,
            from_agent,
            stderr_tail,
            client,
            finished: false,
        })
    }

    pub(crate) fn prompt(&mut self, text: &str) -> Result<(), String> {
        if let Some(line) = self.client.prompt(text)? {
            self.send(line);
        }
        Ok(())
    }

    /// Ask the assistant to use `model_id`; see [`AcpClient::set_model`].
    pub(crate) fn set_model(&mut self, model_id: &str) -> Result<(), String> {
        if let Some(line) = self.client.set_model(model_id)? {
            self.send(line);
        }
        Ok(())
    }

    pub(crate) fn cancel(&mut self) {
        for line in self.client.cancel() {
            self.send(line);
        }
    }

    pub(crate) fn answer_permission(&mut self, request_key: &str, option_id: Option<&str>) {
        if let Some(line) = self.client.answer_permission(request_key, option_id) {
            self.send(line);
        }
    }

    pub(crate) fn answer_form(&mut self, request_key: &str, reply: &FormReply) {
        if let Some(line) = self.client.answer_form(request_key, reply) {
            self.send(line);
        }
    }

    /// Read what the assistant sent since the last call and answer what needs
    /// answering. Ends with [`AcpEvent::Stopped`] once the process is gone.
    pub(crate) fn pump(&mut self) -> Vec<AcpEvent> {
        let mut events = Vec::new();
        while let Ok(msg) = self.from_agent.try_recv() {
            match msg {
                FromAgent::Line(line) => {
                    let step = self.client.handle_line(&line);
                    for out in step.send {
                        self.send(out);
                    }
                    events.extend(step.events);
                }
                FromAgent::Closed if !self.finished => {
                    self.finished = true;
                    let _ = self.child.kill();
                    let status = self.child.wait().map(|s| s.to_string()).unwrap_or_default();
                    let tail = self
                        .stderr_tail
                        .lock()
                        .map(|t| t.trim().to_owned())
                        .unwrap_or_default();
                    let detail = if tail.is_empty() { status } else { tail };
                    events.push(AcpEvent::Stopped(format!(
                        "The assistant stopped ({detail})"
                    )));
                }
                FromAgent::Closed => {}
            }
        }
        events
    }

    fn send(&self, line: String) {
        let _ = self.to_agent.send(line);
    }
}

impl Drop for AgentProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `lunarschem-cli` beside this program, else on the `PATH`.
fn find_cli() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "lunarschem-cli.exe"
    } else {
        "lunarschem-cli"
    };
    std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name(name))
        .filter(|p| p.is_file())
        .or_else(|| find_executable(name))
}

fn spawn_writer(mut stdin: ChildStdin) -> Sender<String> {
    let (tx, rx) = mpsc::channel::<String>();
    let _ = thread::Builder::new()
        .name("lunarschem-agent-in".into())
        .spawn(move || {
            for line in rx {
                if writeln!(stdin, "{line}")
                    .and_then(|()| stdin.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
    tx
}

fn spawn_reader(
    stdout: impl Read + Send + 'static,
    tx: Sender<FromAgent>,
    last_words: Receiver<()>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    let _ = thread::Builder::new()
        .name("lunarschem-agent-out".into())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match read_bounded_line(&mut reader, MAX_AGENT_LINE_BYTES) {
                    Ok(LineRead::Line(line)) => {
                        if tx.send(FromAgent::Line(line)).is_err() {
                            return;
                        }
                        wake();
                    }
                    Ok(LineRead::TooLong | LineRead::InvalidUtf8) => {}
                    Ok(LineRead::Eof) | Err(_) => break,
                }
            }
            // Why it stopped is often its last line on the other stream.
            let _ = last_words.recv_timeout(LAST_WORDS_WAIT);
            let _ = tx.send(FromAgent::Closed);
            wake();
        });
}

/// Keep the end of `stderr` in `tail`. The channel closes when `stderr` does.
fn spawn_stderr_tail(stderr: impl Read + Send + 'static, tail: Arc<Mutex<String>>) -> Receiver<()> {
    let (open, closed) = mpsc::channel();
    let _ = thread::Builder::new()
        .name("lunarschem-agent-err".into())
        .spawn(move || {
            let _open: Sender<()> = open;
            let mut reader = BufReader::new(stderr);
            let mut buf = [0_u8; 1024];
            while let Ok(n) = reader.read(&mut buf) {
                let Some(chunk) = buf.get(..n).filter(|c| !c.is_empty()) else {
                    break;
                };
                if let Ok(mut t) = tail.lock() {
                    t.push_str(&String::from_utf8_lossy(chunk));
                    let excess = t.len().saturating_sub(MAX_STDERR_TAIL);
                    if excess > 0 {
                        let cut = (excess..t.len())
                            .find(|i| t.is_char_boundary(*i))
                            .unwrap_or(0);
                        t.replace_range(..cut, "");
                    }
                }
            }
        });
    closed
}

#[cfg(all(test, unix))]
mod tests;
