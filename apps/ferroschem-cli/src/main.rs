// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless CLI adapter over [`ferroschem_engine::Session`].
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ferroschem_engine::{Session, base64};
use serde_json::{Value, json};

const MAX_AUTOLOAD_FILES: usize = 256;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => {
            let mut session = Session::new();
            match session.execute("sch.wire.count", &Value::Null) {
                Ok(v) => {
                    println!("wires: {v}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("render") => match run_render(args.get(1..).unwrap_or(&[])) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        Some("netlist") => match run_netlist(args.get(1..).unwrap_or(&[])) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        Some("--help" | "-h" | "help") => {
            print_usage();
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown subcommand `{other}`");
            print_usage();
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    println!(
        "usage:\n  \
         ferroschem-cli render <input> -o <output> [--lib <dir>]... [--descend <inst>]... [--format svg|png] [--palette dark_ic|light_cad|paper] [--width N] [--height N] [--padding F] [--grid]\n  \
         ferroschem-cli netlist <input> [-o <output>] [--lib <dir>]... [--descend <inst>]... [--top-is-subckt] [--uppercase-subckt] [--flat] [--no-spiceprefix] [--json]"
    );
}

struct RenderCliArgs {
    input: PathBuf,
    output: PathBuf,
    lib_dirs: Vec<PathBuf>,
    descend_path: Vec<String>,
    format: String,
    palette: String,
    width: u32,
    height: u32,
    padding: f64,
    grid: bool,
}

fn parse_render_args(args: &[String]) -> Result<RenderCliArgs, String> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
    let mut format: Option<String> = None;
    let mut palette = "dark_ic".to_owned();
    let mut width: u32 = 800;
    let mut height: u32 = 600;
    let mut padding: f64 = 32.0;
    let mut grid = false;

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "-o" | "--output" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing path after `-o/--output`".to_owned())?;
                output = Some(PathBuf::from(val));
            }
            "--lib" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing directory after `--lib`".to_owned())?;
                lib_dirs.push(PathBuf::from(val));
            }
            "--descend" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing instance name after `--descend`".to_owned())?;
                descend_path.push(val.clone());
            }
            "--format" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value after `--format`".to_owned())?;
                format = Some(val.clone());
            }
            "--palette" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value after `--palette`".to_owned())?;
                palette = val.clone();
            }
            "--width" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing number after `--width`".to_owned())?;
                width = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--width` value `{val}`"))?;
            }
            "--height" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing number after `--height`".to_owned())?;
                height = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--height` value `{val}`"))?;
            }
            "--padding" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing number after `--padding`".to_owned())?;
                padding = val
                    .parse::<f64>()
                    .map_err(|_| format!("invalid `--padding` value `{val}`"))?;
            }
            "--grid" => {
                grid = true;
            }
            "--help" | "-h" => {
                print_usage();
                return Err("help requested".to_owned());
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag `{flag}`"));
            }
            positional => {
                if input.is_none() {
                    input = Some(PathBuf::from(positional));
                } else {
                    return Err(format!("unexpected positional argument `{positional}`"));
                }
            }
        }
        i += 1;
    }

    let input = input.ok_or_else(|| "missing <input> file path".to_owned())?;
    let output = output.ok_or_else(|| "missing `-o <output>` file path".to_owned())?;
    let format = format.unwrap_or_else(|| {
        let is_png = output
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("png"));
        if is_png {
            "png".to_owned()
        } else {
            "svg".to_owned()
        }
    });

    Ok(RenderCliArgs {
        input,
        output,
        lib_dirs,
        descend_path,
        format,
        palette,
        width,
        height,
        padding,
        grid,
    })
}

fn find_asset_file(search_dirs: &[PathBuf], rel_ref: &str) -> Option<PathBuf> {
    let norm = rel_ref.trim().replace('\\', "/");
    let clean = norm.strip_prefix("./").unwrap_or(&norm);
    let base = clean.rsplit('/').next().unwrap_or(clean);

    for dir in search_dirs {
        let exact = dir.join(clean);
        if exact.is_file() {
            return Some(exact);
        }
        let by_base = dir.join(base);
        if by_base.is_file() {
            return Some(by_base);
        }
    }
    None
}

fn autoload_referenced_symbols(
    session: &mut Session,
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let refs_val = session
        .execute("doc.referenced_symbols", &Value::Null)
        .map_err(|e| e.to_string())?;
    let Some(list) = refs_val.as_array() else {
        return Ok(());
    };

    for item in list {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        let Some(sym_ref) = item.as_str() else {
            continue;
        };
        if !loaded_files.insert(format!("sym:{sym_ref}")) {
            continue;
        }
        let Some(path) = find_asset_file(search_dirs, sym_ref) else {
            continue;
        };
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        session
            .execute(
                "lib.register_symbol",
                &json!({ "name": sym_ref, "text": text }),
            )
            .map_err(|e| format!("failed to register symbol `{}`: {e}", path.display()))?;
    }
    Ok(())
}

fn autoload_subcircuit_for_instance(
    session: &mut Session,
    search_dirs: &[PathBuf],
    inst_name: &str,
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let insts_val = session
        .execute("doc.instances", &Value::Null)
        .map_err(|e| e.to_string())?;
    let Some(insts) = insts_val.as_array() else {
        return Ok(());
    };
    let Some(entry) = insts
        .iter()
        .find(|e| e.get("name").and_then(Value::as_str) == Some(inst_name))
    else {
        return Err(format!("instance `{inst_name}` not found in active sheet"));
    };

    let mut candidates = Vec::new();
    if let Some(explicit) = entry.get("schematic").and_then(Value::as_str) {
        candidates.push(explicit.to_owned());
    }
    if let Some(sym) = entry.get("symbol").and_then(Value::as_str) {
        let stem = sym
            .strip_suffix(".sym")
            .or_else(|| sym.strip_suffix(".fsym"))
            .unwrap_or(sym);
        candidates.push(format!("{stem}.sch"));
        candidates.push(format!("{stem}.fsch"));
    }

    for candidate in candidates {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        if let Some(path) = find_asset_file(search_dirs, &candidate)
            && loaded_files.insert(format!("sch:{candidate}"))
            && let Ok(text) = fs::read_to_string(&path)
        {
            session
                .execute(
                    "lib.register_schematic",
                    &json!({ "name": candidate, "text": text }),
                )
                .map_err(|e| format!("failed to register subcircuit `{}`: {e}", path.display()))?;
            break;
        }
    }
    Ok(())
}

fn run_render(args: &[String]) -> Result<(), String> {
    let parsed = parse_render_args(args)?;
    let text = fs::read_to_string(&parsed.input)
        .map_err(|e| format!("failed to read {}: {e}", parsed.input.display()))?;

    let doc_name = parsed
        .input
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("design");

    let mut session = Session::new();
    session
        .execute("doc.load", &json!({ "text": text, "name": doc_name }))
        .map_err(|e| e.to_string())?;

    let mut search_dirs = Vec::new();
    if let Some(input_dir) = parsed.input.parent()
        && !input_dir.as_os_str().is_empty()
    {
        search_dirs.push(input_dir.to_path_buf());
    }
    search_dirs.extend(parsed.lib_dirs.iter().cloned());

    let mut loaded_files = BTreeSet::new();
    autoload_referenced_symbols(&mut session, &search_dirs, &mut loaded_files)?;

    for inst_name in &parsed.descend_path {
        autoload_subcircuit_for_instance(&mut session, &search_dirs, inst_name, &mut loaded_files)?;
        session
            .execute("hier.descend", &json!({ "instance": inst_name }))
            .map_err(|e| e.to_string())?;
        autoload_referenced_symbols(&mut session, &search_dirs, &mut loaded_files)?;
    }

    let result = session
        .execute(
            "view.render",
            &json!({
                "format": parsed.format,
                "palette": parsed.palette,
                "width": parsed.width,
                "height": parsed.height,
                "padding": parsed.padding,
                "grid": parsed.grid,
            }),
        )
        .map_err(|e| e.to_string())?;

    if let Some(parent) = parsed.output.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
    }

    if parsed.format.eq_ignore_ascii_case("png") {
        let b64 = result
            .get("png_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `png_base64` in render output".to_owned())?;
        let bytes = base64::decode(b64)?;
        fs::write(&parsed.output, bytes)
            .map_err(|e| format!("failed to write {}: {e}", parsed.output.display()))?;
    } else {
        let svg = result
            .get("svg")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `svg` in render output".to_owned())?;
        fs::write(&parsed.output, svg)
            .map_err(|e| format!("failed to write {}: {e}", parsed.output.display()))?;
    }

    let active_display: &Path = &parsed.input;
    println!(
        "rendered {} -> {} ({}x{}, {}, {})",
        active_display.display(),
        parsed.output.display(),
        parsed.width,
        parsed.height,
        parsed.format,
        parsed.palette
    );
    Ok(())
}

struct NetlistCliArgs {
    input: PathBuf,
    output: Option<PathBuf>,
    lib_dirs: Vec<PathBuf>,
    descend_path: Vec<String>,
    top_is_subckt: bool,
    uppercase_subckt: bool,
    hierarchical: bool,
    spiceprefix: bool,
    json_output: bool,
}

fn parse_netlist_args(args: &[String]) -> Result<NetlistCliArgs, String> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
    let mut top_is_subckt = false;
    let mut uppercase_subckt = false;
    let mut hierarchical = true;
    let mut spiceprefix = true;
    let mut json_output = false;

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "-o" | "--output" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing path after `-o/--output`".to_owned())?;
                output = Some(PathBuf::from(val));
            }
            "--lib" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing directory after `--lib`".to_owned())?;
                lib_dirs.push(PathBuf::from(val));
            }
            "--descend" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing instance name after `--descend`".to_owned())?;
                descend_path.push(val.clone());
            }
            "--top-is-subckt" => top_is_subckt = true,
            "--uppercase-subckt" => uppercase_subckt = true,
            "--flat" => hierarchical = false,
            "--no-spiceprefix" => spiceprefix = false,
            "--json" => json_output = true,
            "--help" | "-h" => {
                print_usage();
                return Err("help requested".to_owned());
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag `{flag}`"));
            }
            positional => {
                if input.is_none() {
                    input = Some(PathBuf::from(positional));
                } else {
                    return Err(format!("unexpected positional argument `{positional}`"));
                }
            }
        }
        i += 1;
    }

    let input = input.ok_or_else(|| "missing <input> file path".to_owned())?;
    Ok(NetlistCliArgs {
        input,
        output,
        lib_dirs,
        descend_path,
        top_is_subckt,
        uppercase_subckt,
        hierarchical,
        spiceprefix,
        json_output,
    })
}

fn autoload_symbols_for_sheet(
    target: &mut Session,
    probe: &Session,
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let refs_val = probe
        .document
        .as_schematic()
        .map(|sch| {
            sch.instances
                .iter()
                .map(|i| i.symbol.as_str())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    for sym_ref in refs_val {
        if sym_ref.is_empty() || loaded_files.len() >= MAX_AUTOLOAD_FILES {
            continue;
        }
        if !loaded_files.insert(format!("sym:{sym_ref}")) {
            continue;
        }
        let Some(path) = find_asset_file(search_dirs, sym_ref) else {
            continue;
        };
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        target
            .execute(
                "lib.register_symbol",
                &json!({ "name": sym_ref, "text": text }),
            )
            .map_err(|e| format!("failed to register symbol `{}`: {e}", path.display()))?;
    }
    Ok(())
}

fn autoload_hierarchy_for_netlist(
    session: &mut Session,
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
) -> Result<(), String> {
    let mut pending_sheets: Vec<(String, String)> = Vec::new();
    let initial_insts = session
        .execute("doc.instances", &Value::Null)
        .map_err(|e| e.to_string())?;
    queue_subcircuit_candidates(
        &initial_insts,
        search_dirs,
        loaded_files,
        &mut pending_sheets,
    );

    let mut cursor = 0;
    while let Some((sch_ref, sch_text)) = pending_sheets.get(cursor).cloned() {
        cursor += 1;
        session
            .execute(
                "lib.register_schematic",
                &json!({ "name": sch_ref, "text": sch_text }),
            )
            .map_err(|e| format!("failed to register subcircuit `{sch_ref}`: {e}"))?;

        let mut probe = Session::new();
        if probe
            .execute("doc.load", &json!({ "name": sch_ref, "text": sch_text }))
            .is_ok()
        {
            autoload_symbols_for_sheet(session, &probe, search_dirs, loaded_files)?;
            if let Ok(sub_insts) = probe.execute("doc.instances", &Value::Null) {
                queue_subcircuit_candidates(
                    &sub_insts,
                    search_dirs,
                    loaded_files,
                    &mut pending_sheets,
                );
            }
        }
    }
    Ok(())
}

fn queue_subcircuit_candidates(
    insts_val: &Value,
    search_dirs: &[PathBuf],
    loaded_files: &mut BTreeSet<String>,
    pending: &mut Vec<(String, String)>,
) {
    let Some(insts) = insts_val.as_array() else {
        return;
    };
    for entry in insts {
        if loaded_files.len() >= MAX_AUTOLOAD_FILES {
            break;
        }
        let mut candidates = Vec::new();
        if let Some(explicit) = entry.get("schematic").and_then(Value::as_str) {
            candidates.push(explicit.to_owned());
        }
        if let Some(sym) = entry.get("symbol").and_then(Value::as_str) {
            let stem = sym
                .strip_suffix(".sym")
                .or_else(|| sym.strip_suffix(".fsym"))
                .unwrap_or(sym);
            candidates.push(format!("{stem}.sch"));
            candidates.push(format!("{stem}.fsch"));
        }
        for candidate in candidates {
            if let Some(path) = find_asset_file(search_dirs, &candidate)
                && loaded_files.insert(format!("sch:{candidate}"))
                && let Ok(text) = fs::read_to_string(&path)
            {
                pending.push((candidate, text));
                break;
            }
        }
    }
}

fn run_netlist(args: &[String]) -> Result<(), String> {
    let parsed = parse_netlist_args(args)?;
    let text = fs::read_to_string(&parsed.input)
        .map_err(|e| format!("failed to read {}: {e}", parsed.input.display()))?;

    let doc_name = parsed
        .input
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("design");

    let mut session = Session::new();
    session
        .execute("doc.load", &json!({ "text": text, "name": doc_name }))
        .map_err(|e| e.to_string())?;

    let mut search_dirs = Vec::new();
    if let Some(input_dir) = parsed.input.parent()
        && !input_dir.as_os_str().is_empty()
    {
        search_dirs.push(input_dir.to_path_buf());
    }
    search_dirs.extend(parsed.lib_dirs.iter().cloned());

    let mut loaded_files = BTreeSet::new();
    autoload_referenced_symbols(&mut session, &search_dirs, &mut loaded_files)?;

    for inst_name in &parsed.descend_path {
        autoload_subcircuit_for_instance(&mut session, &search_dirs, inst_name, &mut loaded_files)?;
        session
            .execute("hier.descend", &json!({ "instance": inst_name }))
            .map_err(|e| e.to_string())?;
        autoload_referenced_symbols(&mut session, &search_dirs, &mut loaded_files)?;
    }

    if parsed.hierarchical {
        autoload_hierarchy_for_netlist(&mut session, &search_dirs, &mut loaded_files)?;
    }

    let result = session
        .execute(
            "netlist.spice",
            &json!({
                "top_is_subckt": parsed.top_is_subckt,
                "uppercase_subckt": parsed.uppercase_subckt,
                "hierarchical": parsed.hierarchical,
                "spiceprefix": parsed.spiceprefix,
            }),
        )
        .map_err(|e| e.to_string())?;

    let output_text = if parsed.json_output {
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
    } else {
        result
            .get("spice")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `spice` in netlist output".to_owned())?
            .to_owned()
    };

    if let Some(out_path) = &parsed.output {
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
        }
        fs::write(out_path, &output_text)
            .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;
        println!(
            "netlisted {} -> {}",
            parsed.input.display(),
            out_path.display()
        );
    } else {
        print!("{output_text}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_render_and_netlist_cli_flags() -> Result<(), String> {
        let render_args = vec![
            "top.sch".into(),
            "-o".into(),
            "out.png".into(),
            "--lib".into(),
            "devices".into(),
            "--grid".into(),
        ];
        let r = parse_render_args(&render_args)?;
        assert_eq!(r.format, "png");
        assert!(r.grid);
        assert_eq!(r.lib_dirs, vec![PathBuf::from("devices")]);

        let net_args = vec![
            "cmos_inv.sch".into(),
            "--lib".into(),
            "devices".into(),
            "--top-is-subckt".into(),
            "--uppercase-subckt".into(),
            "--flat".into(),
            "--no-spiceprefix".into(),
            "--json".into(),
            "-o".into(),
            "cmos.spice".into(),
        ];
        let n = parse_netlist_args(&net_args)?;
        assert_eq!(n.input, PathBuf::from("cmos_inv.sch"));
        assert_eq!(n.output, Some(PathBuf::from("cmos.spice")));
        assert!(n.top_is_subckt);
        assert!(n.uppercase_subckt);
        assert!(!n.hierarchical);
        assert!(!n.spiceprefix);
        assert!(n.json_output);

        assert!(parse_netlist_args(&["--unknown".into()]).is_err());
        assert!(parse_netlist_args(&[]).is_err());
        Ok(())
    }
}
