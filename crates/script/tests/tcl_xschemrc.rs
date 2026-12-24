// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_script::tcl::xschemrc` through the public API.

#![cfg(feature = "compat-xschem")]

use ferroschem_script::host::{ExprEvaluator, MemoryVfs, NoopHost, ScriptHost};
use ferroschem_script::project::ProjectConfig;
use ferroschem_script::tcl::eval::TclInterp;
use ferroschem_script::tcl::xschemrc::{load_xschemrc, migrate_xschemrc_to_toml};
use ferroschem_script::{ScriptError, ScriptLimits};
use std::collections::BTreeMap;

#[derive(Default)]
struct MockHost {
    settings: BTreeMap<String, String>,
    inst_props: BTreeMap<(String, String), String>,
    sym_props: BTreeMap<(String, String), String>,
    translations: BTreeMap<(String, String), String>,
    raw: BTreeMap<String, String>,
}

impl ScriptHost for MockHost {
    fn get_setting(&self, key: &str) -> Option<String> {
        self.settings.get(key).cloned()
    }
    fn set_setting(&mut self, key: &str, value: &str) -> Result<(), ScriptError> {
        self.settings.insert(key.to_owned(), value.to_owned());
        Ok(())
    }
    fn get_instance_prop(&self, inst: &str, prop: &str) -> Option<String> {
        self.inst_props
            .get(&(inst.to_owned(), prop.to_owned()))
            .cloned()
    }
    fn get_symbol_prop(&self, sym: &str, prop: &str) -> Option<String> {
        self.sym_props
            .get(&(sym.to_owned(), prop.to_owned()))
            .cloned()
    }
    fn translate_attr(&self, inst: &str, attr: &str) -> Option<String> {
        self.translations
            .get(&(inst.to_owned(), attr.to_owned()))
            .cloned()
    }
    fn raw_value(&self, signal: &str, _idx: i64) -> Option<String> {
        self.raw.get(signal).cloned()
    }
}

#[test]
fn loads_sky130_style_xschemrc_and_migrates_to_ferroschem_toml() {
    let mut vfs = MemoryVfs::new("/work");
    vfs.env
        .insert("XSCHEM_USER_LIBRARY_PATH".into(), "/user/extra".into());
    let rc = r#"
set XSCHEM_LIBRARY_PATH {}
append XSCHEM_LIBRARY_PATH :${XSCHEM_SHAREDIR}/xschem_library/devices
append XSCHEM_LIBRARY_PATH :[file dirname [file normalize [info script]]]
append XSCHEM_LIBRARY_PATH :$USER_CONF_DIR/xschem_library
array unset dircolor
set dircolor(sky130_fd_pr$) blue
set SKYWATER_MODELS ${PDK_ROOT}/${PDK}/libs.tech/ngspice
set XSCHEM_START_WINDOW ${PDK_ROOT}/${PDK}/libs.tech/xschem/sky130_tests/top.sch
set bus_replacement_char {<>}
if { [info exists ::env(XSCHEM_USER_LIBRARY_PATH)] } {
    append XSCHEM_LIBRARY_PATH :$env(XSCHEM_USER_LIBRARY_PATH)
}
proc sky130_display_fet_params {instname} {
  set txt {}
  set schpath [xschem get sim_sch_path]
  set symbol [xschem getprop instance $instname cell::name]
  set model [xschem translate $instname @model]
  set type [xschem getprop symbol $symbol type]
  if {[regexp {[pn]mos} $type]} {
    set devpath [string tolower @m.${schpath}x$instname.msky130_fd_pr__$model]
    append txt "gm = [to_eng [xschem raw value $devpath\[gm\] -1]]"
  }
  return $txt
}
"#;
    let rc_path = "/pdks/sky130A/libs.tech/xschem/xschemrc";
    vfs.insert_file(rc_path, rc);

    let mut interp = TclInterp::default();
    let mut host = MockHost::default();
    host.settings.insert("sim_sch_path".into(), "".into());
    host.inst_props
        .insert(("M1".into(), "cell::name".into()), "nfet.sym".into());
    host.sym_props
        .insert(("nfet.sym".into(), "type".into()), "nmos".into());
    host.translations
        .insert(("M1".into(), "@model".into()), "nfet_01v8".into());
    host.raw.insert(
        "@m.xm1.msky130_fd_pr__nfet_01v8[gm]".into(),
        "0.00125".into(),
    );

    let Ok(cfg) = load_xschemrc(&mut interp, rc_path, &vfs, &mut host) else {
        assert!(load_xschemrc(&mut interp, rc_path, &vfs, &mut host).is_ok());
        return;
    };

    assert_eq!(cfg.pdk.name.as_deref(), Some("sky130A"));
    assert_eq!(cfg.pdk.root.as_deref(), Some("/pdks"));
    assert_eq!(
        cfg.pdk.vars.get("SKYWATER_MODELS").map(String::as_str),
        Some("/pdks/sky130A/libs.tech/ngspice")
    );
    assert_eq!(
        cfg.libraries
            .dir_colors
            .get("sky130_fd_pr$")
            .map(String::as_str),
        Some("blue")
    );
    assert!(
        cfg.libraries
            .search_paths
            .contains(&"/pdks/sky130A/libs.tech/xschem".to_owned())
    );
    assert!(
        cfg.libraries
            .search_paths
            .contains(&"/user/extra".to_owned())
    );
    assert_eq!(cfg.netlist.bus_replacement_char.as_deref(), Some("<>"));

    let annotated = interp.eval("sky130_display_fet_params M1", &vfs, &mut host);
    assert_eq!(annotated, Ok("gm = 1.25m".into()));

    let toml_out = migrate_xschemrc_to_toml(rc_path, &vfs);
    assert!(toml_out.is_ok());
    if let Ok(toml_str) = toml_out {
        assert!(toml_str.contains("SKYWATER_MODELS"));
        assert!(ProjectConfig::from_toml(&toml_str).is_ok());
    }
}

#[test]
fn evaluates_tcleval_patterns_across_sky130_and_ihp_and_enforces_sandbox() {
    let vfs = MemoryVfs::new("/work");
    let mut host = NoopHost;
    let mut interp = TclInterp::new(ScriptLimits {
        max_eval_steps: 200,
        ..ScriptLimits::default()
    });
    interp.set_global("SKYWATER_MODELS", "/pdks/sky130A/libs.tech/ngspice");
    interp.set_global("IGNORE", "1");

    let lib_line = interp.eval_inline(
        "tcleval(\n.lib $::SKYWATER_MODELS/sky130.lib.spice tt\n)",
        &vfs,
        &mut host,
    );
    assert_eq!(
        lib_line,
        Ok("\n.lib /pdks/sky130A/libs.tech/ngspice/sky130.lib.spice tt\n".into())
    );

    let res_val = interp.eval_inline(
        "tcleval(R=[to_eng [ev { 0.125 * 10 / 2 / 1 }]])",
        &vfs,
        &mut host,
    );
    assert_eq!(res_val, Ok("R=0.625".into()));

    // A formula that only the simulator can calculate keeps the braces it needs there.
    let formula = interp.eval_inline("tcleval(a=[ev7 { 1.0u * 2.0u }])", &vfs, &mut host);
    assert_eq!(formula, Ok("a={ 1.0u * 2.0u }".into()));

    let cond = interp.eval_inline(
        "tcleval([if {$IGNORE == 1} {return {true}} else {return {false}}])",
        &vfs,
        &mut host,
    );
    assert_eq!(cond, Ok("true".into()));

    assert!(matches!(
        interp.eval("exec rm -rf /", &vfs, &mut host),
        Err(ScriptError::Eval(_))
    ));
    assert!(matches!(
        interp.eval("while {1} {}", &vfs, &mut host),
        Err(ScriptError::LimitExceeded(_))
    ));
}

#[test]
fn expands_embedded_and_multiple_tcleval_spans_without_mangling_bus_brackets() {
    let vfs = MemoryVfs::new("/work");
    let mut host = NoopHost;
    let mut interp = TclInterp::new(ScriptLimits {
        max_eval_steps: 25,
        ..ScriptLimits::default()
    });
    interp.set_global("PDK", "sky130A");

    let rendered = interp.eval_tcleval(
        "X1 BUS[3:0] R=tcleval([to_eng [ev {10 * 2}]]) pdk=tcleval($::PDK) R1[0]",
        &vfs,
        &mut host,
    );
    assert_eq!(rendered, Ok("X1 BUS[3:0] R=20 pdk=sky130A R1[0]".into()));

    // Verify top-level calls reset `steps` so evaluating many instances never
    // cumulatively hits `max_eval_steps`.
    for _ in 0..200 {
        let res = interp.eval_tcleval("tcleval([expr {1 + 2}])", &vfs, &mut host);
        assert_eq!(res, Ok("3".into()));
    }

    // Unclosed `tcleval(` returns a Syntax error cleanly.
    assert!(matches!(
        interp.eval_tcleval("tcleval([expr {1 + 2}]", &vfs, &mut host),
        Err(ScriptError::Syntax { .. })
    ));
}

#[test]
fn xschemrc_source_failure_includes_pdk_mismatch_hint() {
    let mut vfs = MemoryVfs::new("/work");
    vfs.env.insert("PDK_ROOT".into(), "/pdks".into());
    vfs.env.insert("PDK".into(), "sky130A".into());
    let rc_path = "/pdks/gf180mcuD/libs.tech/xschem/xschemrc";
    vfs.insert_file(
        rc_path,
        "source $env(PDK_ROOT)/$env(PDK)/libs.tech/xschem/xschem-menu\n",
    );

    let mut interp = TclInterp::default();
    let mut host = NoopHost;
    let res = load_xschemrc(&mut interp, rc_path, &vfs, &mut host);
    assert!(res.is_err(), "broken source in xschemrc must still fail");
    if let Err(err) = res {
        let msg = err.to_string();
        assert!(msg.contains("env PDK='sky130A'"), "got: {msg}");
        assert!(msg.contains("PDK=gf180mcuD"), "got: {msg}");
    }
}

#[test]
fn start_up_file_that_sources_itself_stops_with_an_error() {
    let mut vfs = MemoryVfs::new("/work");
    let rc_path = "/work/xschemrc";
    vfs.insert_file(rc_path, "source [info script]\n");

    let mut interp = TclInterp::default();
    let mut host = NoopHost;
    let res = load_xschemrc(&mut interp, rc_path, &vfs, &mut host);
    assert!(
        matches!(res, Err(ScriptError::LimitExceeded(_))),
        "got: {res:?}"
    );
}

/// `C:` was taken for a folder of its own, and `file normalize` put the working folder before it.
#[cfg(windows)]
#[test]
fn a_drive_letter_is_part_of_its_folder() -> Result<(), ferroschem_script::ScriptError> {
    let mut vfs = MemoryVfs::new("C:/work");
    let rc_path = "D:\\pdks\\sky130A\\xschemrc";
    vfs.insert_file(
        rc_path,
        "set XSCHEM_LIBRARY_PATH {}\nappend XSCHEM_LIBRARY_PATH :[file dirname [file normalize [info script]]]\nappend XSCHEM_LIBRARY_PATH :E:/mine\n",
    );
    let cfg = load_xschemrc(
        &mut TclInterp::default(),
        rc_path,
        &vfs,
        &mut MockHost::default(),
    )?;
    assert_eq!(cfg.libraries.search_paths, ["D:/pdks/sky130A", "E:/mine"]);
    Ok(())
}
