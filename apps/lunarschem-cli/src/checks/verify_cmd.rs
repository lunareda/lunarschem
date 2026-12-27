// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli drc`: physical verification from the command line.
//!
//! Exit codes, for scripts: 0 clean, 1 error or a run that did not finish, 2 violations.

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use lunarlayout_verify::VerifyError;
use lunarschem_engine::{EngineError, Session, base64};
use serde_json::{Map, Value, json};

use crate::assets::{infer_render_format, load_project_files, write_file_with_dirs};
use crate::flags::{Flags, with_flag_names};

const COMMON: &[&str] = &["cell", "pdk", "pdk-root"];

pub(crate) fn run_drc(args: &[String]) -> ExitCode {
    finish(drc(args))
}

/// `Ok(true)` means nothing was found.
pub(crate) fn finish(result: Result<bool, String>) -> ExitCode {
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(2),
        Err(e) => {
            eprintln!("error: {}", with_flag_names(&e));
            ExitCode::FAILURE
        }
    }
}

/// What went wrong in a check. A large layout can need more than the time it gets by default.
pub(crate) fn failure(error: &EngineError) -> String {
    match error {
        EngineError::Verify(VerifyError::Timeout { tool, seconds }) => format!(
            "{tool} reached the time limit of {seconds} s and was stopped, so there is no result. \
             Raise the limit with --timeout <secs>"
        ),
        EngineError::Verify(VerifyError::WhichPdk(names)) => format!(
            "which PDK? more than one suits the layout; pass --pdk with one of: {}",
            names.join(", ")
        ),
        EngineError::Sim(e) => crate::simulate::sim::failure(e),
        other => other.to_string(),
    }
}

/// The parameters all verification commands share.
pub(crate) fn common(flags: &Flags) -> Result<Map<String, Value>, String> {
    let mut params = Map::new();
    flags.copy_text(COMMON, &mut params);
    if let Some(seconds) = flags.number("timeout")? {
        params.insert("timeout_s".to_owned(), Value::from(seconds));
    }
    Ok(params)
}

/// Every `--deck-option name=value`, for a KLayout deck.
pub(crate) fn copy_deck_options(
    flags: &Flags,
    params: &mut Map<String, Value>,
) -> Result<(), String> {
    let mut deck_options = Map::new();
    for option in flags.all("deck-option") {
        let (name, value) = option
            .split_once('=')
            .ok_or("`--deck-option` needs name=value")?;
        deck_options.insert(name.to_owned(), Value::from(value));
    }
    if !deck_options.is_empty() {
        params.insert("deck_options".to_owned(), Value::Object(deck_options));
    }
    Ok(())
}

/// A session with the settings of the workspace that `file` is in: its PDK and its tool paths.
pub(crate) fn new_session(file: &str) -> Result<Session, String> {
    let mut session = Session::new();
    let folder = Path::new(file)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    load_project_files(&mut session, folder, None, None, false)?;
    session.set_tool_host(Some(Arc::new(lunarschem_engine::native_tool_host())));
    Ok(session)
}

pub(crate) fn write_log(session: &Session, flags: &Flags) -> Result<(), String> {
    match (flags.one("log"), session.verify_log()) {
        (Some(file), Some(log)) => write_file_with_dirs(Path::new(file), log.as_bytes()),
        _ => Ok(()),
    }
}

pub(crate) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

pub(crate) fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key).and_then(Value::as_array).into_iter().flatten()
}

pub(crate) fn print_json(v: &Value) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(v).map_err(|e| e.to_string())?
    );
    Ok(())
}

pub(crate) fn print_problems(report: &Value) {
    for p in list(report, "problems").filter_map(Value::as_str) {
        eprintln!("  {}", with_flag_names(p));
    }
    for w in list(report, "layout_warnings")
        .chain(list(report, "notes"))
        .filter_map(Value::as_str)
    {
        eprintln!("note: {w}");
    }
}

fn drc(args: &[String]) -> Result<bool, String> {
    let flags = Flags::parse(
        args,
        &[
            "cell",
            "pdk",
            "pdk-root",
            "timeout",
            "tool",
            "deck",
            "deck-option",
            "max-markers",
            "render",
            "log",
        ],
        &["json"],
    )?;
    let [file] = flags.positional.as_slice() else {
        return Err("pass one layout file (.gds or .mag)".to_owned());
    };
    let is_mag = Path::new(file)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mag"));
    let command = match flags.one("tool") {
        Some("magic") => "verify.drc.magic",
        Some("klayout") => "verify.drc.klayout",
        Some(other) => return Err(format!("unknown tool `{other}` (use klayout or magic)")),
        None if is_mag => "verify.drc.magic",
        None => "verify.drc.klayout",
    };
    let mut params = common(&flags)?;
    params.insert("layout".to_owned(), Value::from(file.as_str()));
    flags.copy_text(&["deck"], &mut params);
    if let Some(n) = flags.one("max-markers") {
        let n: u32 = n
            .parse()
            .map_err(|_| "`--max-markers` needs a whole number")?;
        params.insert("max_markers".to_owned(), Value::from(n));
    }
    copy_deck_options(&flags, &mut params)?;

    let mut session = new_session(file)?;
    let report = session
        .execute(command, &Value::Object(params))
        .map_err(|e| failure(&e))?;
    write_log(&session, &flags)?;
    if let Some(out) = flags.one("render") {
        let out = Path::new(out);
        let picture = session
            .execute(
                "layout.render",
                &json!({ "format": infer_render_format(out), "markers": true }),
            )
            .map_err(|e| e.to_string())?;
        let bytes = match picture.get("svg").and_then(Value::as_str) {
            Some(svg) => svg.as_bytes().to_vec(),
            None => base64::decode(text(&picture, "png_base64"))?,
        };
        write_file_with_dirs(out, &bytes)?;
    }
    let status = text(&report, "status").to_owned();
    if flags.has("json") {
        print_json(&report)?;
    } else {
        let found = report
            .get("violations")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let checked = report
            .get("rules_checked")
            .and_then(Value::as_u64)
            .map_or(String::new(), |n| format!(", {n} rules checked"));
        println!(
            "DRC {}: cell {}, {found} violations{checked}",
            match status.as_str() {
                "clean" => "clean",
                "violations" => "found violations",
                _ => "DID NOT FINISH",
            },
            text(&report, "cell"),
        );
        for rule in list(&report, "rules") {
            println!(
                "  {:>6}  {}  {}",
                rule.get("count").unwrap_or(&Value::Null),
                text(rule, "rule"),
                text(rule, "description")
            );
        }
        print_problems(&report);
    }
    match status.as_str() {
        "clean" => Ok(true),
        "violations" => Ok(false),
        _ => Err("the check did not finish, so the layout may have violations not listed".into()),
    }
}
