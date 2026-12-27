// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli hdl`: list, check and run a project's Verilog and VHDL, and make
//! schematic symbols from its modules.
//!
//! The project folder is the current one unless `--project` names another; its
//! `lunarschem.toml` gives the `[digital]` settings, and flags add to or replace them.
//! `--schematic` compiles a schematic's netlist with the sources, so blocks placed from
//! modules run as they are wired.
//! Exit codes, for scripts: 0 clean, 1 error, 2 problems in the design or a stopped run.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lunarschem_engine::Session;
use lunarschem_hdl::{TIME_LIMIT, native::native_backends};
use serde_json::{Map, Value, json};

use crate::assets::write_file_with_dirs;
use crate::checks::verify_cmd::{finish, list, print_json, text};
use crate::flags::Flags;

const SOURCE_FLAGS: &[&str] = &[
    "project",
    "source",
    "include",
    "data",
    "define",
    "schematic",
];
const RUN_FLAGS: &[&str] = &[
    "simulator",
    "top",
    "standard",
    "vhdl-standard",
    "dump",
    "dump-out",
    "end",
    "timeout",
    "max-dump-bytes",
    "log",
];

pub(crate) fn run_hdl(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("sources") => finish(sources(args.get(1..).unwrap_or(&[])).map(|()| true)),
        Some("lint") => finish(lint_or_sim(args.get(1..).unwrap_or(&[]), false)),
        Some("sim") => finish(lint_or_sim(args.get(1..).unwrap_or(&[]), true)),
        Some("test") => finish(tests(args.get(1..).unwrap_or(&[]))),
        Some("layout") => finish(layout(args.get(1..).unwrap_or(&[]))),
        Some("format") => finish(format_files(args.get(1..).unwrap_or(&[]))),
        Some("symbol") => finish(make_file(args.get(1..).unwrap_or(&[]), "lsym").map(|()| true)),
        Some("draw") => finish(make_file(args.get(1..).unwrap_or(&[]), "lsch").map(|()| true)),
        _ => finish(Err(
            "use `hdl sources`, `hdl lint`, `hdl sim`, `hdl test`, `hdl layout`, `hdl format`, `hdl draw` or `hdl symbol`; see `lunarschem-cli help`"
                .to_owned(),
        )),
    }
}

fn is_workspace(folder: &Path) -> bool {
    let settings = lunarschem_script::SHARED_FILE_NAMES;
    settings.iter().any(|name| folder.join(name).is_file())
}

/// The folder of the sources: that of `--project`, of `--workspace`, or the current one. When no
/// source is named there and it is no workspace, the nearest workspace above it.
fn project_folder(flags: &Flags) -> PathBuf {
    if let Some(dir) = flags.one("project") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = crate::workspace::globals::workspace_dir() {
        return dir.to_path_buf();
    }
    let here = PathBuf::from(".");
    let named = !flags.positional.is_empty() || !flags.all("source").is_empty();
    if named || flags.one("schematic").is_some() || is_workspace(&here) {
        return here;
    }
    crate::workspace::find_root().unwrap_or(here)
}

/// A session with the simulators attached and the project's `lunarschem.toml` loaded, and
/// the parameters that point at the project's sources.
fn open_project(flags: &Flags) -> Result<(Session, Map<String, Value>), String> {
    let folder = project_folder(flags);
    let dir = folder.to_string_lossy().into_owned();
    let dir = dir.as_str();
    let schematic = flags.one("schematic");
    let mut session = match schematic {
        // The schematic brings its symbols and its project's start-up files.
        Some(file) => crate::assets::open_session_from_file(Path::new(file), &[], &[])?.0,
        None => Session::new(),
    };
    session.set_tool_host(Some(std::sync::Arc::new(
        lunarschem_engine::native_tool_host(),
    )));
    session.set_hdl_backends(native_backends());
    if schematic.is_none() && is_workspace(&folder) {
        session.open_workspace(&folder).map_err(|e| e.to_string())?;
        // As for every other command: the workspace's own tool paths count.
        session.trust_workspace_tools(true);
    }
    let mut params = Map::new();
    params.insert("project_dir".to_owned(), Value::from(dir));
    if schematic.is_some() {
        params.insert("schematic".to_owned(), Value::Bool(true));
    }
    // Files named on the command line count as patterns, before any `--source`.
    let sources: Vec<&String> = flags.positional.iter().chain(flags.all("source")).collect();
    if !sources.is_empty() {
        params.insert("sources".to_owned(), json!(sources));
    }
    if !flags.all("include").is_empty() {
        params.insert("include_dirs".to_owned(), json!(flags.all("include")));
    }
    if !flags.all("data").is_empty() {
        params.insert("data".to_owned(), json!(flags.all("data")));
    }
    let mut defines = Map::new();
    for define in flags.all("define") {
        let (name, value) = define.split_once('=').unwrap_or((define.as_str(), "1"));
        defines.insert(name.to_owned(), Value::from(value));
    }
    if !defines.is_empty() {
        params.insert("defines".to_owned(), Value::Object(defines));
    }
    Ok((session, params))
}

/// Lay the named files out with Verible. With `--check` nothing is written, and a file that would change
/// is a problem.
fn format_files(args: &[String]) -> Result<bool, String> {
    let flags = Flags::parse(args, &[], &["check"])?;
    if flags.positional.is_empty() {
        return Err("name the files to format".to_owned());
    }
    let mut session = Session::new();
    let mut clean = true;
    for path in &flags.positional {
        let old = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let done = session
            .execute("hdl.format", &json!({ "path": path, "text": old }))
            .map_err(|e| e.to_string())?;
        if done["changed"] != true {
            continue;
        }
        if flags.has("check") {
            println!("{path}: not formatted");
            clean = false;
        } else {
            write_file_with_dirs(Path::new(path), text(&done, "text").as_bytes())?;
            println!("{path}: formatted");
        }
    }
    Ok(clean)
}

fn sources(args: &[String]) -> Result<(), String> {
    let flags = Flags::parse(args, SOURCE_FLAGS, &["json"])?;
    let (mut session, params) = open_project(&flags)?;
    let listed = session
        .execute("hdl.sources.list", &Value::Object(params))
        .map_err(|e| e.to_string())?;
    if flags.has("json") {
        return print_json(&listed);
    }
    for source in list(&listed, "sources") {
        let error = text(source, "error");
        if !error.is_empty() {
            println!("{}  (cannot read: {error})", text(source, "path"));
            continue;
        }
        let modules: Vec<String> = list(source, "modules")
            .map(|m| {
                let mark = if m["testbench"] == true {
                    " (testbench)"
                } else {
                    ""
                };
                format!("{}{mark}", text(m, "name"))
            })
            .collect();
        println!("{}: {}", text(source, "path"), modules.join(", "));
    }
    Ok(())
}

/// Run the testbenches named, or all of them. `Ok(true)` when every one passed.
fn tests(args: &[String]) -> Result<bool, String> {
    let with_value: Vec<&str> = SOURCE_FLAGS.iter().chain(RUN_FLAGS).copied().collect();
    let mut flags = Flags::parse(args, &with_value, &["trusted", "json"])?;
    let names = std::mem::take(&mut flags.positional);
    let (mut session, mut params) = open_project(&flags)?;
    run_params(&flags, &mut params)?;
    params.insert("tests".to_owned(), json!(names));
    let report = session
        .execute("hdl.test.run", &Value::Object(params))
        .map_err(|e| e.to_string())?;
    let ok = report["ok"] == true;
    if flags.has("json") {
        print_json(&report)?;
        return Ok(ok);
    }
    for result in list(&report, "results") {
        let word = if result["ok"] == true { "PASS" } else { "FAIL" };
        // A test that never started took no time.
        let took = result["duration_ms"].as_u64();
        let took = took.map_or_else(String::new, |ms| format!(" ({ms} ms)"));
        println!("{word} {}{took}", text(result, "name"));
        for case in list(result, "tests") {
            let word = if case["ok"] == true { "PASS" } else { "FAIL" };
            println!("  {word} {}", text(case, "name"));
        }
        print_diagnostics(result);
        print_stop(result);
        if let Some(error) = result["error"].as_str() {
            eprintln!("{error}");
        }
    }
    println!("{} passed, {} failed", report["passed"], report["failed"]);
    Ok(ok)
}

/// Make a layout with LibreLane. `Ok(true)` when it is clean and meets its clock.
fn layout(args: &[String]) -> Result<bool, String> {
    const TEXT: [&str; 5] = ["top", "pdk", "pdk-root", "cell-library", "clock-port"];
    const NUMBERS: [(&str, &str); 3] = [
        ("clock-period", "clock_period_ns"),
        ("utilization", "utilization"),
        ("timeout", "timeout_s"),
    ];
    let numbers = NUMBERS.map(|(flag, _)| flag);
    let with_value: Vec<&str> = SOURCE_FLAGS
        .iter()
        .chain(&TEXT)
        .chain(&numbers)
        .chain(&["out"])
        .copied()
        .collect();
    let flags = Flags::parse(
        args,
        &with_value,
        &["trusted", "container", "no-container", "json"],
    )?;
    let (mut session, mut params) = open_project(&flags)?;
    params.remove("schematic");
    flags.copy_text(&TEXT, &mut params);
    for (flag, param) in NUMBERS {
        if let Some(value) = flags.number(flag)? {
            params.insert(param.to_owned(), Value::from(value));
        }
    }
    if let Some(out) = flags.one("out") {
        params.insert("out_dir".to_owned(), Value::from(out));
    }
    if flags.has("trusted") {
        params.insert("trusted".to_owned(), Value::Bool(true));
    }
    if flags.has("container") && flags.has("no-container") {
        return Err("give `--container` or `--no-container`, not both".to_owned());
    }
    if flags.has("container") || flags.has("no-container") {
        params.insert("container".to_owned(), Value::Bool(flags.has("container")));
    }
    let report = session
        .execute("hdl.layout.run", &Value::Object(params))
        .map_err(|e| e.to_string())?;
    let ok = report["ok"] == true;
    if flags.has("json") {
        print_json(&report)?;
        return Ok(ok);
    }
    print_diagnostics(&report);
    print_stop(&report);
    for problem in list(&report, "problems") {
        eprintln!("{}", problem.as_str().unwrap_or_default());
    }
    for check in list(&report, "checks") {
        let count = check["count"].as_u64();
        let count = count.map_or_else(|| "not run".to_owned(), |n| n.to_string());
        println!("{}: {count}", text(check, "name"));
    }
    for (what, key, unit) in [
        ("cells", "cells", ""),
        ("cell area", "cell_area_um2", " um2"),
        ("setup slack", "setup_slack_ns", " ns"),
        ("hold slack", "hold_slack_ns", " ns"),
        ("fastest clock", "max_clock_mhz", " MHz"),
    ] {
        if let Some(value) = report[key].as_f64() {
            let digits = if key == "cells" { 0 } else { 3 };
            println!("{what}: {value:.digits$}{unit}");
        }
    }
    let gds = text(&report["files"], "gds");
    if gds.is_empty() {
        println!("no layout was made");
    } else {
        println!("wrote {}/{gds}", text(&report, "out_dir"));
    }
    Ok(ok)
}

/// Write a symbol made from a module's ports, beside the sources unless `--out` says
/// where. An existing file is kept unless `--force` is given.
/// Make the `lsym` symbol of a module, or draw its `lsch` schematic, and write the file.
fn make_file(args: &[String], kind: &str) -> Result<(), String> {
    let with_value: Vec<&str> = SOURCE_FLAGS
        .iter()
        .chain(&["module", "out"])
        .copied()
        .collect();
    let flags = Flags::parse(args, &with_value, &["force", "json"])?;
    let command = match (kind, flags.one("module")) {
        ("lsch", _) => "hdl.schematic.make",
        (_, Some(_)) => "hdl.symbol.generate",
        (_, None) => return Err("`hdl symbol` needs `--module <name>`".to_owned()),
    };
    let (mut session, mut params) = open_project(&flags)?;
    params.remove("schematic");
    if let Some(module) = flags.one("module") {
        params.insert("module".to_owned(), Value::from(module));
    }
    params.insert("register".to_owned(), Value::Bool(false));
    let made = session
        .execute(command, &Value::Object(params))
        .map_err(|e| e.to_string())?;
    let out = flags.one("out").map_or_else(
        || project_folder(&flags).join(text(&made, "file_name")),
        PathBuf::from,
    );
    if out.exists() && !flags.has("force") {
        return Err(format!(
            "{} exists; pass --force to replace it",
            out.display()
        ));
    }
    write_file_with_dirs(&out, text(&made, kind).as_bytes())?;
    if flags.has("json") {
        let mut summary = made.clone();
        if let Some(map) = summary.as_object_mut() {
            map.remove(kind);
            map.insert("written".to_owned(), json!(out.to_string_lossy()));
        }
        return print_json(&summary);
    }
    let size = match made["parts"].as_u64() {
        Some(parts) => format!("{parts} parts"),
        None => format!("{} pins", list(&made, "pins").count()),
    };
    let module = text(&made, "module");
    println!("wrote {} for {module} ({size})", out.display());
    for part in list(&made, "only_shown").filter_map(Value::as_str) {
        println!("note: {part} is only shown, so the schematic does not work like the module");
    }
    Ok(())
}

fn print_diagnostics(result: &Value) {
    for d in list(result, "diagnostics") {
        let place = match (d["file"].as_str(), d["line"].as_u64()) {
            (Some(file), Some(line)) => format!("{file}:{line}: "),
            (Some(file), None) => format!("{file}: "),
            _ => String::new(),
        };
        eprintln!("{place}{}: {}", text(d, "severity"), text(d, "message"));
    }
}

/// Why a run was stopped early, if it was.
fn print_stop(result: &Value) {
    match result["stop"].as_str() {
        Some(stop) if stop.starts_with(TIME_LIMIT) => {
            eprintln!("{stop}. Raise the limit with --timeout <secs>");
        }
        Some(stop) => eprintln!("{stop}"),
        None => {}
    }
}

/// Why code was not run, for the command line. A file that was not named is a surprise there.
fn refusal(error: &str, flags: &Flags) -> String {
    let Some((what, _)) = error.split_once("; LunarSchem runs this only when") else {
        return error.to_owned();
    };
    let named: Vec<&String> = flags.positional.iter().chain(flags.all("source")).collect();
    let file = what.split(" line ").next().unwrap_or("");
    let file = file.rsplit(": ").next().unwrap_or(file);
    let beside = if named.is_empty() || named.iter().any(|name| name.as_str() == file) {
        ""
    } else {
        ". You did not name this file, but the code can include the files beside it, so they are checked too"
    };
    format!("{what}{beside}. If you trust the code, add --trusted")
}

/// The options of a run or check that `flags` give.
fn run_params(flags: &Flags, params: &mut Map<String, Value>) -> Result<(), String> {
    flags.copy_text(
        &["simulator", "top", "standard", "vhdl-standard", "dump"],
        params,
    );
    if let Some(seconds) = flags.number("timeout")? {
        params.insert("timeout_s".to_owned(), Value::from(seconds));
    }
    if let Some(seconds) = flags.number("end")? {
        params.insert("end_time".to_owned(), Value::from(seconds));
    }
    if let Some(bytes) = flags.one("max-dump-bytes") {
        let bytes: u64 = bytes
            .parse()
            .map_err(|_| "`--max-dump-bytes` needs a whole number")?;
        params.insert("max_dump_bytes".to_owned(), Value::from(bytes));
    }
    if flags.has("trusted") {
        params.insert("trusted".to_owned(), Value::Bool(true));
    }
    Ok(())
}

/// `Ok(true)` when the run or check finished with no errors.
fn lint_or_sim(args: &[String], run: bool) -> Result<bool, String> {
    let with_value: Vec<&str> = SOURCE_FLAGS.iter().chain(RUN_FLAGS).copied().collect();
    let flags = Flags::parse(args, &with_value, &["trusted", "json"])?;
    let (mut session, mut params) = open_project(&flags)?;
    run_params(&flags, &mut params)?;
    let dump_out = flags.one("dump-out").map(Path::new);
    if let Some(file) = dump_out {
        if !run {
            return Err("only `hdl sim` has a waveform for `--dump-out`".to_owned());
        }
        params.insert("keep_dump".to_owned(), Value::Bool(true));
        // The file's name says the format, unless `--dump` does.
        let ending = file.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !params.contains_key("dump") && ending.eq_ignore_ascii_case("vcd") {
            params.insert("dump".to_owned(), Value::from("vcd"));
        }
    }
    let command = if run { "hdl.sim.run" } else { "hdl.lint" };
    let result = session
        .execute(command, &Value::Object(params))
        .map_err(|e| refusal(&e.to_string(), &flags))?;
    let dump = session.take_hdl_dump().filter(|bytes| !bytes.is_empty());
    if let (Some(file), Some(bytes)) = (dump_out, &dump) {
        write_file_with_dirs(file, bytes)?;
    }
    if let (Some(file), Some(log)) = (flags.one("log"), session.hdl_log()) {
        write_file_with_dirs(Path::new(file), log.as_bytes())?;
    }
    let ok = result["ok"] == true;
    if flags.has("json") {
        print_json(&result)?;
        return Ok(ok);
    }
    print_diagnostics(&result);
    print_stop(&result);
    let what = if run { "run" } else { "check" };
    let verdict = if ok { "passed" } else { "failed" };
    println!(
        "{} {what} of {} {verdict} in {} ms ({} errors, {} warnings)",
        text(&result, "simulator"),
        result["top"].as_str().unwrap_or("the sources"),
        result["duration_ms"],
        result["errors"],
        result["warnings"],
    );
    if run && let Some(plots) = result["loaded"]["plots"].as_array() {
        let groups: usize = plots
            .iter()
            .filter_map(|p| p["digital"].as_array().map(Vec::len))
            .sum();
        let format = text(&result, "dump_format");
        match dump_out {
            Some(file) => println!("wrote waveform {} ({groups} scopes)", file.display()),
            None => println!(
                "waveform: {format} ({groups} scopes), not kept; --dump-out <file.{format}> keeps it"
            ),
        }
    }
    if let Some(why) = result["no_waveform"].as_str() {
        println!("no waveform: {why}");
    }
    Ok(ok)
}
