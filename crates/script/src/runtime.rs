// SPDX-License-Identifier: GPL-3.0-or-later
//! High-level [`ScriptRuntime`] and [`RuntimeEvaluator`] bridging [`ProjectConfig`],
//! [`ScriptVfs`], [`ScriptHost`], and `ferroschem_core::InlineEvaluator`.

use std::collections::BTreeMap;
use std::sync::Arc;

#[cfg(feature = "compat-xschem")]
use ferroschem_core::Properties;
#[cfg(any(feature = "compat-xschem", feature = "lua"))]
use ferroschem_core::parse_template_props;
use ferroschem_core::{EvalContext, InlineEvaluator};

use crate::host::{ScriptHost, ScriptVfs};
use crate::project::ProjectConfig;
use crate::{ScriptError, ScriptLimits};

/// Stateful per-session scripting runtime owning canonical [`ProjectConfig`] and
/// enabled language engines (`compat-xschem` Tcl and pure-Rust `lua`).
#[derive(Debug, Clone, Default)]
pub struct ScriptRuntime {
    pub config: ProjectConfig,
    pub limits: ScriptLimits,
    pub loaded_sources: Vec<String>,
    /// Folders searched, in order, for a file that an included cell names
    /// without a full path: the library folders, then the sheet's folder.
    pub include_dirs: Vec<std::path::PathBuf>,
    #[cfg(feature = "compat-xschem")]
    pub tcl: crate::tcl::TclInterp,
}

impl ScriptRuntime {
    /// Construct a fresh, empty [`ScriptRuntime`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clear all loaded configuration, source history, and interpreter globals/procs.
    pub fn reset(&mut self) {
        self.config = ProjectConfig::default();
        self.limits = ScriptLimits::default();
        self.loaded_sources.clear();
        #[cfg(feature = "compat-xschem")]
        {
            self.tcl = crate::tcl::TclInterp::new(self.limits);
        }
    }

    /// Set or clear the active SPICE simulator override (`ngspice`, `xyce`, `vacask`)
    /// used by built-in `sim_is_*` predicates.
    pub fn set_spice_simulator(&mut self, simulator: Option<&str>) {
        #[cfg(feature = "compat-xschem")]
        self.tcl.set_spice_simulator(simulator);
        #[cfg(not(feature = "compat-xschem"))]
        let _ = simulator;
    }

    /// Return the currently configured explicit SPICE simulator override, if any.
    #[must_use]
    pub fn spice_simulator(&self) -> Option<String> {
        #[cfg(feature = "compat-xschem")]
        {
            self.tcl
                .get_global("ferroschem_spice_simulator")
                .map(str::to_owned)
        }
        #[cfg(not(feature = "compat-xschem"))]
        {
            None
        }
    }

    /// Synchronize PDK environment variables into `config.pdk.vars` and active
    /// interpreter globals. When `overwrite` is `false`, existing values win.
    pub fn sync_pdk_vars(&mut self, vars: &BTreeMap<String, String>, overwrite: bool) {
        for (k, v) in vars {
            if v.trim().is_empty() {
                continue;
            }
            if overwrite || !self.config.pdk.vars.contains_key(k) {
                self.config.pdk.vars.insert(k.clone(), v.clone());
            }
        }
        #[cfg(feature = "compat-xschem")]
        for (k, v) in &self.config.pdk.vars {
            if overwrite || self.tcl.get_global(k).is_none() {
                self.tcl.set_global(k, v.clone());
            }
        }
    }

    /// Parse `ferroschem.toml` text and layer it on top of the current [`ProjectConfig`].
    pub fn apply_toml(
        &mut self,
        toml_text: &str,
        source_label: Option<&str>,
    ) -> Result<(), ScriptError> {
        let overlay = ProjectConfig::from_toml(toml_text)?;
        self.config.merge_overlay(overlay);
        let vars = self.config.pdk.vars.clone();
        self.sync_pdk_vars(&vars, true);
        if let Some(label) = source_label
            && !label.is_empty()
            && !self.loaded_sources.iter().any(|s| s == label)
        {
            self.loaded_sources.push(label.to_owned());
        }
        Ok(())
    }

    /// Load a legacy `xschemrc` script via `vfs` and merge its extracted settings
    /// into [`ProjectConfig`].
    #[cfg(feature = "compat-xschem")]
    pub fn load_xschemrc(
        &mut self,
        rc_path: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<(), ScriptError> {
        let extracted = crate::tcl::load_xschemrc(&mut self.tcl, rc_path, vfs, host)?;
        self.config.merge_overlay(extracted);
        let vars = self.config.pdk.vars.clone();
        self.sync_pdk_vars(&vars, false);
        if !rc_path.is_empty() && !self.loaded_sources.iter().any(|s| s == rc_path) {
            self.loaded_sources.push(rc_path.to_owned());
        }
        Ok(())
    }

    /// Borrow a temporary [`InlineEvaluator`] bound to `vfs` and `host`.
    #[must_use]
    pub fn evaluator<'a>(
        &'a mut self,
        vfs: &'a dyn ScriptVfs,
        host: &'a mut dyn ScriptHost,
    ) -> RuntimeEvaluator<'a> {
        RuntimeEvaluator {
            runtime: self,
            vfs,
            host,
            includes: BTreeMap::new(),
        }
    }

    /// Execute a sandboxed Lua macro script against `host` using `config.pdk.vars` and `limits`.
    #[cfg(feature = "lua")]
    pub fn eval_lua_macro(
        &self,
        code: &str,
        host: &mut dyn ScriptHost,
    ) -> Result<crate::lua::LuaEvalOutput, ScriptError> {
        crate::lua::eval_lua_macro(code, &self.config.pdk.vars, &self.limits, host)
    }

    /// Evaluate a Tcl generator script (e.g. `res.tcl`, `tier.tcl`) in a fresh sandboxed
    /// interpreter seeded with `argv`, `argc`, and `argv0`, returning captured `stdout`.
    #[cfg(feature = "compat-xschem")]
    pub fn eval_generator_script(
        &self,
        script_name: &str,
        script_source: &str,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
    ) -> Result<String, ScriptError> {
        crate::tcl::TclInterp::eval_generator_script(
            self.limits,
            script_name,
            script_source,
            args,
            vfs,
            host,
        )
    }

    /// Evaluate a Tcl generator script in pure Rust first, optionally falling back to
    /// an external [`crate::TclFallbackHost`] when `config.scripts.allow_tcl_fallback` is true.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn eval_generator_script_with_fallback(
        &self,
        script_name: &str,
        script_source: &str,
        args: &[String],
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
        fallback: Option<&dyn crate::TclFallbackHost>,
    ) -> Result<String, ScriptError> {
        #[cfg(feature = "compat-xschem")]
        let pure_res = crate::tcl::TclInterp::eval_generator_script(
            self.limits,
            script_name,
            script_source,
            args,
            vfs,
            host,
        );
        #[cfg(not(feature = "compat-xschem"))]
        let pure_res: Result<String, ScriptError> = {
            let _ = (vfs, host);
            Err(ScriptError::Eval("compat-xschem feature disabled".into()))
        };

        match pure_res {
            Ok(out) => Ok(out),
            Err(ScriptError::Eval(_)) if self.config.scripts.allow_tcl_fallback => {
                if let Some(fb) = fallback {
                    let wrapped = format!(
                        "set argv0 {{{}}}\nset argc {}\nset argv [list {}]\n{}",
                        script_name.replace(['{', '}'], ""),
                        args.len(),
                        args.iter()
                            .map(|a| format!("{{{}}}", a.replace(['{', '}'], "")))
                            .collect::<Vec<_>>()
                            .join(" "),
                        script_source
                    );
                    fb.eval_tcl(&wrapped)
                } else {
                    pure_res
                }
            }
            Err(err) => Err(err),
        }
    }

    /// Evaluate a Tcl script in pure Rust first, optionally falling back to an
    /// external [`crate::TclFallbackHost`] ONLY when `config.scripts.allow_tcl_fallback`
    /// is explicitly enabled and pure-Rust evaluation fails with [`ScriptError::Eval`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn eval_tcl_with_fallback(
        &mut self,
        script: &str,
        vfs: &dyn ScriptVfs,
        host: &mut dyn ScriptHost,
        fallback: Option<&dyn crate::TclFallbackHost>,
    ) -> Result<String, ScriptError> {
        #[cfg(feature = "compat-xschem")]
        let pure_res = self.tcl.eval(script, vfs, host);
        #[cfg(not(feature = "compat-xschem"))]
        let pure_res: Result<String, ScriptError> = {
            let _ = (vfs, host);
            Err(ScriptError::Eval("compat-xschem feature disabled".into()))
        };

        match pure_res {
            Ok(out) => Ok(out),
            Err(ScriptError::Eval(_)) if self.config.scripts.allow_tcl_fallback => {
                if let Some(fb) = fallback {
                    fb.eval_tcl(script)
                } else {
                    pure_res
                }
            }
            Err(err) => Err(err),
        }
    }
}

/// Borrowed adapter implementing [`ferroschem_core::InlineEvaluator`] over [`ScriptRuntime`].
pub struct RuntimeEvaluator<'a> {
    runtime: &'a mut ScriptRuntime,
    vfs: &'a dyn ScriptVfs,
    host: &'a mut dyn ScriptHost,
    /// Every instance of a cell asks for the same file again.
    includes: BTreeMap<String, Option<Arc<str>>>,
}

/// Largest included SPICE file read to find the order of its pins.
const MAX_INCLUDE_BYTES: usize = 64 * 1024 * 1024;
/// Most included files kept at once.
const MAX_INCLUDES: usize = 256;

impl RuntimeEvaluator<'_> {
    /// Read an included file as xschem finds it: a relative name in the library
    /// folders and then the sheet's folder (`./` names in the sheet's folder
    /// first), and only then from the working folder.
    fn find_include(&self, path: &str) -> Option<String> {
        let read = |p: &str| self.vfs.read_to_string(p, MAX_INCLUDE_BYTES).ok();
        if std::path::Path::new(path).is_absolute() {
            return read(path);
        }
        let mut dirs: Vec<&std::path::PathBuf> = self.runtime.include_dirs.iter().collect();
        if path.starts_with("./") {
            dirs.reverse();
        }
        let name = path.trim_start_matches("./");
        dirs.iter()
            .find_map(|dir| read(&dir.join(name).to_string_lossy()))
            .or_else(|| read(path))
    }
}

impl InlineEvaluator for RuntimeEvaluator<'_> {
    fn needs_eval(&self, input: &str) -> bool {
        #[cfg(feature = "compat-xschem")]
        if crate::tcl::contains_tcleval(input) {
            return true;
        }
        #[cfg(feature = "lua")]
        if crate::lua::contains_lua_eval(input) {
            return true;
        }
        let _ = input;
        false
    }

    fn read_include(&mut self, path: &str) -> Option<Arc<str>> {
        if let Some(known) = self.includes.get(path) {
            return known.clone();
        }
        let text = self.find_include(path).map(Arc::from);
        if self.includes.len() < MAX_INCLUDES {
            self.includes.insert(path.to_owned(), text.clone());
        }
        text
    }

    fn eval_inline(&mut self, input: &str, ctx: &EvalContext<'_>) -> Result<String, String> {
        #[cfg_attr(
            not(any(feature = "compat-xschem", feature = "lua")),
            allow(unused_mut)
        )]
        let mut current = input.to_owned();

        #[cfg(feature = "compat-xschem")]
        if crate::tcl::contains_tcleval(&current) {
            let template_props = ctx
                .symbol
                .and_then(|s| s.props.get("template"))
                .map(parse_template_props)
                .unwrap_or_default();
            let mut ctx_host = ContextScriptHost {
                ctx,
                template_props,
                outer: self.host,
            };
            current = self
                .runtime
                .tcl
                .eval_tcleval(&current, self.vfs, &mut ctx_host)
                .map_err(|e| e.to_string())?;
        }

        #[cfg(feature = "lua")]
        if crate::lua::contains_lua_eval(&current) {
            let lua_ctx = build_lua_inline_context(ctx, &self.runtime.config.pdk.vars);
            current = crate::lua::expand_lua_spans(&current, &lua_ctx, &self.runtime.limits)
                .map_err(|e| e.to_string())?;
        }

        let _ = (ctx, &self.runtime, self.vfs, &self.host);
        Ok(current)
    }
}

#[cfg(feature = "lua")]
fn build_lua_inline_context<'a>(
    ctx: &'a EvalContext<'a>,
    pdk_vars: &'a BTreeMap<String, String>,
) -> crate::lua::LuaInlineContext<'a> {
    let mut props = BTreeMap::new();
    if let Some(sym) = ctx.symbol {
        if let Some(tpl) = sym.props.get("template") {
            for (k, v) in parse_template_props(tpl).iter() {
                props.insert(k.to_owned(), v.to_owned());
            }
        }
        for (k, v) in sym.props.iter() {
            props.insert(k.to_owned(), v.to_owned());
        }
    }
    if let Some(inst) = ctx.instance {
        for (k, v) in inst.props.iter() {
            props.insert(k.to_owned(), v.to_owned());
        }
    }
    let symbol_name = ctx.instance.map(|i| i.symbol.as_str());
    crate::lua::LuaInlineContext {
        props,
        pdk_vars,
        schematic_name: ctx.schematic_name,
        symbol_name,
        hier_path: ctx.hier_path,
    }
}

#[cfg(feature = "compat-xschem")]
struct ContextScriptHost<'a, 'b> {
    ctx: &'a EvalContext<'a>,
    template_props: Properties,
    outer: &'b mut dyn ScriptHost,
}

#[cfg(feature = "compat-xschem")]
impl ContextScriptHost<'_, '_> {
    fn matches_instance(&self, inst_name: &str) -> bool {
        let Some(inst) = self.ctx.instance else {
            return false;
        };
        if inst_name.is_empty() {
            return true;
        }
        inst.instance_name() == Some(inst_name)
    }

    fn matches_symbol(&self, sym_name: &str) -> bool {
        let Some(sym) = self.ctx.symbol else {
            return false;
        };
        if sym_name.is_empty() {
            return true;
        }
        if let Some(inst) = self.ctx.instance {
            let clean = inst.symbol.trim();
            let base = clean.rsplit(['/', '\\']).next().unwrap_or(clean);
            if clean == sym_name || base == sym_name {
                return true;
            }
        }
        let _ = sym;
        false
    }
}

#[cfg(feature = "compat-xschem")]
impl ScriptHost for ContextScriptHost<'_, '_> {
    fn get_setting(&self, key: &str) -> Option<String> {
        if let Some(val) = self.outer.get_setting(key) {
            return Some(val);
        }
        if matches!(key, "schname" | "current_name")
            && let Some(name) = self.ctx.schematic_name
        {
            return Some(name.to_owned());
        }
        if key == "sim_sch_path" {
            return Some(self.ctx.hier_path.to_owned());
        }
        None
    }

    fn set_setting(&mut self, key: &str, value: &str) -> Result<(), ScriptError> {
        self.outer.set_setting(key, value)
    }

    fn get_instance_prop(&self, inst_name: &str, prop: &str) -> Option<String> {
        if self.matches_instance(inst_name)
            && let Some(inst) = self.ctx.instance
        {
            if prop == "cell::name" {
                return Some(inst.symbol.clone());
            }
            if let Some(v) = inst.props.get(prop) {
                return Some(v.to_owned());
            }
            if let Some(v) = self.template_props.get(prop) {
                return Some(v.to_owned());
            }
            if let Some(sym) = self.ctx.symbol
                && let Some(v) = sym.props.get(prop)
            {
                return Some(v.to_owned());
            }
        }
        self.outer.get_instance_prop(inst_name, prop)
    }

    fn get_symbol_prop(&self, sym_name: &str, prop: &str) -> Option<String> {
        if self.matches_symbol(sym_name)
            && let Some(sym) = self.ctx.symbol
            && let Some(v) = sym.props.get(prop)
        {
            return Some(v.to_owned());
        }
        self.outer.get_symbol_prop(sym_name, prop)
    }

    fn translate_attr(&self, inst_name: &str, attr: &str) -> Option<String> {
        if self.matches_instance(inst_name)
            && let Some(inst) = self.ctx.instance
        {
            let key = attr.strip_prefix('@').unwrap_or(attr);
            match key {
                "symref" => return Some(inst.symbol.clone()),
                "symname_ext" => {
                    let base = inst
                        .symbol
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(&inst.symbol);
                    return Some(base.to_owned());
                }
                "symname" => {
                    let base = inst
                        .symbol
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(&inst.symbol);
                    let stem = base
                        .strip_suffix(".sym")
                        .or_else(|| base.strip_suffix(".fsym"))
                        .unwrap_or(base);
                    return Some(stem.to_owned());
                }
                "schname" => {
                    if let Some(s) = self.ctx.schematic_name {
                        let base = s.rsplit(['/', '\\']).next().unwrap_or(s);
                        let stem = base
                            .strip_suffix(".sch")
                            .or_else(|| base.strip_suffix(".fsch"))
                            .unwrap_or(base);
                        return Some(stem.to_owned());
                    }
                }
                "path" => return Some(self.ctx.hier_path.to_owned()),
                _ => {
                    if let Some(v) = inst.props.get(key) {
                        return Some(v.to_owned());
                    }
                    if let Some(v) = self.template_props.get(key) {
                        return Some(v.to_owned());
                    }
                    if let Some(sym) = self.ctx.symbol
                        && let Some(v) = sym.props.get(key)
                    {
                        return Some(v.to_owned());
                    }
                }
            }
        }
        self.outer.translate_attr(inst_name, attr)
    }

    fn raw_value(&self, signal: &str, idx: i64) -> Option<String> {
        self.outer.raw_value(signal, idx)
    }

    fn selected_instances(&self) -> Vec<String> {
        self.outer.selected_instances()
    }
}

#[cfg(test)]
mod tests {
    use ferroschem_core::{Instance, Point, Properties, Rotation, Symbol};

    use super::*;
    use crate::host::{MemoryVfs, NoopHost};

    #[test]
    fn runtime_evaluates_inline_with_instance_and_symbol_context() {
        let mut rt = ScriptRuntime::new();
        let mut vars = BTreeMap::new();
        vars.insert(
            "SKYWATER_MODELS".into(),
            "/pdks/sky130A/libs.tech/ngspice".into(),
        );
        rt.sync_pdk_vars(&vars, false);

        let mut sym = Symbol::default();
        sym.props.set("type", "nmos");
        sym.props.set("model", "nfet_01v8");
        sym.props.set("template", "name=M1 W=1 L=0.15");

        let mut inst = Instance {
            symbol: "sky130_fd_pr/nfet_01v8.sym".into(),
            pos: Point::new(0.0, 0.0),
            rot: Rotation::Deg0,
            flip: false,
            props: Properties::default(),
            raw_text: None,
            embedded_symbol: None,
        };
        inst.props.set("name", "M1");
        inst.props.set("model", "nfet_01v8");

        let vfs = MemoryVfs::new("/work");
        let mut host = NoopHost;
        let mut eval = rt.evaluator(&vfs, &mut host);

        let ctx = EvalContext {
            instance: Some(&inst),
            symbol: Some(&sym),
            schematic_name: Some("top.sch"),
            hier_path: "x1.",
        };

        #[cfg(feature = "compat-xschem")]
        {
            assert!(eval.needs_eval("tcleval(.lib $::SKYWATER_MODELS/sky130.lib.spice tt)"));
            assert!(!eval.needs_eval("R1 in out 1k"));
            let out = eval.eval_inline(
                "tcleval(.lib $::SKYWATER_MODELS/sky130.lib.spice tt [xschem getprop symbol nfet_01v8.sym type] [xschem translate M1 @model])",
                &ctx,
            );
            assert_eq!(
                out,
                Ok(
                    ".lib /pdks/sky130A/libs.tech/ngspice/sky130.lib.spice tt nmos nfet_01v8"
                        .into()
                )
            );
        }

        #[cfg(all(not(feature = "compat-xschem"), not(feature = "lua")))]
        {
            assert!(!eval.needs_eval("tcleval(1+1)"));
            assert!(!eval.needs_eval("lua(1+1)"));
            assert_eq!(eval.eval_inline("plain", &ctx), Ok("plain".into()));
        }

        #[cfg(feature = "lua")]
        {
            assert!(eval.needs_eval("W=lua(W * 2)"));
            assert!(!eval.needs_eval("plain"));
            let lua_out = eval.eval_inline(
                "W=lua(to_eng(W * 1e-6)) L=lua(to_eng(L * 1e-6)) lib=lua(pdk.SKYWATER_MODELS)",
                &ctx,
            );
            assert_eq!(
                lua_out,
                Ok("W=1u L=150n lib=/pdks/sky130A/libs.tech/ngspice".into())
            );
        }
    }

    #[test]
    fn included_files_are_found_in_the_library_before_the_sheets_folder() {
        let mut vfs = MemoryVfs::new("/work");
        vfs.insert_file("/lib/cell.spice", "library");
        vfs.insert_file("/sheet/cell.spice", "sheet");
        vfs.insert_file("cell.spice", "working folder");
        let mut rt = ScriptRuntime::new();
        rt.include_dirs = vec!["/lib".into(), "/sheet".into()];
        let mut host = NoopHost;
        let mut eval = rt.evaluator(&vfs, &mut host);
        let read = |eval: &mut RuntimeEvaluator<'_>, path: &str| {
            eval.read_include(path).map(|t| t.to_string())
        };
        assert_eq!(read(&mut eval, "cell.spice").as_deref(), Some("library"));
        assert_eq!(read(&mut eval, "./cell.spice").as_deref(), Some("sheet"));
        assert_eq!(
            read(&mut eval, "/sheet/cell.spice").as_deref(),
            Some("sheet")
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn tcl_fallback_is_opt_in_and_never_bypasses_step_limits() {
        struct MockFallback;
        impl crate::TclFallbackHost for MockFallback {
            fn eval_tcl(&self, script: &str) -> Result<String, ScriptError> {
                Ok(format!("fallback:{script}"))
            }
        }

        let mut rt = ScriptRuntime::new();
        let vfs = MemoryVfs::new("/work");
        let mut host = NoopHost;
        let fb = MockFallback;

        // Default: `allow_tcl_fallback == false` -> never calls fallback.
        let denied = rt.eval_tcl_with_fallback("package require Tk", &vfs, &mut host, Some(&fb));
        assert!(matches!(denied, Err(ScriptError::Eval(_))));

        // Opt-in: `allow_tcl_fallback == true` -> calls fallback on Eval error...
        rt.config.scripts.allow_tcl_fallback = true;
        let allowed = rt.eval_tcl_with_fallback("package require Tk", &vfs, &mut host, Some(&fb));
        assert_eq!(allowed, Ok("fallback:package require Tk".into()));

        // ...but NEVER bypasses safety/step limits!
        #[cfg(feature = "compat-xschem")]
        {
            let limited = rt.eval_tcl_with_fallback("while {1} {}", &vfs, &mut host, Some(&fb));
            assert!(matches!(limited, Err(ScriptError::LimitExceeded(_))));
        }
    }

    #[cfg(feature = "compat-xschem")]
    #[test]
    fn tcl_enforces_step_limit_with_nested_expr_and_var_bytes_and_tcleval_edges() {
        let limits = ScriptLimits {
            max_eval_steps: 500,
            max_var_bytes: 4096,
            ..Default::default()
        };
        let mut interp = crate::tcl::TclInterp::new(limits);
        let vfs = MemoryVfs::new("/work");
        let mut host = NoopHost;

        let loop_res = interp.eval("while {[expr 1]} {}", &vfs, &mut host);
        assert!(matches!(loop_res, Err(ScriptError::LimitExceeded(_))));

        let oom_res = interp.eval(
            "set a x; for {set i 0} {$i < 25} {incr i} { append a $a }",
            &vfs,
            &mut host,
        );
        assert!(matches!(oom_res, Err(ScriptError::LimitExceeded(_))));

        assert!(!crate::tcl::contains_tcleval("my_tcleval(x)"));
        assert_eq!(
            interp.eval_tcleval("my_tcleval(x)", &vfs, &mut host),
            Ok("my_tcleval(x)".into())
        );
        assert_eq!(
            interp.eval_tcleval("tcleval(tcleval([expr {1 + 2}]))", &vfs, &mut host),
            Ok("3".into())
        );
    }

    #[cfg(feature = "compat-xschem")]
    #[test]
    fn sim_is_predicates_default_to_ngspice_and_honor_overrides() {
        let mut rt = ScriptRuntime::new();
        let vfs = MemoryVfs::new("/work");
        let mut host = NoopHost;

        assert_eq!(
            rt.tcl.eval("sim_is_ngspice", &vfs, &mut host),
            Ok("1".into())
        );
        assert_eq!(rt.tcl.eval("sim_is_xyce", &vfs, &mut host), Ok("0".into()));
        assert_eq!(rt.tcl.eval("sim_is_Xyce", &vfs, &mut host), Ok("0".into()));
        assert_eq!(
            rt.tcl.eval("sim_is_vacask", &vfs, &mut host),
            Ok("0".into())
        );

        rt.set_spice_simulator(Some("xyce"));
        assert_eq!(
            rt.tcl.eval("sim_is_ngspice", &vfs, &mut host),
            Ok("0".into())
        );
        assert_eq!(rt.tcl.eval("sim_is_xyce", &vfs, &mut host), Ok("1".into()));
        assert_eq!(rt.tcl.eval("sim_is_Xyce", &vfs, &mut host), Ok("1".into()));

        rt.set_spice_simulator(None);
        assert_eq!(
            rt.tcl.eval("sim_is_ngspice", &vfs, &mut host),
            Ok("1".into())
        );
    }

    #[cfg(feature = "compat-xschem")]
    #[test]
    fn generator_scripts_execute_tier_and_res_in_pure_rust_tcl() -> Result<(), ScriptError> {
        let rt = ScriptRuntime::new();
        let vfs = MemoryVfs::new("/work");
        let mut host = NoopHost;

        let tier_tcl = include_str!("../tests/fixtures/xschem-generators/tier.tcl");
        let vdd_sym =
            rt.eval_generator_script("tier.tcl", tier_tcl, &["VDD".into()], &vfs, &mut host)?;
        assert!(vdd_sym.contains("type=label"));
        assert!(vdd_sym.contains("L 4 -20 -40 20 -40 {}"));
        assert!(!vdd_sym.contains("tier node=VDD"));

        let vss_sym =
            rt.eval_generator_script("tier.tcl", tier_tcl, &["VSS".into()], &vfs, &mut host)?;
        assert!(vss_sym.contains("P 4 7 0 0 0 20 -10 20 0 40 10 20 0 20 0 0 {fill=true}"));

        let res_tcl = include_str!("../tests/fixtures/xschem-generators/res.tcl");
        let res_100 =
            rt.eval_generator_script("res.tcl", res_tcl, &["100".into()], &vfs, &mut host)?;
        assert!(res_100.contains("type=resistor"));

        let res_short =
            rt.eval_generator_script("res.tcl", res_tcl, &["0.1".into()], &vfs, &mut host)?;
        assert!(res_short.contains("type=show_label"));
        Ok(())
    }
}
