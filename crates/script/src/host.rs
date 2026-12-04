// SPDX-License-Identifier: GPL-3.0-or-later
//! Host-agnostic virtual filesystem, schematic host bridge, and inline evaluator traits.

use std::collections::{BTreeMap, BTreeSet};

use crate::ScriptError;

/// Platform-agnostic virtual filesystem used by script engines (`source`, `file`, `info`).
pub trait ScriptVfs {
    fn read_to_string(&self, path: &str, max_bytes: usize) -> Result<String, ScriptError>;
    fn exists(&self, path: &str) -> bool;
    fn is_dir(&self, path: &str) -> bool;
    fn is_file(&self, path: &str) -> bool;
    fn current_dir(&self) -> String;
    fn env_var(&self, name: &str) -> Option<String>;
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
        std::env::var(name).ok()
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_vfs_enforces_size_limit_and_tracks_paths() {
        let mut vfs = MemoryVfs::new("/proj");
        vfs.insert_file("/proj/xschemrc", "set a 1");
        vfs.env.insert("PDK_ROOT".into(), "/pdks".into());

        assert!(vfs.exists("/proj/xschemrc"));
        assert!(vfs.is_file("/proj/xschemrc"));
        assert!(vfs.is_dir("/proj"));
        assert_eq!(vfs.current_dir(), "/proj");
        assert_eq!(vfs.env_var("PDK_ROOT").as_deref(), Some("/pdks"));
        assert_eq!(
            vfs.read_to_string("/proj/xschemrc", 64),
            Ok("set a 1".into())
        );
        assert!(matches!(
            vfs.read_to_string("/proj/xschemrc", 3),
            Err(ScriptError::InputTooLarge { .. })
        ));
    }
}
