// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust, step-budgeted sandboxed Tcl 8.x runtime (`TclInterp`).

use std::collections::BTreeMap;

use crate::host::{ExprEvaluator, ScriptHost, ScriptVfs};
use crate::{ScriptError, ScriptLimits};

use super::builtins::{dispatch_builtin, format_tcl_list, parse_tcl_list};
use super::expr::eval_expr_with_vars;
use super::parser::{Command, Script, VarRef, Word, WordPart, parse_script_with_limits};

/// Most scripts inside one another. Each takes room on the stack of the program, which a web page has
/// little of.
const MAX_FLOW_DEPTH: usize = 256;
const TOO_LARGE: ScriptError = ScriptError::LimitExceeded("tcl value exceeded max_var_bytes");

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Flow {
    Normal(String),
    Return(String),
    Break,
    Continue,
}

#[derive(Debug, Clone)]
pub(super) struct TclProc {
    pub(super) params: Vec<ProcParam>,
    pub(super) body: String,
}

#[derive(Debug, Clone)]
pub(super) struct ProcParam {
    pub(super) name: String,
    pub(super) default: Option<String>,
    pub(super) is_variadic_args: bool,
}

#[derive(Debug, Clone)]
enum UpvarTarget {
    Global(String),
    Frame { frame_idx: usize, name: String },
}

#[derive(Debug, Clone, Default)]
struct Frame {
    locals: BTreeMap<String, String>,
    local_arrays: BTreeMap<String, BTreeMap<String, String>>,
    upvars: BTreeMap<String, UpvarTarget>,
}

/// Pure-Rust sandboxed Tcl interpreter implementing [`ExprEvaluator`].
#[derive(Debug, Clone)]
pub struct TclInterp {
    pub limits: ScriptLimits,
    pub steps: usize,
    eval_depth: usize,
    /// Scripts, bodies and commands in brackets that run inside one another.
    flow_depth: usize,
    var_bytes: usize,
    pub current_script: String,
    pub output: Vec<String>,
    stdout_buf: String,
    stderr_buf: String,
    pub(super) globals: BTreeMap<String, String>,
    pub(super) global_arrays: BTreeMap<String, BTreeMap<String, String>>,
    frames: Vec<Frame>,
    pub(super) procs: BTreeMap<String, TclProc>,
}

impl Default for TclInterp {
    fn default() -> Self {
        Self::new(ScriptLimits::default())
    }
}

impl TclInterp {
    #[must_use]
    pub fn new(limits: ScriptLimits) -> Self {
        Self {
            limits,
            steps: 0,
            eval_depth: 0,
            flow_depth: 0,
            var_bytes: 0,
            current_script: String::new(),
            output: Vec::new(),
            stdout_buf: String::new(),
            stderr_buf: String::new(),
            globals: BTreeMap::new(),
            global_arrays: BTreeMap::new(),
            frames: Vec::new(),
            procs: BTreeMap::new(),
        }
    }

    /// Captured `stdout` text emitted by `puts` commands.
    #[must_use]
    pub fn stdout(&self) -> &str {
        &self.stdout_buf
    }

    /// Captured `stderr` text emitted by `puts stderr` commands.
    #[must_use]
    pub fn stderr(&self) -> &str {
        &self.stderr_buf
    }

    /// Clear captured `puts` stdout/stderr/log buffers.
    pub fn clear_output(&mut self) {
        self.output.clear();
        self.stdout_buf.clear();
        self.stderr_buf.clear();
    }

    /// Execute an `xschem` Tcl generator script (e.g. `res.tcl`, `tier.tcl`) in a fresh
    /// sandboxed interpreter seeded with `argv`, `argc`, and `argv0`, returning `stdout`.
    pub fn eval_generator_script(
        limits: ScriptLimits,
        script_name: &str,
        script_source: &str,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        let mut interp = Self::new(limits);
        interp.current_script = script_name.to_owned();
        interp.set_global("argv", format_tcl_list(args));
        interp.set_global("argc", args.len().to_string());
        interp.set_global("argv0", script_name);
        let _ = interp.eval(script_source, vfs, host)?;
        Ok(interp.stdout_buf)
    }

    /// Evaluate a raw Tcl script string.
    pub fn eval(
        &mut self,
        src: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        if self.eval_depth == 0 {
            self.steps = 0;
        }
        // A file that sources itself, or `eval` inside `eval`, nests here and not in a call frame.
        if self.eval_depth >= self.limits.max_nesting_depth {
            return Err(ScriptError::LimitExceeded(
                "Tcl script nesting exceeds max_nesting_depth",
            ));
        }
        self.eval_depth += 1;
        let res = (|| {
            let script = parse_script_with_limits(src, &self.limits)?;
            self.eval_top(&script, vfs, host)
        })();
        self.eval_depth = self.eval_depth.saturating_sub(1);
        res
    }

    /// Evaluate a `tcleval(...)` inline schematic/symbol attribute expression.
    pub fn eval_tcleval(
        &mut self,
        input: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        if self.eval_depth == 0 {
            self.steps = 0;
        }
        // A file that sources itself, or `eval` inside `eval`, nests here and not in a call frame.
        if self.eval_depth >= self.limits.max_nesting_depth {
            return Err(ScriptError::LimitExceeded(
                "Tcl script nesting exceeds max_nesting_depth",
            ));
        }
        self.eval_depth += 1;
        let res = (|| {
            let mut current = input.to_owned();
            for _ in 0..4 {
                let next = if contains_tcleval(&current) {
                    self.expand_tcleval_spans(&current, vfs, host)?
                } else if current == input {
                    self.subst_text(&current, true, true, true, vfs, host)?
                } else {
                    break;
                };
                if next == current {
                    break;
                }
                current = next;
                if !contains_tcleval(&current) {
                    break;
                }
            }
            Ok(current)
        })();
        self.eval_depth = self.eval_depth.saturating_sub(1);
        res
    }

    fn expand_tcleval_spans(
        &mut self,
        input: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        let mut out = String::with_capacity(input.len());
        let mut cursor = 0usize;
        while let Some(start) = find_next_tcleval_start(input, cursor) {
            out.push_str(input.get(cursor..start).unwrap_or(""));
            let inner_start = start + "tcleval(".len();
            let rest = input.get(inner_start..).unwrap_or("");
            let inner_end =
                find_matching_tcleval_paren(rest).map(|rel_end| inner_start + rel_end)?;
            let inner = input.get(inner_start..inner_end).unwrap_or("");
            let evaluated = self.subst_text(inner, true, true, true, vfs, host)?;
            if out.len().saturating_add(evaluated.len()) > self.limits.max_script_bytes {
                return Err(ScriptError::LimitExceeded(
                    "tcleval output exceeded max_script_bytes",
                ));
            }
            out.push_str(&evaluated);
            cursor = inner_end + 1;
        }
        out.push_str(input.get(cursor..).unwrap_or(""));
        Ok(out)
    }

    /// Read a global or current-frame scalar/array variable.
    #[must_use]
    pub fn get_var(&self, name: &str, index: Option<&str>, vfs: &dyn ScriptVfs) -> Option<String> {
        let (is_global, norm) = normalize_var_name(name);
        if (norm == "env" || name == "::env") && index.is_some() {
            let key = index?;
            if let Some(val) = self
                .global_arrays
                .get("env")
                .and_then(|arr| arr.get(key))
                .cloned()
            {
                return Some(val);
            }
            return vfs.env_var(key);
        }

        if !is_global && !self.frames.is_empty() {
            return self.get_in_frame(self.frames.len() - 1, norm, index);
        }

        match index {
            Some(k) => self
                .global_arrays
                .get(norm)
                .and_then(|arr| arr.get(k))
                .cloned(),
            None => self.globals.get(norm).cloned(),
        }
    }

    /// Set a global or current-frame scalar/array variable.
    pub fn set_var(&mut self, name: &str, index: Option<&str>, value: String) {
        let _ = self.try_set_var(name, index, value);
    }

    /// Set a global or current-frame scalar/array variable, enforcing `limits.max_var_bytes`.
    pub(super) fn try_set_var(
        &mut self,
        name: &str,
        index: Option<&str>,
        value: String,
    ) -> Result<(), ScriptError> {
        let (is_global, norm) = normalize_var_name(name);
        if !is_global && !self.frames.is_empty() {
            return self.set_in_frame(self.frames.len() - 1, norm, index, value);
        }
        let max_bytes = self.limits.max_var_bytes;
        match index {
            Some(k) => {
                let is_new_arr = !self.global_arrays.contains_key(norm);
                let arr_name_cost = if is_new_arr { norm.len() } else { 0 };
                let old_entry = self
                    .global_arrays
                    .get(norm)
                    .and_then(|arr| arr.get(k))
                    .map(String::len);
                let delta_add = arr_name_cost
                    .saturating_add(if old_entry.is_some() { 0 } else { k.len() })
                    .saturating_add(value.len());
                let delta_sub = old_entry.unwrap_or(0);
                let next_total = self
                    .var_bytes
                    .saturating_sub(delta_sub)
                    .saturating_add(delta_add);
                if next_total > max_bytes {
                    return Err(ScriptError::LimitExceeded(
                        "tcl variable memory exceeded max_var_bytes",
                    ));
                }
                self.var_bytes = next_total;
                self.global_arrays
                    .entry(norm.to_owned())
                    .or_default()
                    .insert(k.to_owned(), value);
            }
            None => {
                let old_len = self.globals.get(norm).map(String::len);
                let delta_add =
                    if old_len.is_some() { 0 } else { norm.len() }.saturating_add(value.len());
                let next_total = self
                    .var_bytes
                    .saturating_sub(old_len.unwrap_or(0))
                    .saturating_add(delta_add);
                if next_total > max_bytes {
                    return Err(ScriptError::LimitExceeded(
                        "tcl variable memory exceeded max_var_bytes",
                    ));
                }
                self.var_bytes = next_total;
                self.globals.insert(norm.to_owned(), value);
            }
        }
        Ok(())
    }

    /// Set a global scalar variable directly.
    pub fn set_global(&mut self, name: &str, value: impl Into<String>) {
        let (_, norm) = normalize_var_name(name);
        let value = value.into();
        let old_len = self.globals.get(norm).map(String::len);
        let delta_add = if old_len.is_some() { 0 } else { norm.len() }.saturating_add(value.len());
        let next_total = self
            .var_bytes
            .saturating_sub(old_len.unwrap_or(0))
            .saturating_add(delta_add);
        if next_total <= self.limits.max_var_bytes {
            self.var_bytes = next_total;
            self.globals.insert(norm.to_owned(), value);
        }
    }

    /// Remove a global variable directly (used for temporary session overrides).
    pub fn unset_global(&mut self, name: &str) {
        let (_, norm) = normalize_var_name(name);
        if let Some(old) = self.globals.remove(norm) {
            self.var_bytes = self
                .var_bytes
                .saturating_sub(norm.len().saturating_add(old.len()));
        }
    }

    /// Set or clear the active SPICE simulator override used by built-in `sim_is_*` procs.
    pub fn set_spice_simulator(&mut self, simulator: Option<&str>) {
        match simulator.map(str::trim).filter(|s| !s.is_empty()) {
            Some(sim) => self.set_global("lunarschem_spice_simulator", sim),
            None => self.unset_global("lunarschem_spice_simulator"),
        }
    }

    /// Read a global scalar variable directly.
    #[must_use]
    pub fn get_global(&self, name: &str) -> Option<&str> {
        let (_, norm) = normalize_var_name(name);
        self.globals.get(norm).map(String::as_str)
    }

    /// Read a global array map directly.
    #[must_use]
    pub fn get_global_array(&self, name: &str) -> Option<&BTreeMap<String, String>> {
        let (_, norm) = normalize_var_name(name);
        self.global_arrays.get(norm)
    }

    pub(super) fn tick(&mut self) -> Result<(), ScriptError> {
        self.steps += 1;
        if self.steps > self.limits.max_eval_steps {
            return Err(ScriptError::LimitExceeded(
                "Tcl interpreter exceeded max_eval_steps",
            ));
        }
        Ok(())
    }

    pub(super) fn eval_top(
        &mut self,
        script: &Script,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        match self.eval_script_flow(script, vfs, host)? {
            Flow::Normal(v) | Flow::Return(v) => Ok(v),
            Flow::Break => Err(ScriptError::Eval(
                "invoked \"break\" outside of a loop".into(),
            )),
            Flow::Continue => Err(ScriptError::Eval(
                "invoked \"continue\" outside of a loop".into(),
            )),
        }
    }

    pub(super) fn eval_body_flow(
        &mut self,
        src: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        let script = parse_script_with_limits(src, &self.limits)?;
        self.eval_script_flow(&script, vfs, host)
    }

    /// Every way of running Tcl inside Tcl comes through here, so this is where its depth is limited.
    pub(super) fn eval_script_flow(
        &mut self,
        script: &Script,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        if self.flow_depth >= MAX_FLOW_DEPTH {
            return Err(ScriptError::LimitExceeded("Tcl script nesting is too deep"));
        }
        self.flow_depth += 1;
        let flow = self.run_commands(script, vfs, host);
        self.flow_depth = self.flow_depth.saturating_sub(1);
        flow
    }

    fn run_commands(
        &mut self,
        script: &Script,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        let mut last = String::new();
        for cmd in &script.commands {
            match self.eval_command(cmd, vfs, host)? {
                Flow::Normal(v) => last = v,
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal(last))
    }

    fn eval_command(
        &mut self,
        cmd: &Command,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        self.tick()?;
        let mut args = Vec::with_capacity(cmd.words.len());
        let mut size = 0usize;
        for word in &cmd.words {
            let known = args.len();
            match word {
                Word::Expand(inner) => {
                    let raw = self.eval_word(inner, vfs, host)?;
                    args.extend(parse_tcl_list(&raw)?);
                }
                other => args.push(self.eval_word(other, vfs, host)?),
            }
            let added = args.iter().skip(known).map(String::len).sum();
            size = size.saturating_add(added);
            if size > self.limits.max_var_bytes.saturating_mul(2) {
                return Err(TOO_LARGE);
            }
        }
        let Some(name) = args.first().map(String::as_str) else {
            return Ok(Flow::Normal(String::new()));
        };
        let rest = &args[1..];
        self.dispatch_command(name, rest, vfs, host)
    }

    pub(super) fn eval_word(
        &mut self,
        word: &Word,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        match word {
            Word::Braced(s) => Ok(s.clone()),
            Word::Parts(parts) => self.eval_parts(parts, vfs, host),
            Word::Expand(inner) => self.eval_word(inner, vfs, host),
        }
    }

    fn eval_parts(
        &mut self,
        parts: &[WordPart],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        let mut out = String::new();
        for part in parts {
            match part {
                WordPart::Literal(s) => out.push_str(s),
                WordPart::Var(v) => out.push_str(&self.resolve_var_ref(v, vfs, host)?),
                WordPart::CommandSub(sub) => {
                    let val = self.eval_top(sub, vfs, host)?;
                    out.push_str(&val);
                }
            }
            if out.len() > self.limits.max_var_bytes {
                return Err(TOO_LARGE);
            }
        }
        Ok(out)
    }

    fn resolve_var_ref(
        &mut self,
        v: &VarRef,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        let idx = match &v.index {
            Some(parts) => Some(self.eval_parts(parts, vfs, host)?),
            None => None,
        };
        self.get_var(&v.name, idx.as_deref(), vfs).ok_or_else(|| {
            let display = match &idx {
                Some(i) => format!("{}({i})", v.name),
                None => v.name.clone(),
            };
            ScriptError::Eval(format!("can't read \"{display}\": no such variable"))
        })
    }

    pub(super) fn eval_expr_str(
        &mut self,
        expr_src: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<super::expr::ExprValue, ScriptError> {
        let substituted = self.subst_expr_commands(expr_src, vfs, host)?;
        let limits = self.limits;
        eval_expr_with_vars(&substituted, &limits, &mut |name, idx| {
            self.get_var(name, idx, vfs)
        })
    }

    pub(super) fn eval_bool_expr(
        &mut self,
        expr_src: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<bool, ScriptError> {
        self.eval_expr_str(expr_src, vfs, host)?.as_bool()
    }

    fn subst_expr_commands(
        &mut self,
        text: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        let mut out = String::with_capacity(text.len());
        let mut pos = 0usize;
        let mut brace_depth = 0usize;
        let mut in_quote = false;
        while pos < text.len() {
            let rest = text.get(pos..).unwrap_or("");
            let Some(ch) = rest.chars().next() else {
                break;
            };
            match ch {
                '\\' => {
                    pos += 1;
                    out.push('\\');
                    if let Some(next) = text.get(pos..).and_then(|s| s.chars().next()) {
                        pos += next.len_utf8();
                        out.push(next);
                    }
                }
                '"' if brace_depth == 0 => {
                    in_quote = !in_quote;
                    pos += 1;
                    out.push('"');
                }
                '{' if !in_quote => {
                    brace_depth += 1;
                    pos += 1;
                    out.push('{');
                }
                '}' if !in_quote && brace_depth > 0 => {
                    brace_depth -= 1;
                    pos += 1;
                    out.push('}');
                }
                '[' if brace_depth == 0 => {
                    if let Some((sub_src, consumed)) = extract_bracketed_cmd(rest)? {
                        pos += consumed;
                        let val = self.eval(&sub_src, vfs, host)?;
                        if in_quote {
                            out.push_str(&val);
                        } else {
                            out.push_str(&format_expr_braced_operand(&val));
                        }
                    } else {
                        pos += 1;
                        out.push('[');
                    }
                }
                _ => {
                    pos += ch.len_utf8();
                    out.push(ch);
                }
            }
            if out.len() > self.limits.max_var_bytes {
                return Err(TOO_LARGE);
            }
        }
        Ok(out)
    }

    pub(super) fn subst_text(
        &mut self,
        text: &str,
        do_backslashes: bool,
        do_vars: bool,
        do_cmds: bool,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        let mut out = String::with_capacity(text.len());
        let mut pos = 0usize;
        while pos < text.len() {
            let rest = text.get(pos..).unwrap_or("");
            let Some(ch) = rest.chars().next() else {
                break;
            };
            match ch {
                '\\' if do_backslashes => {
                    pos += 1;
                    let after = text.get(pos..).unwrap_or("");
                    if let Some(next) = after.chars().next() {
                        pos += next.len_utf8();
                        match next {
                            'n' => out.push('\n'),
                            't' => out.push('\t'),
                            'r' => out.push('\r'),
                            other => out.push(other),
                        }
                    } else {
                        out.push('\\');
                    }
                }
                '$' if do_vars => {
                    if let Some((var_ref, consumed)) = parse_inline_var_ref(rest, &self.limits)? {
                        pos += consumed;
                        out.push_str(&self.resolve_var_ref(&var_ref, vfs, host)?);
                    } else {
                        pos += 1;
                        out.push('$');
                    }
                }
                '[' if do_cmds => {
                    if let Some((sub_src, consumed)) = extract_bracketed_cmd(rest)? {
                        pos += consumed;
                        let val = self.eval(&sub_src, vfs, host)?;
                        out.push_str(&val);
                    } else {
                        pos += 1;
                        out.push('[');
                    }
                }
                _ => {
                    pos += ch.len_utf8();
                    out.push(ch);
                }
            }
            if out.len() > self.limits.max_var_bytes {
                return Err(TOO_LARGE);
            }
        }
        Ok(out)
    }

    fn dispatch_command(
        &mut self,
        name: &str,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        match name {
            "exec" | "open" | "socket" => Err(ScriptError::Eval(format!(
                "sandbox blocked external OS command `{name}`"
            ))),
            "set" => self.cmd_set(args, vfs).map(Flow::Normal),
            "unset" => self.cmd_unset(args).map(Flow::Normal),
            "append" => self.cmd_append(args, vfs).map(Flow::Normal),
            "incr" => self.cmd_incr(args, vfs).map(Flow::Normal),
            "global" => self.cmd_global(args).map(Flow::Normal),
            "upvar" => self.cmd_upvar(args).map(Flow::Normal),
            "uplevel" => self.cmd_uplevel(args, vfs, host),
            "array" => self.cmd_array(args, vfs).map(Flow::Normal),
            "proc" => self.cmd_proc(args).map(Flow::Normal),
            "return" => Ok(Flow::Return(args.first().cloned().unwrap_or_default())),
            "break" => Ok(Flow::Break),
            "continue" => Ok(Flow::Continue),
            "if" => self.cmd_if(args, vfs, host),
            "foreach" => self.cmd_foreach(args, vfs, host),
            "for" => self.cmd_for(args, vfs, host),
            "while" => self.cmd_while(args, vfs, host),
            "switch" => self.cmd_switch(args, vfs, host),
            "catch" => self.cmd_catch(args, vfs, host).map(Flow::Normal),
            "eval" => {
                let joined = args.join(" ");
                self.eval_body_flow(&joined, vfs, host)
            }
            "subst" => self.cmd_subst(args, vfs, host).map(Flow::Normal),
            "puts" => self.cmd_puts(args).map(Flow::Normal),
            _ => {
                if let Some(p) = self.procs.get(name).cloned() {
                    self.call_proc(name, &p, args, vfs, host).map(Flow::Normal)
                } else {
                    dispatch_builtin(self, name, args, vfs, host).map(Flow::Normal)
                }
            }
        }
    }

    fn cmd_set(&mut self, args: &[String], vfs: &dyn ScriptVfs) -> Result<String, ScriptError> {
        let (var_name, idx) = match args.first() {
            Some(spec) => split_var_spec(spec),
            None => {
                return Err(ScriptError::Eval(
                    "wrong # args: should be \"set varName ?newValue?\"".into(),
                ));
            }
        };
        match args {
            [_] => self.get_var(var_name, idx, vfs).ok_or_else(|| {
                ScriptError::Eval(format!("can't read \"{var_name}\": no such variable"))
            }),
            [_, val] => {
                self.try_set_var(var_name, idx, val.clone())?;
                Ok(val.clone())
            }
            _ => Err(ScriptError::Eval(
                "wrong # args: should be \"set varName ?newValue?\"".into(),
            )),
        }
    }

    fn cmd_unset(&mut self, args: &[String]) -> Result<String, ScriptError> {
        let mut nocomplain = false;
        let mut idx_start = 0usize;
        for (i, arg) in args.iter().enumerate() {
            if arg == "-nocomplain" {
                nocomplain = true;
                idx_start = i + 1;
            } else if arg == "--" {
                idx_start = i + 1;
                break;
            } else {
                break;
            }
        }
        for spec in &args[idx_start..] {
            let (name, key) = split_var_spec(spec);
            let existed = self.unset_var(name, key);
            if !existed && !nocomplain {
                return Err(ScriptError::Eval(format!(
                    "can't unset \"{spec}\": no such variable"
                )));
            }
        }
        Ok(String::new())
    }

    fn cmd_append(&mut self, args: &[String], vfs: &dyn ScriptVfs) -> Result<String, ScriptError> {
        let Some(spec) = args.first() else {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"append varName ?value ...?\"".into(),
            ));
        };
        let (name, idx) = split_var_spec(spec);
        let mut cur = self.get_var(name, idx, vfs).unwrap_or_default();
        for piece in args.get(1..).unwrap_or(&[]) {
            if cur.len().saturating_add(piece.len()) > self.limits.max_var_bytes {
                return Err(ScriptError::LimitExceeded(
                    "tcl variable memory exceeded max_var_bytes",
                ));
            }
            cur.push_str(piece);
        }
        self.try_set_var(name, idx, cur.clone())?;
        Ok(cur)
    }

    fn cmd_incr(&mut self, args: &[String], vfs: &dyn ScriptVfs) -> Result<String, ScriptError> {
        let [spec, rest @ ..] = args else {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"incr varName ?increment?\"".into(),
            ));
        };
        if rest.len() > 1 {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"incr varName ?increment?\"".into(),
            ));
        }
        let (name, idx) = split_var_spec(spec);
        let cur = match self.get_var(name, idx, vfs) {
            Some(s) => s
                .trim()
                .parse::<i64>()
                .map_err(|_| ScriptError::Eval(format!("expected integer but got \"{s}\"")))?,
            None => 0,
        };
        let delta = if let Some(d) = rest.first() {
            d.trim()
                .parse::<i64>()
                .map_err(|_| ScriptError::Eval(format!("expected integer but got \"{d}\"")))?
        } else {
            1
        };
        let next = cur
            .checked_add(delta)
            .ok_or_else(|| ScriptError::Eval("integer overflow in incr".into()))?;
        let s = next.to_string();
        self.try_set_var(name, idx, s.clone())?;
        Ok(s)
    }

    fn cmd_global(&mut self, args: &[String]) -> Result<String, ScriptError> {
        if let Some(frame) = self.frames.last_mut() {
            for arg in args {
                let (_, norm) = normalize_var_name(arg);
                frame
                    .upvars
                    .insert(norm.to_owned(), UpvarTarget::Global(norm.to_owned()));
            }
        }
        Ok(String::new())
    }

    fn cmd_upvar(&mut self, args: &[String]) -> Result<String, ScriptError> {
        if args.len() < 2 {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"upvar ?level? otherVar localVar ...\"".into(),
            ));
        }
        let (target_frame, pair_start) = if args.len() % 2 == 1 {
            (self.resolve_frame_level(&args[0])?, 1usize)
        } else {
            (self.resolve_frame_level("1")?, 0usize)
        };
        let cur_idx = self.frames.len().saturating_sub(1);
        for pair in args[pair_start..].as_chunks::<2>().0 {
            let (_, other) = normalize_var_name(&pair[0]);
            let (_, local) = normalize_var_name(&pair[1]);
            let target = match target_frame {
                None => UpvarTarget::Global(other.to_owned()),
                Some(idx) if self.leads_to(idx, other, cur_idx, local) => {
                    return Err(ScriptError::Eval(
                        "can't upvar from variable to itself".into(),
                    ));
                }
                Some(idx) => UpvarTarget::Frame {
                    frame_idx: idx,
                    name: other.to_owned(),
                },
            };
            if let Some(frame) = self.frames.get_mut(cur_idx) {
                frame.upvars.insert(local.to_owned(), target);
            }
        }
        Ok(String::new())
    }

    /// Whether the variable `name` of `frame` is `to_name` of `to_frame`, itself or through other links.
    fn leads_to(&self, frame: usize, name: &str, to_frame: usize, to_name: &str) -> bool {
        let (mut frame, mut name) = (frame, name);
        loop {
            if (frame, name) == (to_frame, to_name) {
                return true;
            }
            match self.frames.get(frame).and_then(|f| f.upvars.get(name)) {
                Some(UpvarTarget::Frame {
                    frame_idx,
                    name: next,
                }) => (frame, name) = (*frame_idx, next),
                _ => return false,
            }
        }
    }

    fn cmd_uplevel(
        &mut self,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        if args.is_empty() {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"uplevel ?level? command ?arg ...?\"".into(),
            ));
        }
        let (target_frame, cmd_start) = if args.len() >= 2 && is_level_spec(&args[0]) {
            (self.resolve_frame_level(&args[0])?, 1usize)
        } else {
            (self.resolve_frame_level("1")?, 0usize)
        };
        let body = if args[cmd_start..].len() == 1 {
            args[cmd_start].clone()
        } else {
            args[cmd_start..].join(" ")
        };
        let keep_len = target_frame.map_or(0, |idx| idx + 1);
        let popped = self.frames.split_off(keep_len.min(self.frames.len()));
        let res = self.eval_body_flow(&body, vfs, host);
        self.frames.extend(popped);
        res
    }

    fn cmd_array(&mut self, args: &[String], vfs: &dyn ScriptVfs) -> Result<String, ScriptError> {
        if args.len() < 2 {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"array option arrayName ?arg ...?\"".into(),
            ));
        }
        let sub = args[0].as_str();
        let raw_name = &args[1];
        match sub {
            "unset" => {
                self.unset_array(raw_name);
                Ok(String::new())
            }
            "exists" => Ok(if self.get_array_map(raw_name, vfs).is_some() {
                "1".into()
            } else {
                "0".into()
            }),
            "size" => Ok(self
                .get_array_map(raw_name, vfs)
                .map_or(0, |m| m.len())
                .to_string()),
            "names" => {
                let names: Vec<String> = self
                    .get_array_map(raw_name, vfs)
                    .map(|m| m.keys().cloned().collect())
                    .unwrap_or_default();
                Ok(format_tcl_list(&names))
            }
            "get" => {
                let mut pairs = Vec::new();
                if let Some(m) = self.get_array_map(raw_name, vfs) {
                    for (k, v) in m {
                        pairs.push(k.clone());
                        pairs.push(v.clone());
                    }
                }
                Ok(format_tcl_list(&pairs))
            }
            "set" => {
                let Some(items_str) = args.get(2) else {
                    return Err(ScriptError::Eval("missing list for array set".into()));
                };
                let items = parse_tcl_list(items_str)?;
                if items.len() % 2 != 0 {
                    return Err(ScriptError::Eval(
                        "list must have an even number of elements for array set".into(),
                    ));
                }
                for [k, v] in items.as_chunks::<2>().0 {
                    self.try_set_var(raw_name, Some(k), v.clone())?;
                }
                Ok(String::new())
            }
            _ => Err(ScriptError::Eval(format!(
                "unknown array subcommand `{sub}`"
            ))),
        }
    }

    fn cmd_proc(&mut self, args: &[String]) -> Result<String, ScriptError> {
        if args.len() != 3 {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"proc name args body\"".into(),
            ));
        }
        let raw_params = parse_tcl_list(&args[1])?;
        let mut params = Vec::with_capacity(raw_params.len());
        for (idx, p) in raw_params.iter().enumerate() {
            let fields = parse_tcl_list(p)?;
            if fields.is_empty() || fields.len() > 2 {
                return Err(ScriptError::Eval(format!(
                    "too many fields in argument specifier \"{p}\""
                )));
            }
            let pname = fields[0].clone();
            let is_args = pname == "args" && idx + 1 == raw_params.len() && fields.len() == 1;
            params.push(ProcParam {
                name: pname,
                default: fields.get(1).cloned(),
                is_variadic_args: is_args,
            });
        }
        let (_, norm_name) = normalize_var_name(&args[0]);
        self.procs.insert(
            norm_name.to_owned(),
            TclProc {
                params,
                body: args[2].clone(),
            },
        );
        Ok(String::new())
    }

    fn call_proc(
        &mut self,
        name: &str,
        proc_def: &TclProc,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        if self.frames.len() >= self.limits.max_nesting_depth {
            return Err(ScriptError::LimitExceeded(
                "Tcl call stack depth exceeds max_nesting_depth",
            ));
        }
        let mut frame = Frame::default();
        let mut arg_idx = 0usize;
        for param in &proc_def.params {
            if param.is_variadic_args {
                let rest: Vec<String> = args.get(arg_idx..).unwrap_or(&[]).to_vec();
                frame
                    .locals
                    .insert(param.name.clone(), format_tcl_list(&rest));
                arg_idx = args.len();
            } else if let Some(val) = args.get(arg_idx) {
                frame.locals.insert(param.name.clone(), val.clone());
                arg_idx += 1;
            } else if let Some(def) = &param.default {
                frame.locals.insert(param.name.clone(), def.clone());
            } else {
                return Err(ScriptError::Eval(format!(
                    "no value given for parameter \"{}\" to \"{name}\"",
                    param.name
                )));
            }
        }
        if arg_idx < args.len() {
            return Err(ScriptError::Eval(format!(
                "wrong # args: too many arguments calling \"{name}\""
            )));
        }

        let added_bytes = frame_byte_size(&frame);
        let next_total = self.var_bytes.saturating_add(added_bytes);
        if next_total > self.limits.max_var_bytes {
            return Err(ScriptError::LimitExceeded(
                "tcl variable memory exceeded max_var_bytes",
            ));
        }
        self.var_bytes = next_total;
        self.frames.push(frame);
        let res = self.eval_body_flow(&proc_def.body, vfs, host);
        if let Some(popped) = self.frames.pop() {
            self.var_bytes = self.var_bytes.saturating_sub(frame_byte_size(&popped));
        }
        match res? {
            Flow::Normal(v) | Flow::Return(v) => Ok(v),
            Flow::Break => Err(ScriptError::Eval(
                "invoked \"break\" outside of a loop".into(),
            )),
            Flow::Continue => Err(ScriptError::Eval(
                "invoked \"continue\" outside of a loop".into(),
            )),
        }
    }

    fn cmd_if(
        &mut self,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        let mut i = 0usize;
        loop {
            let Some(cond) = args.get(i) else {
                return Err(ScriptError::Eval(
                    "wrong # args: missing condition in if".into(),
                ));
            };
            i += 1;
            if args.get(i).is_some_and(|w| w == "then") {
                i += 1;
            }
            let Some(then_body) = args.get(i) else {
                return Err(ScriptError::Eval("wrong # args: missing body in if".into()));
            };
            i += 1;
            if self.eval_bool_expr(cond, vfs, host)? {
                return self.eval_body_flow(then_body, vfs, host);
            }
            match args.get(i).map(String::as_str) {
                None => return Ok(Flow::Normal(String::new())),
                Some("elseif") => {
                    i += 1;
                }
                Some("else") => {
                    let Some(else_body) = args.get(i + 1) else {
                        return Err(ScriptError::Eval("missing body after else".into()));
                    };
                    if i + 2 != args.len() {
                        return Err(ScriptError::Eval("extra arguments after else body".into()));
                    }
                    return self.eval_body_flow(else_body, vfs, host);
                }
                Some(_) if i + 1 == args.len() => {
                    return self.eval_body_flow(&args[i], vfs, host);
                }
                Some(other) => {
                    return Err(ScriptError::Eval(format!(
                        "unexpected token `{other}` in if"
                    )));
                }
            }
        }
    }

    fn cmd_foreach(
        &mut self,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        if args.len() < 3 || args.len().is_multiple_of(2) {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"foreach varList list ... command\"".into(),
            ));
        }
        let body = &args[args.len() - 1];
        let mut pairs = Vec::new();
        let mut max_iters = 0usize;
        for chunk in args[..args.len() - 1].as_chunks::<2>().0 {
            let vars = parse_tcl_list(&chunk[0])?;
            let items = parse_tcl_list(&chunk[1])?;
            if vars.is_empty() {
                return Err(ScriptError::Eval("foreach varlist is empty".into()));
            }
            let iters = items.len().div_ceil(vars.len());
            max_iters = max_iters.max(iters);
            pairs.push((vars, items));
        }

        for iter in 0..max_iters {
            self.tick()?;
            for (vars, items) in &pairs {
                for (j, var_spec) in vars.iter().enumerate() {
                    let val = items
                        .get(iter * vars.len() + j)
                        .cloned()
                        .unwrap_or_default();
                    let (name, idx) = split_var_spec(var_spec);
                    self.try_set_var(name, idx, val)?;
                }
            }
            match self.eval_body_flow(body, vfs, host)? {
                Flow::Normal(_) | Flow::Continue => {}
                Flow::Break => break,
                ret @ Flow::Return(_) => return Ok(ret),
            }
        }
        Ok(Flow::Normal(String::new()))
    }

    fn cmd_for(
        &mut self,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        if args.len() != 4 {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"for start test next command\"".into(),
            ));
        }
        if let ret @ Flow::Return(_) = self.eval_body_flow(&args[0], vfs, host)? {
            return Ok(ret);
        }
        while self.eval_bool_expr(&args[1], vfs, host)? {
            self.tick()?;
            match self.eval_body_flow(&args[3], vfs, host)? {
                Flow::Normal(_) | Flow::Continue => {}
                Flow::Break => break,
                ret @ Flow::Return(_) => return Ok(ret),
            }
            if let ret @ Flow::Return(_) = self.eval_body_flow(&args[2], vfs, host)? {
                return Ok(ret);
            }
        }
        Ok(Flow::Normal(String::new()))
    }

    fn cmd_while(
        &mut self,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        let [test_expr, body] = args else {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"while test command\"".into(),
            ));
        };
        while self.eval_bool_expr(test_expr, vfs, host)? {
            self.tick()?;
            match self.eval_body_flow(body, vfs, host)? {
                Flow::Normal(_) | Flow::Continue => {}
                Flow::Break => break,
                ret @ Flow::Return(_) => return Ok(ret),
            }
        }
        Ok(Flow::Normal(String::new()))
    }

    fn cmd_switch(
        &mut self,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<Flow, ScriptError> {
        let mut mode = SwitchMode::Exact;
        let mut i = 0usize;
        while let Some(opt) = args.get(i) {
            match opt.as_str() {
                "-exact" => mode = SwitchMode::Exact,
                "-glob" => mode = SwitchMode::Glob,
                "-regexp" => mode = SwitchMode::Regexp,
                "--" => {
                    i += 1;
                    break;
                }
                s if s.starts_with('-') => {
                    return Err(ScriptError::Eval(format!("unknown switch option `{s}`")));
                }
                _ => break,
            }
            i += 1;
        }
        let Some(target) = args.get(i) else {
            return Err(ScriptError::Eval("missing value in switch".into()));
        };
        let rest = &args[i + 1..];
        let items: Vec<String> = if rest.len() == 1 {
            parse_tcl_list(&rest[0])?
        } else {
            rest.to_vec()
        };
        if !items.len().is_multiple_of(2) {
            return Err(ScriptError::Eval(
                "extra switch pattern with no body".into(),
            ));
        }

        let mut matched_idx = None;
        for (pair_idx, pair) in items.as_chunks::<2>().0.iter().enumerate() {
            let pat = &pair[0];
            let is_default = pat == "default" && (pair_idx + 1) * 2 == items.len();
            if is_default || switch_matches(mode, pat, target)? {
                matched_idx = Some(pair_idx);
                break;
            }
        }

        if let Some(mut idx) = matched_idx {
            while idx * 2 + 1 < items.len() {
                let body = &items[idx * 2 + 1];
                if body != "-" {
                    return self.eval_body_flow(body, vfs, host);
                }
                idx += 1;
            }
        }
        Ok(Flow::Normal(String::new()))
    }

    fn cmd_catch(
        &mut self,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        if args.is_empty() || args.len() > 2 {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"catch script ?resultVarName?\"".into(),
            ));
        }
        match self.eval_body_flow(args.first().map_or("", String::as_str), vfs, host) {
            Ok(Flow::Normal(v)) => {
                if let Some(var) = args.get(1) {
                    let (name, idx) = split_var_spec(var);
                    self.try_set_var(name, idx, v)?;
                }
                Ok("0".into())
            }
            Ok(Flow::Return(v)) => {
                if let Some(var) = args.get(1) {
                    let (name, idx) = split_var_spec(var);
                    self.try_set_var(name, idx, v)?;
                }
                Ok("2".into())
            }
            Ok(Flow::Break) => Ok("3".into()),
            Ok(Flow::Continue) => Ok("4".into()),
            Err(err @ ScriptError::LimitExceeded(_)) => Err(err),
            Err(err) => {
                if let Some(var) = args.get(1) {
                    let (name, idx) = split_var_spec(var);
                    self.try_set_var(name, idx, err.to_string())?;
                }
                Ok("1".into())
            }
        }
    }

    fn cmd_subst(
        &mut self,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        let mut do_bs = true;
        let mut do_vars = true;
        let mut do_cmds = true;
        let mut target = None;
        for arg in args {
            match arg.as_str() {
                "-nobackslashes" => do_bs = false,
                "-novariables" => do_vars = false,
                "-nocommands" | "-nocommand" => do_cmds = false,
                _ => target = Some(arg.as_str()),
            }
        }
        let Some(text) = target else {
            return Err(ScriptError::Eval(
                "wrong # args: should be \"subst ?switches? string\"".into(),
            ));
        };
        self.subst_text(text, do_bs, do_vars, do_cmds, vfs, host)
    }

    fn cmd_puts(&mut self, args: &[String]) -> Result<String, ScriptError> {
        let mut idx = 0usize;
        let mut nonewline = false;
        if args.get(idx).map(String::as_str) == Some("-nonewline") {
            nonewline = true;
            idx += 1;
        }
        let rest = args.get(idx..).unwrap_or(&[]);
        let (is_stderr, msg) = match rest {
            [s] => (false, s.as_str()),
            [chan, s] => match chan.as_str() {
                "stdout" => (false, s.as_str()),
                "stderr" => (true, s.as_str()),
                other => {
                    return Err(ScriptError::Eval(format!(
                        "can not find channel named \"{other}\""
                    )));
                }
            },
            _ => {
                return Err(ScriptError::Eval(
                    "wrong # args: should be \"puts ?-nonewline? ?channelId? string\"".into(),
                ));
            }
        };
        let extra_nl = usize::from(!nonewline);
        let total_bytes = self
            .stdout_buf
            .len()
            .saturating_add(self.stderr_buf.len())
            .saturating_add(msg.len())
            .saturating_add(extra_nl);
        if total_bytes > self.limits.max_var_bytes {
            return Err(ScriptError::LimitExceeded(
                "tcl output buffer exceeded max_var_bytes",
            ));
        }
        let target = if is_stderr {
            &mut self.stderr_buf
        } else {
            &mut self.stdout_buf
        };
        target.push_str(msg);
        if !nonewline {
            target.push('\n');
        }
        if self.output.len() < 1024 {
            self.output.push(msg.to_owned());
        }
        Ok(String::new())
    }

    fn get_in_frame(&self, frame_idx: usize, name: &str, index: Option<&str>) -> Option<String> {
        let frame = self.frames.get(frame_idx)?;
        if let Some(target) = frame.upvars.get(name) {
            return match target {
                UpvarTarget::Global(g) => match index {
                    Some(k) => self.global_arrays.get(g).and_then(|a| a.get(k)).cloned(),
                    None => self.globals.get(g).cloned(),
                },
                UpvarTarget::Frame {
                    frame_idx: target_idx,
                    name: target_name,
                } => self.get_in_frame(*target_idx, target_name, index),
            };
        }
        match index {
            Some(k) => frame.local_arrays.get(name).and_then(|a| a.get(k)).cloned(),
            None => frame.locals.get(name).cloned(),
        }
    }

    fn set_in_frame(
        &mut self,
        frame_idx: usize,
        name: &str,
        index: Option<&str>,
        value: String,
    ) -> Result<(), ScriptError> {
        let upvar = self
            .frames
            .get(frame_idx)
            .and_then(|f| f.upvars.get(name).cloned());
        if let Some(target) = upvar {
            match target {
                UpvarTarget::Global(g) => {
                    let max_bytes = self.limits.max_var_bytes;
                    match index {
                        Some(k) => {
                            let is_new_arr = !self.global_arrays.contains_key(&g);
                            let arr_name_cost = if is_new_arr { g.len() } else { 0 };
                            let old_entry = self
                                .global_arrays
                                .get(&g)
                                .and_then(|arr| arr.get(k))
                                .map(String::len);
                            let delta_add = arr_name_cost
                                .saturating_add(if old_entry.is_some() { 0 } else { k.len() })
                                .saturating_add(value.len());
                            let next_total = self
                                .var_bytes
                                .saturating_sub(old_entry.unwrap_or(0))
                                .saturating_add(delta_add);
                            if next_total > max_bytes {
                                return Err(ScriptError::LimitExceeded(
                                    "tcl variable memory exceeded max_var_bytes",
                                ));
                            }
                            self.var_bytes = next_total;
                            self.global_arrays
                                .entry(g)
                                .or_default()
                                .insert(k.to_owned(), value);
                        }
                        None => {
                            let old_len = self.globals.get(&g).map(String::len);
                            let delta_add = if old_len.is_some() { 0 } else { g.len() }
                                .saturating_add(value.len());
                            let next_total = self
                                .var_bytes
                                .saturating_sub(old_len.unwrap_or(0))
                                .saturating_add(delta_add);
                            if next_total > max_bytes {
                                return Err(ScriptError::LimitExceeded(
                                    "tcl variable memory exceeded max_var_bytes",
                                ));
                            }
                            self.var_bytes = next_total;
                            self.globals.insert(g, value);
                        }
                    }
                    return Ok(());
                }
                UpvarTarget::Frame {
                    frame_idx: target_idx,
                    name: target_name,
                } => return self.set_in_frame(target_idx, &target_name, index, value),
            }
        }
        let max_bytes = self.limits.max_var_bytes;
        if let Some(frame) = self.frames.get(frame_idx) {
            let (delta_add, delta_sub) = match index {
                Some(k) => {
                    let is_new_arr = !frame.local_arrays.contains_key(name);
                    let arr_name_cost = if is_new_arr { name.len() } else { 0 };
                    let old_entry = frame
                        .local_arrays
                        .get(name)
                        .and_then(|a| a.get(k))
                        .map(String::len);
                    (
                        arr_name_cost
                            .saturating_add(if old_entry.is_some() { 0 } else { k.len() })
                            .saturating_add(value.len()),
                        old_entry.unwrap_or(0),
                    )
                }
                None => {
                    let old_len = frame.locals.get(name).map(String::len);
                    (
                        if old_len.is_some() { 0 } else { name.len() }.saturating_add(value.len()),
                        old_len.unwrap_or(0),
                    )
                }
            };
            let next_total = self
                .var_bytes
                .saturating_sub(delta_sub)
                .saturating_add(delta_add);
            if next_total > max_bytes {
                return Err(ScriptError::LimitExceeded(
                    "tcl variable memory exceeded max_var_bytes",
                ));
            }
            self.var_bytes = next_total;
        }
        if let Some(frame) = self.frames.get_mut(frame_idx) {
            match index {
                Some(k) => {
                    frame
                        .local_arrays
                        .entry(name.to_owned())
                        .or_default()
                        .insert(k.to_owned(), value);
                }
                None => {
                    frame.locals.insert(name.to_owned(), value);
                }
            }
        }
        Ok(())
    }

    fn unset_var(&mut self, name: &str, index: Option<&str>) -> bool {
        let (is_global, norm) = normalize_var_name(name);
        if !is_global && let Some(idx) = self.frames.len().checked_sub(1) {
            return self.unset_in_frame(idx, norm, index);
        }
        match index {
            Some(k) => {
                if let Some(old) = self.global_arrays.get_mut(norm).and_then(|a| a.remove(k)) {
                    self.var_bytes = self
                        .var_bytes
                        .saturating_sub(k.len().saturating_add(old.len()));
                    true
                } else {
                    false
                }
            }
            None => {
                let removed_scalar = self.globals.remove(norm).map(|v| {
                    self.var_bytes = self
                        .var_bytes
                        .saturating_sub(norm.len().saturating_add(v.len()));
                });
                let removed_arr = self.global_arrays.remove(norm).map(|arr| {
                    self.var_bytes = self
                        .var_bytes
                        .saturating_sub(norm.len().saturating_add(array_byte_size(&arr)));
                });
                removed_scalar.is_some() || removed_arr.is_some()
            }
        }
    }

    fn unset_in_frame(&mut self, frame_idx: usize, name: &str, index: Option<&str>) -> bool {
        let upvar = self
            .frames
            .get(frame_idx)
            .and_then(|f| f.upvars.get(name).cloned());
        if let Some(target) = upvar {
            return match target {
                UpvarTarget::Global(g) => match index {
                    Some(k) => {
                        if let Some(old) = self.global_arrays.get_mut(&g).and_then(|a| a.remove(k))
                        {
                            self.var_bytes = self
                                .var_bytes
                                .saturating_sub(k.len().saturating_add(old.len()));
                            true
                        } else {
                            false
                        }
                    }
                    None => {
                        let removed_scalar = self.globals.remove(&g).map(|v| {
                            self.var_bytes = self
                                .var_bytes
                                .saturating_sub(g.len().saturating_add(v.len()));
                        });
                        let removed_arr = self.global_arrays.remove(&g).map(|arr| {
                            self.var_bytes = self
                                .var_bytes
                                .saturating_sub(g.len().saturating_add(array_byte_size(&arr)));
                        });
                        removed_scalar.is_some() || removed_arr.is_some()
                    }
                },
                UpvarTarget::Frame {
                    frame_idx: ti,
                    name: tn,
                } => self.unset_in_frame(ti, &tn, index),
            };
        }
        let Some(frame) = self.frames.get_mut(frame_idx) else {
            return false;
        };
        match index {
            Some(k) => {
                if let Some(old) = frame.local_arrays.get_mut(name).and_then(|a| a.remove(k)) {
                    self.var_bytes = self
                        .var_bytes
                        .saturating_sub(k.len().saturating_add(old.len()));
                    true
                } else {
                    false
                }
            }
            None => {
                let removed_scalar = frame.locals.remove(name).map(|v| {
                    self.var_bytes = self
                        .var_bytes
                        .saturating_sub(name.len().saturating_add(v.len()));
                });
                let removed_arr = frame.local_arrays.remove(name).map(|arr| {
                    self.var_bytes = self
                        .var_bytes
                        .saturating_sub(name.len().saturating_add(array_byte_size(&arr)));
                });
                removed_scalar.is_some() || removed_arr.is_some()
            }
        }
    }

    fn unset_array(&mut self, name: &str) {
        let (is_global, norm) = normalize_var_name(name);
        if !is_global
            && let Some(frame) = self.frames.last_mut()
            && let Some(arr) = frame.local_arrays.remove(norm)
        {
            self.var_bytes = self
                .var_bytes
                .saturating_sub(norm.len().saturating_add(array_byte_size(&arr)));
        }
        if let Some(arr) = self.global_arrays.remove(norm) {
            self.var_bytes = self
                .var_bytes
                .saturating_sub(norm.len().saturating_add(array_byte_size(&arr)));
        }
    }

    fn get_array_map(&self, name: &str, vfs: &dyn ScriptVfs) -> Option<BTreeMap<String, String>> {
        let (is_global, norm) = normalize_var_name(name);
        if norm == "env" {
            let mut merged = self.global_arrays.get("env").cloned().unwrap_or_default();
            if let Some(pdk) = vfs.env_var("PDK_ROOT") {
                merged.entry("PDK_ROOT".into()).or_insert(pdk);
            }
            return (!merged.is_empty()).then_some(merged);
        }
        if !is_global
            && let Some(frame) = self.frames.last()
            && let Some(m) = frame.local_arrays.get(norm)
        {
            return Some(m.clone());
        }
        self.global_arrays.get(norm).cloned()
    }

    fn resolve_frame_level(&self, spec: &str) -> Result<Option<usize>, ScriptError> {
        if let Some(abs) = spec.strip_prefix('#') {
            let n = abs
                .parse::<usize>()
                .map_err(|_| ScriptError::Eval(format!("bad level \"{spec}\"")))?;
            if n == 0 {
                return Ok(None);
            }
            let idx = n - 1;
            if idx >= self.frames.len() {
                return Err(ScriptError::Eval(format!("bad level \"{spec}\"")));
            }
            return Ok(Some(idx));
        }
        let rel = spec
            .parse::<usize>()
            .map_err(|_| ScriptError::Eval(format!("bad level \"{spec}\"")))?;
        if rel > self.frames.len() {
            return Err(ScriptError::Eval(format!("bad level \"{spec}\"")));
        }
        let target = self.frames.len() - rel;
        Ok(target.checked_sub(1))
    }

    pub(super) fn exists_var(&self, spec: &str, vfs: &dyn ScriptVfs) -> bool {
        let (name, idx) = split_var_spec(spec);
        self.get_var(name, idx, vfs).is_some()
            || (idx.is_none() && self.get_array_map(name, vfs).is_some())
    }

    pub(super) fn frame_depth(&self) -> usize {
        self.frames.len()
    }
}

impl ExprEvaluator for TclInterp {
    fn eval_inline(
        &mut self,
        input: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        self.eval_tcleval(input, vfs, host)
    }
}

#[derive(Clone, Copy)]
enum SwitchMode {
    Exact,
    Glob,
    Regexp,
}

fn switch_matches(mode: SwitchMode, pat: &str, target: &str) -> Result<bool, ScriptError> {
    match mode {
        SwitchMode::Exact => Ok(pat == target),
        SwitchMode::Glob => Ok(glob_match(pat, target)),
        SwitchMode::Regexp => {
            let re = regex_lite::RegexBuilder::new(pat)
                .size_limit(1 << 20)
                .build()
                .map_err(|e| ScriptError::Eval(format!("invalid switch regexp `{pat}`: {e}")))?;
            Ok(re.is_match(target))
        }
    }
}

pub(super) fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '\\' && pi + 1 < p.len() && p[pi + 1] == t[ti] {
            pi += 2;
            ti += 1;
        } else if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            pi += 1;
            star_t = ti;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub(super) fn normalize_var_name(name: &str) -> (bool, &str) {
    if let Some(rest) = name.strip_prefix("::") {
        (true, rest)
    } else {
        (false, name)
    }
}

pub(super) fn split_var_spec(spec: &str) -> (&str, Option<&str>) {
    if let Some(open) = spec.find('(')
        && let Some(inner) = spec.get(open + 1..).and_then(|s| s.strip_suffix(')'))
    {
        return (&spec[..open], Some(inner));
    }
    (spec, None)
}

fn is_level_spec(s: &str) -> bool {
    s.starts_with('#') || s.bytes().all(|b| b.is_ascii_digit())
}

/// Return `true` when `input` contains a `tcleval(...)` inline Tcl span.
#[must_use]
pub fn contains_tcleval(input: &str) -> bool {
    find_next_tcleval_start(input, 0).is_some()
}

fn find_next_tcleval_start(input: &str, from: usize) -> Option<usize> {
    let mut cursor = from;
    while let Some(rel) = input.get(cursor..)?.find("tcleval(") {
        let abs = cursor + rel;
        let preceded_by_ident = abs > 0
            && input
                .get(..abs)
                .and_then(|prefix| prefix.chars().next_back())
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if !preceded_by_ident {
            return Some(abs);
        }
        cursor = abs + "tcleval(".len();
    }
    None
}

fn array_byte_size(arr: &BTreeMap<String, String>) -> usize {
    arr.iter().fold(0usize, |acc, (k, v)| {
        acc.saturating_add(k.len()).saturating_add(v.len())
    })
}

fn frame_byte_size(frame: &Frame) -> usize {
    let locals = array_byte_size(&frame.locals);
    let arrays = frame.local_arrays.iter().fold(0usize, |acc, (k, v)| {
        acc.saturating_add(k.len())
            .saturating_add(array_byte_size(v))
    });
    locals.saturating_add(arrays)
}

fn find_matching_tcleval_paren(rest: &str) -> Result<usize, ScriptError> {
    let mut paren_depth = 1usize;
    let mut brace_depth = 0usize;
    let mut escape = false;

    for (idx, ch) in rest.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if ch == '\\' {
            escape = true;
            continue;
        }
        if brace_depth > 0 {
            match ch {
                '{' => brace_depth += 1,
                '}' => brace_depth -= 1,
                _ => {}
            }
            continue;
        }
        match ch {
            '{' => brace_depth += 1,
            '(' => paren_depth += 1,
            ')' => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    return Ok(idx);
                }
            }
            _ => {}
        }
    }

    Err(ScriptError::Syntax {
        line: 1,
        message: "unclosed tcleval(...)".into(),
    })
}

fn parse_inline_var_ref(
    rest: &str,
    limits: &ScriptLimits,
) -> Result<Option<(VarRef, usize)>, ScriptError> {
    let after = &rest[1..];
    if let Some(braced) = after.strip_prefix('{') {
        let Some(end) = braced.find('}') else {
            return Err(ScriptError::Eval(
                "unclosed '${...}' variable reference".into(),
            ));
        };
        return Ok(Some((
            VarRef {
                name: braced[..end].to_owned(),
                index: None,
            },
            1 + 1 + end + 1,
        )));
    }
    let mut len = 0usize;
    while len < after.len() {
        let slice = &after[len..];
        if slice.starts_with("::") {
            len += 2;
        } else if slice
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            len += 1;
        } else {
            break;
        }
    }
    if len == 0 {
        return Ok(None);
    }
    let name = after[..len].to_owned();
    let mut consumed = 1 + len;
    let index = if after.get(len..).is_some_and(|s| s.starts_with('(')) {
        let idx_rest = &after[len + 1..];
        let mut depth = 1usize;
        let mut close = None;
        for (i, ch) in idx_rest.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                _ => {}
            }
            if depth > limits.max_nesting_depth {
                return Err(ScriptError::LimitExceeded(
                    "array index nesting exceeds max_nesting_depth",
                ));
            }
        }
        let Some(end) = close else {
            return Err(ScriptError::Eval("unclosed array index '('".into()));
        };
        consumed += 1 + end + 1;
        Some(vec![WordPart::Literal(idx_rest[..end].to_owned())])
    } else {
        None
    };
    Ok(Some((VarRef { name, index }, consumed)))
}

fn extract_bracketed_cmd(rest: &str) -> Result<Option<(String, usize)>, ScriptError> {
    let mut depth = 0usize;
    let mut in_brace = 0usize;
    let mut in_quote = false;
    let mut escape = false;

    for (idx, ch) in rest.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        match ch {
            '\\' => escape = true,
            '"' if in_brace == 0 => in_quote = !in_quote,
            '{' if !in_quote => in_brace += 1,
            '}' if !in_quote && in_brace > 0 => in_brace -= 1,
            '[' if in_brace == 0 => depth += 1,
            ']' if in_brace == 0 => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Ok(Some((rest[1..idx].to_owned(), idx + 1)));
                }
            }
            _ => {}
        }
    }
    Err(ScriptError::Eval(
        "unclosed '[' command substitution".into(),
    ))
}

fn format_expr_braced_operand(val: &str) -> String {
    let mut out = String::with_capacity(val.len() + 2);
    out.push('{');
    for ch in val.chars() {
        if matches!(ch, '\\' | '{' | '}') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('}');
    out
}
