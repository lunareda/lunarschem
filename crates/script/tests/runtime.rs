// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_script::runtime` through the public API.

use ferroschem_core::{
    EvalContext, InlineEvaluator, Instance, Point, Properties, Rotation, Symbol,
};
use ferroschem_script::ScriptError;
#[cfg(feature = "compat-xschem")]
use ferroschem_script::ScriptLimits;
use ferroschem_script::host::{MemoryVfs, NoopHost};
use ferroschem_script::runtime::{RuntimeEvaluator, ScriptRuntime};
use std::collections::BTreeMap;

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
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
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
            Ok(".lib /pdks/sky130A/libs.tech/ngspice/sky130.lib.spice tt nmos nfet_01v8".into())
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
    impl ferroschem_script::TclFallbackHost for MockFallback {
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
    let mut interp = ferroschem_script::tcl::TclInterp::new(limits);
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

    assert!(!ferroschem_script::tcl::contains_tcleval("my_tcleval(x)"));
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

    let tier_tcl = include_str!("fixtures/xschem-generators/tier.tcl");
    let vdd_sym =
        rt.eval_generator_script("tier.tcl", tier_tcl, &["VDD".into()], &vfs, &mut host)?;
    assert!(vdd_sym.contains("type=label"));
    assert!(vdd_sym.contains("L 4 -20 -40 20 -40 {}"));
    assert!(!vdd_sym.contains("tier node=VDD"));

    let vss_sym =
        rt.eval_generator_script("tier.tcl", tier_tcl, &["VSS".into()], &vfs, &mut host)?;
    assert!(vss_sym.contains("P 4 7 0 0 0 20 -10 20 0 40 10 20 0 20 0 0 {fill=true}"));

    let res_tcl = include_str!("fixtures/xschem-generators/res.tcl");
    let res_100 = rt.eval_generator_script("res.tcl", res_tcl, &["100".into()], &vfs, &mut host)?;
    assert!(res_100.contains("type=resistor"));

    let res_short =
        rt.eval_generator_script("res.tcl", res_tcl, &["0.1".into()], &vfs, &mut host)?;
    assert!(res_short.contains("type=show_label"));
    Ok(())
}
