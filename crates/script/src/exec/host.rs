// SPDX-License-Identifier: GPL-3.0-or-later
//! Host-agnostic virtual filesystem, schematic host bridge, and inline evaluator traits.

use std::collections::{BTreeMap, BTreeSet};

use crate::ScriptError;

/// Platform-agnostic virtual filesystem used by script engines (`source`, `file`, `info`).
pub trait ScriptVfs {
    fn read_to_string(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError>;
    /// Read a file whose text a script gets, and does not run.
    fn read_data(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        self.read_to_string(path, max_bytes)
    }
    /// Read a SPICE file that a cell of a sheet includes, to find the order of its pins.
    fn read_include(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        self.read_to_string(path, max_bytes)
    }
    /// `path` from the root, without `..` and links.
    fn real_path(&self, path: &str) -> String {
        crate::paths::normalize_path(path, &self.current_dir())
    }
    fn exists(&self, path: &str) -> bool;
    fn is_dir(&self, path: &str) -> bool;
    fn is_file(&self, path: &str) -> bool;
    fn current_dir(&self) -> String;
    fn env_var(&self, name: &str) -> Option<String>;
}

impl<T: ScriptVfs + ?Sized> ScriptVfs for &T {
    fn read_to_string(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        (**self).read_to_string(path, max_bytes)
    }

    fn read_data(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        (**self).read_data(path, max_bytes)
    }

    fn read_include(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        (**self).read_include(path, max_bytes)
    }

    fn real_path(&self, path: &str) -> String {
        (**self).real_path(path)
    }

    fn exists(&self, path: &str) -> bool {
        (**self).exists(path)
    }

    fn is_dir(&self, path: &str) -> bool {
        (**self).is_dir(path)
    }

    fn is_file(&self, path: &str) -> bool {
        (**self).is_file(path)
    }

    fn current_dir(&self) -> String {
        (**self).current_dir()
    }

    fn env_var(&self, name: &str) -> Option<String> {
        (**self).env_var(name)
    }
}

/// The files and variables of `inner`, with `$PDK` naming `pdk` when there is one. A workspace that
/// names its PDK goes before the variable, also in the `xschemrc` beside it.
#[derive(Debug, Clone)]
pub struct PdkVfs<V> {
    pub inner: V,
    pub pdk: Option<String>,
}

impl<V: ScriptVfs> ScriptVfs for PdkVfs<V> {
    fn read_to_string(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        self.inner.read_to_string(path, max_bytes)
    }

    fn read_data(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        self.inner.read_data(path, max_bytes)
    }

    fn read_include(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        self.inner.read_include(path, max_bytes)
    }

    fn real_path(&self, path: &str) -> String {
        self.inner.real_path(path)
    }

    fn exists(&self, path: &str) -> bool {
        self.inner.exists(path)
    }

    fn is_dir(&self, path: &str) -> bool {
        self.inner.is_dir(path)
    }

    fn is_file(&self, path: &str) -> bool {
        self.inner.is_file(path)
    }

    fn current_dir(&self) -> String {
        self.inner.current_dir()
    }

    fn env_var(&self, name: &str) -> Option<String> {
        match &self.pdk {
            Some(pdk) if name == "PDK" => Some(pdk.clone()),
            _ => self.inner.env_var(name),
        }
    }
}

/// In-memory [`ScriptVfs`] for `wasm32`, web bundles, and hermetic unit tests.
#[derive(Debug, Clone, Default)]
pub struct MemoryVfs {
    pub files: BTreeMap<String, String>,
    pub dirs: BTreeSet<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: String,
}

impl MemoryVfs {
    #[must_use]
    pub fn new(cwd: impl Into<String>) -> Self {
        let cwd_str = cwd.into();
        let mut dirs = BTreeSet::new();
        dirs.insert(cwd_str.clone());
        Self {
            files: BTreeMap::new(),
            dirs,
            env: BTreeMap::new(),
            cwd: cwd_str,
        }
    }

    pub fn insert_file(&mut self, path: impl Into<String>, content: impl Into<String>) {
        let p = path.into();
        if let Some((parent, _)) = p.rsplit_once('/')
            && !parent.is_empty()
        {
            self.dirs.insert(parent.to_owned());
        }
        self.files.insert(p, content.into());
    }
}

impl ScriptVfs for MemoryVfs {
    fn read_to_string(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        let content = self.files.get(path).ok_or_else(|| {
            ScriptError::Eval(format!("couldn't read file \"{path}\": no such file"))
        })?;
        if content.len() > max_bytes {
            return Err(ScriptError::InputTooLarge {
                size: content.len(),
                max: max_bytes,
            });
        }
        Ok(content.clone())
    }

    fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.dirs.contains(path)
    }

    fn is_dir(&self, path: &str) -> bool {
        self.dirs.contains(path)
    }

    fn is_file(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    fn current_dir(&self) -> String {
        if self.cwd.is_empty() {
            ".".to_owned()
        } else {
            self.cwd.clone()
        }
    }

    fn env_var(&self, name: &str) -> Option<String> {
        self.env.get(name).cloned()
    }
}

/// Native filesystem [`ScriptVfs`] enforcing bounded reads (disabled on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Default)]
pub struct NativeVfs;

#[cfg(not(target_arch = "wasm32"))]
impl ScriptVfs for NativeVfs {
    fn read_to_string(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError> {
        use std::fs::File;
        use std::io::Read;

        let file = File::open(path)
            .map_err(|e| ScriptError::Eval(format!("couldn't read file \"{path}\": {e}")))?;
        let mut buf = Vec::new();
        file.take(max_bytes.saturating_add(1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| ScriptError::Eval(format!("failed reading file \"{path}\": {e}")))?;
        if buf.len() > max_bytes {
            return Err(ScriptError::InputTooLarge {
                size: buf.len(),
                max: max_bytes,
            });
        }
        String::from_utf8(buf)
            .map_err(|_| ScriptError::Eval(format!("file \"{path}\" is not valid UTF-8")))
    }

    fn real_path(&self, path: &str) -> String {
        lunarschem_files::real_path(std::path::Path::new(path)).map_or_else(
            |_| crate::paths::normalize_path(path, &self.current_dir()),
            |real| real.to_string_lossy().into_owned(),
        )
    }

    fn exists(&self, path: &str) -> bool {
        std::path::Path::new(path).exists()
    }

    fn is_dir(&self, path: &str) -> bool {
        std::path::Path::new(path).is_dir()
    }

    fn is_file(&self, path: &str) -> bool {
        std::path::Path::new(path).is_file()
    }

    fn current_dir(&self) -> String {
        std::env::current_dir()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| ".".to_owned())
    }

    fn env_var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok().or_else(|| {
            (name == "XSCHEM_SHAREDIR")
                .then(installed_xschem_sharedir)
                .flatten()
        })
    }
}

/// The share folder of the installed xschem, which it knows itself but tells nobody. Every project
/// file names its standard symbols relative to it.
#[cfg(not(target_arch = "wasm32"))]
fn installed_xschem_sharedir() -> Option<String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    // Programs started from a desktop get a short PATH without these.
    let usual = ["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin"];
    // Each `xschem` found is looked at beside itself, then beside each link it leads through
    // and beside the real program.
    std::env::split_paths(&path)
        .chain(usual.iter().map(std::path::PathBuf::from))
        .flat_map(|dir| [dir.join("xschem"), dir.join("xschem.exe")])
        .filter(|exe| exe.is_file())
        .flat_map(|exe| lunarschem_files::link_chain(&exe))
        .filter_map(|exe| Some(exe.parent()?.parent()?.join("share").join("xschem")))
        .find(|share| share.join("xschem_library").is_dir())
        .map(|share| share.to_string_lossy().into_owned())
}

/// Host bridge allowing scripts to query schematic, symbol, and waveform state
/// without coupling `crates/script` to `engine` or `ui-egui`.
pub trait ScriptHost {
    fn get_setting(&self, _key: &str) -> Option<String> {
        None
    }
    fn set_setting(&mut self, _key: &str, _value: &str) -> Result<(), ScriptError> {
        Ok(())
    }
    fn get_instance_prop(&self, _inst: &str, _prop: &str) -> Option<String> {
        None
    }
    fn get_symbol_prop(&self, _sym: &str, _prop: &str) -> Option<String> {
        None
    }
    fn translate_attr(&self, _inst: &str, _attr: &str) -> Option<String> {
        None
    }
    fn raw_value(&self, _signal: &str, _idx: i64) -> Option<String> {
        None
    }
    fn selected_instances(&self) -> Vec<String> {
        Vec::new()
    }
    /// Execute a host/engine command (e.g., `sch.wire.add`, `net.list`) from a script.
    fn exec_command(
        &mut self,
        _command_id: &str,
        _params: &serde_json::Value,
    ) -> Result<serde_json::Value, ScriptError> {
        Err(ScriptError::Eval(
            "command execution is not available in this context".into(),
        ))
    }
}

/// Default no-op [`ScriptHost`] for standalone config/expression evaluation.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopHost;

impl ScriptHost for NoopHost {}

/// Pluggable inline attribute expression evaluator (`tcleval(...)` or `lua(...)`).
pub trait ExprEvaluator {
    fn eval_inline(
        &mut self,
        input: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError>;
}

/// Optional Desktop-only fallback executing rare external Tcl packages via `tclsh`.
#[cfg(not(target_arch = "wasm32"))]
pub trait TclFallbackHost {
    fn eval_tcl(&self, script: &str) -> Result<String, ScriptError>;
}

/// Native subprocess `tclsh` backend implementing [`TclFallbackHost`]
/// (`#[cfg(not(target_arch = "wasm32"))]`).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct NativeTclFallbackHost {
    pub tclsh_bin: std::path::PathBuf,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for NativeTclFallbackHost {
    fn default() -> Self {
        let bin = lunarschem_toolpaths::program(lunarschem_toolpaths::Tool::Tclsh);
        Self {
            tclsh_bin: bin,
            timeout_ms: 5_000,
            max_output_bytes: 1024 * 1024,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl TclFallbackHost for NativeTclFallbackHost {
    fn eval_tcl(&self, script: &str) -> Result<String, ScriptError> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        use std::sync::mpsc;
        use std::thread;
        use std::time::{Duration, Instant};

        const MAX_INPUT_BYTES: usize = 2 * 1024 * 1024;
        if script.len() > MAX_INPUT_BYTES {
            return Err(ScriptError::InputTooLarge {
                size: script.len(),
                max: MAX_INPUT_BYTES,
            });
        }

        let mut child = lunarschem_toolpaths::launch::prepare(&mut Command::new(&self.tclsh_bin))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                ScriptError::Eval(format!(
                    "failed to launch `{}`: {e}",
                    self.tclsh_bin.display()
                ))
            })?;

        let cap = self.max_output_bytes.max(1024);
        let (out_tx, out_rx) = mpsc::channel();
        let (err_tx, err_rx) = mpsc::channel();
        let stdout_handle = child.stdout.take().map(|p| {
            thread::spawn(move || {
                let _ = out_tx.send(read_bounded_stream(p, cap));
            })
        });
        let stderr_handle = child.stderr.take().map(|p| {
            thread::spawn(move || {
                let _ = err_tx.send(read_bounded_stream(p, cap / 2));
            })
        });

        let stdin_handle = child.stdin.take().map(|mut stdin| {
            let bytes = script.as_bytes().to_vec();
            thread::spawn(move || {
                let _ = stdin.write_all(&bytes);
            })
        });

        let timeout = Duration::from_millis(self.timeout_ms.clamp(100, 30_000));
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if started.elapsed() >= timeout {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = out_rx.recv_timeout(Duration::from_millis(250));
                        let _ = err_rx.recv_timeout(Duration::from_millis(250));
                        drop(stdin_handle);
                        drop(stdout_handle);
                        drop(stderr_handle);
                        return Err(ScriptError::LimitExceeded(
                            "tclsh fallback exceeded timeout_ms",
                        ));
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_rx.recv_timeout(Duration::from_millis(250));
                    let _ = err_rx.recv_timeout(Duration::from_millis(250));
                    drop(stdin_handle);
                    drop(stdout_handle);
                    drop(stderr_handle);
                    return Err(ScriptError::Eval(format!("failed waiting on tclsh: {e}")));
                }
            }
        };

        if let Some(h) = stdin_handle {
            let _ = h.join();
        }
        let stdout = if stdout_handle.is_some() {
            out_rx
                .recv_timeout(Duration::from_millis(500))
                .unwrap_or_else(|_| Ok(String::new()))?
        } else {
            String::new()
        };
        let stderr = if stderr_handle.is_some() {
            err_rx
                .recv_timeout(Duration::from_millis(500))
                .unwrap_or_else(|_| Ok(String::new()))?
        } else {
            String::new()
        };
        if let Some(h) = stdout_handle {
            let _ = h.join();
        }
        if let Some(h) = stderr_handle {
            let _ = h.join();
        }

        if !status.success() {
            let err_msg = stderr.trim();
            let detail = if err_msg.is_empty() {
                format!("tclsh exited with status {}", status.code().unwrap_or(-1))
            } else {
                err_msg.to_owned()
            };
            return Err(ScriptError::Eval(detail));
        }

        Ok(stdout.trim_end_matches(['\r', '\n']).to_owned())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_bounded_stream<R: std::io::Read>(
    reader: R,
    max_bytes: usize,
) -> Result<String, ScriptError> {
    use std::io::Read as _;
    let mut buf = Vec::new();
    reader
        .take(max_bytes.saturating_add(1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| ScriptError::Eval(format!("failed reading tclsh pipe: {e}")))?;
    if buf.len() > max_bytes {
        return Err(ScriptError::LimitExceeded(
            "tclsh fallback output exceeded max_output_bytes",
        ));
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}
