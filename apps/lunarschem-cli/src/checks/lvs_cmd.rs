// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli lvs`: does the layout hold the circuit of the schematic?
//!
//! Exit codes as for `drc`: 0 match, 2 mismatch, 1 error or a comparison that did not finish.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use lunarschem_engine::Session;
use serde_json::{Map, Value};

use crate::assets::{
    autoload_hierarchy_for_netlist, open_session_from_file_with_project, write_file_with_dirs,
};
use crate::flags::Flags;
use crate::verify_cmd::{
    common, copy_deck_options, failure, finish, list, new_session, print_json, print_problems,
    text, write_log,
};

pub(crate) fn run_lvs(args: &[String]) -> ExitCode {
    finish(lvs(args))
}

/// Open the schematic, or name the SPICE file in `params`, whichever the user gave.
pub(crate) fn open_schematic(
    flags: &Flags,
    file: &str,
    params: &mut Map<String, Value>,
) -> Result<Session, String> {
    let path = Path::new(file);
    let is_schematic = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["sch", "lsch", "fsch"]
            .iter()
            .any(|k| e.eq_ignore_ascii_case(k))
    });
    if !is_schematic {
        params.insert("schematic_netlist".to_owned(), Value::from(file));
        return new_session(file);
    }
    let lib_dirs: Vec<PathBuf> = flags.all("lib").iter().map(PathBuf::from).collect();
    let (mut session, search_dirs, mut loaded) = open_session_from_file_with_project(
        path,
        &lib_dirs,
        &[],
        flags.one("rcfile").map(Path::new),
        None,
        false,
    )?;
    // The symbols are those of the design's own PDK, so another one here would mix two technologies.
    if let Some(pdk) = flags.one("pdk") {
        let named = session.project_config().pdk.name.clone();
        let own = named.or_else(|| std::env::var("PDK").ok());
        if let Some(own) = own.filter(|own| !same_pdk(own, pdk)) {
            return Err(format!(
                "--pdk {pdk} differs from the schematic's PDK {own}, which the workspace, its xschemrc or the PDK variable names"
            ));
        }
    }
    autoload_hierarchy_for_netlist(&mut session, &search_dirs, &mut loaded)?;
    session.set_tool_host(Some(Arc::new(lunarschem_engine::native_tool_host())));
    Ok(session)
}

fn lvs(args: &[String]) -> Result<bool, String> {
    let flags = Flags::parse(
        args,
        &[
            "cell",
            "schematic-cell",
            "include",
            "black-box",
            "pdk",
            "pdk-root",
            "lib",
            "rcfile",
            "timeout",
            "tool",
            "deck-option",
            "max-differences",
            "layout-netlist",
            "log",
        ],
        &["no-connection-check", "json"],
    )?;
    let [layout, schematic] = flags.positional.as_slice() else {
        return Err("pass a layout (.gds or .mag) and a schematic (.sch or .spice)".to_owned());
    };
    let mut params = common(&flags)?;
    params.insert("layout".to_owned(), Value::from(layout.as_str()));
    flags.copy_text(&["schematic-cell", "tool"], &mut params);
    let check = !flags.has("no-connection-check");
    params.insert("check_connections".to_owned(), Value::Bool(check));
    copy_deck_options(&flags, &mut params)?;
    for (flag, key) in [("include", "includes"), ("black-box", "black_boxes")] {
        params.insert(key.to_owned(), Value::from(flags.all(flag).to_vec()));
    }
    if let Some(n) = flags.one("max-differences") {
        let n: u32 = n
            .parse()
            .map_err(|_| "`--max-differences` needs a whole number")?;
        params.insert("max_differences".to_owned(), Value::from(n));
    }
    let mut session = open_schematic(&flags, schematic, &mut params)?;
    let report = session
        .execute("verify.lvs.run", &Value::Object(params))
        .map_err(|e| failure(&e))?;
    write_log(&session, &flags)?;
    if let Some(out) = flags.one("layout-netlist") {
        let netlist = session.layout_netlist().unwrap_or_default();
        write_file_with_dirs(Path::new(out), netlist.as_bytes())?;
    }
    let status = text(&report, "status").to_owned();
    if flags.has("json") {
        print_json(&report)?;
    } else {
        print_report(&report, &status);
    }
    match status.as_str() {
        "match" => Ok(true),
        "mismatch" => Ok(false),
        _ => Err("the comparison is not complete, so the circuits may differ".to_owned()),
    }
}

fn print_report(report: &Value, status: &str) {
    let count = |what: &str, side: &str| {
        report
            .pointer(&format!("/{what}/{side}"))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    println!(
        "LVS {}: layout {} ({} devices, {} nets), schematic {} ({} devices, {} nets)",
        match status {
            "match" => "match",
            "mismatch" => "MISMATCH",
            _ => "NOT COMPLETE",
        },
        text(report, "layout_cell"),
        count("devices", "layout"),
        count("nets", "layout"),
        text(report, "schematic_cell"),
        count("devices", "schematic"),
        count("nets", "schematic"),
    );
    if status != "match" && !text(report, "result").is_empty() {
        println!("  {}", text(report, "result"));
    }
    let side = |d: &Value, key: &str| match text(d, key) {
        "" => "(none)".to_owned(),
        name => name.to_owned(),
    };
    for d in list(report, "differences") {
        let detail = text(d, "detail");
        println!(
            "  {:<8} in {}: layout {}, schematic {}{}{}",
            text(d, "kind"),
            text(d, "cell"),
            side(d, "layout"),
            side(d, "schematic"),
            match text(d, "instance") {
                "" => String::new(),
                i => format!(" = instance {i}"),
            },
            if detail.is_empty() {
                String::new()
            } else {
                format!(" ({detail})")
            },
        );
    }
    let listed = list(report, "differences").count() as u64;
    let total = report
        .get("difference_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if total > listed {
        println!("  ... and {} more", total - listed);
    }
    print_problems(report);
}

/// Whether two names are of one PDK: the same, or a family such as `sky130` and a variant of it, `sky130A`.
fn same_pdk(a: &str, b: &str) -> bool {
    let variant_of = |whole: &str, family: &str| {
        let rest = whole.strip_prefix(family);
        rest.is_some_and(|r| r.len() == 1 && r.chars().all(|c| c.is_ascii_uppercase()))
    };
    a == b || variant_of(a, b) || variant_of(b, a)
}

#[cfg(test)]
mod tests {
    use super::same_pdk;

    #[test]
    fn a_family_and_its_variant_are_one_pdk_and_two_variants_are_not() {
        assert!(same_pdk("sky130", "sky130A") && same_pdk("gf180mcuD", "gf180mcu"));
        assert!(!same_pdk("sky130A", "sky130B") && !same_pdk("sky130A", "ihp-sg13g2"));
    }
}
