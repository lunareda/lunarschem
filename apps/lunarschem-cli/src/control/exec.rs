// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli exec` subcommand for headless command/batch execution,
//! optional document save, PNG/SVG verification render, and SPICE netlisting.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use lunarschem_engine::{NativeLibraryProvider, Session};
use lunarschem_sim::NativeNgspiceBackend;
use serde_json::{Value, json};

use crate::assets::{
    MAX_BATCH_INPUT_BYTES, autoload_for_command, autoload_referenced_symbols, build_search_dirs,
    infer_doc_format, infer_render_format, open_session_from_file, preload_symbols_from_commands,
    read_bounded_utf8, write_file_with_dirs,
};
use crate::netlist::{SpiceExportOpts, netlist_session};
use crate::print_usage;
use crate::render::render_session_to_file;

#[derive(Debug, Clone)]
pub(crate) enum BatchSource {
    Stdin,
    File(PathBuf),
}

#[derive(Debug, Clone)]
pub(crate) enum PlannedInput {
    Command { id: String, params: Value },
    Batch { source: BatchSource },
}

pub(crate) struct ExecCliArgs {
    pub(crate) input: Option<PathBuf>,
    pub(crate) new_doc: bool,
    pub(crate) doc_name: Option<String>,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
    pub(crate) planned: Vec<PlannedInput>,
    pub(crate) batch_label: Option<String>,
    pub(crate) output: Option<PathBuf>,
    pub(crate) output_format: Option<String>,
    pub(crate) render_output: Option<PathBuf>,
    pub(crate) palette: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) padding: f64,
    pub(crate) grid: bool,
    pub(crate) netlist_output: Option<PathBuf>,
    pub(crate) spice_opts: SpiceExportOpts,
    pub(crate) json_output: bool,
}

fn next_flag_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("missing value after `{flag}`"))
}

pub(crate) fn parse_exec_args(args: &[String]) -> Result<ExecCliArgs, String> {
    let mut input: Option<PathBuf> = None;
    let mut new_doc = false;
    let mut doc_name: Option<String> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
    let mut planned = Vec::new();
    let mut batch_label: Option<String> = None;
    let mut output: Option<PathBuf> = None;
    let mut output_format: Option<String> = None;
    let mut render_output: Option<PathBuf> = None;
    let mut palette = "dark_ic".to_owned();
    let mut width: u32 = 800;
    let mut height: u32 = 600;
    let mut padding: f64 = 32.0;
    let mut grid = false;
    let mut netlist_output: Option<PathBuf> = None;
    let mut spice_opts = SpiceExportOpts::default();
    let mut json_output = false;

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "--new" => new_doc = true,
            "--name" => doc_name = Some(next_flag_value(args, &mut i, "--name")?),
            "--lib" => lib_dirs.push(PathBuf::from(next_flag_value(args, &mut i, "--lib")?)),
            "--descend" => descend_path.push(next_flag_value(args, &mut i, "--descend")?),
            "--cmd" => {
                let id = next_flag_value(args, &mut i, "--cmd")?;
                let params = match args.get(i + 1) {
                    Some(raw) if !raw.starts_with('-') => {
                        i += 1;
                        serde_json::from_str::<Value>(raw)
                            .map_err(|e| format!("invalid JSON params for `--cmd {id}`: {e}"))?
                    }
                    _ => Value::Null,
                };
                planned.push(PlannedInput::Command { id, params });
            }
            "--batch" => {
                let target = next_flag_value(args, &mut i, "--batch")?;
                let source = if target == "-" {
                    BatchSource::Stdin
                } else {
                    BatchSource::File(PathBuf::from(target))
                };
                planned.push(PlannedInput::Batch { source });
            }
            "--batch-label" => {
                batch_label = Some(next_flag_value(args, &mut i, "--batch-label")?);
            }
            "-o" | "--output" => {
                output = Some(PathBuf::from(next_flag_value(args, &mut i, "-o/--output")?));
            }
            "--format" => {
                let fmt = next_flag_value(args, &mut i, "--format")?;
                if fmt != "native" && fmt != "xschem" {
                    return Err(format!(
                        "unsupported `--format` `{fmt}` (expected `native` or `xschem`)"
                    ));
                }
                output_format = Some(fmt);
            }
            "--render" => {
                render_output = Some(PathBuf::from(next_flag_value(args, &mut i, "--render")?));
            }
            "--palette" => palette = next_flag_value(args, &mut i, "--palette")?,
            "--width" => {
                let val = next_flag_value(args, &mut i, "--width")?;
                width = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--width` value `{val}`"))?;
            }
            "--height" => {
                let val = next_flag_value(args, &mut i, "--height")?;
                height = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--height` value `{val}`"))?;
            }
            "--padding" => {
                let val = next_flag_value(args, &mut i, "--padding")?;
                padding = val
                    .parse::<f64>()
                    .map_err(|_| format!("invalid `--padding` value `{val}`"))?;
            }
            "--grid" => grid = true,
            "--netlist" => {
                netlist_output = Some(PathBuf::from(next_flag_value(args, &mut i, "--netlist")?));
            }
            "--flat" => spice_opts.hierarchical = false,
            "--top-is-subckt" => spice_opts.top_is_subckt = true,
            "--uppercase-subckt" => spice_opts.uppercase_subckt = true,
            "--no-spiceprefix" => spice_opts.spiceprefix = false,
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

    if new_doc && input.is_some() {
        return Err("cannot pass both <input> and `--new`".to_owned());
    }
    if !new_doc && input.is_none() {
        return Err("provide <input> file path or `--new`".to_owned());
    }
    if planned.is_empty() && output.is_none() && render_output.is_none() && netlist_output.is_none()
    {
        return Err(
            "nothing to do: pass `--cmd`, `--batch`, `-o`, `--render`, or `--netlist`".to_owned(),
        );
    }

    Ok(ExecCliArgs {
        input,
        new_doc,
        doc_name,
        lib_dirs,
        descend_path,
        planned,
        batch_label,
        output,
        output_format,
        render_output,
        palette,
        width,
        height,
        padding,
        grid,
        netlist_output,
        spice_opts,
        json_output,
    })
}

fn parse_batch_payload(raw_json: &str, default_label: Option<&str>) -> Result<Value, String> {
    let val: Value =
        serde_json::from_str(raw_json).map_err(|e| format!("invalid batch JSON: {e}"))?;
    match val {
        Value::Array(commands) => Ok(json!({
            "label": default_label.unwrap_or("CLI batch"),
            "commands": commands,
        })),
        Value::Object(mut obj) => {
            if !obj.contains_key("commands") {
                return Err("batch JSON object must contain a `commands` array".to_owned());
            }
            if !obj.contains_key("label")
                && let Some(label) = default_label
            {
                obj.insert("label".to_owned(), Value::String(label.to_owned()));
            }
            Ok(Value::Object(obj))
        }
        _ => Err("batch JSON must be an array of commands or `{ \"commands\": [...] }`".to_owned()),
    }
}

fn resolve_planned_commands<R: Read>(
    planned: &[PlannedInput],
    batch_label: Option<&str>,
    mut stdin_reader: R,
) -> Result<Vec<(String, Value)>, String> {
    let mut stdin_consumed = false;
    let mut resolved = Vec::with_capacity(planned.len());

    for item in planned {
        match item {
            PlannedInput::Command { id, params } => {
                resolved.push((id.clone(), params.clone()));
            }
            PlannedInput::Batch { source } => {
                let raw = match source {
                    BatchSource::Stdin => {
                        if stdin_consumed {
                            return Err("`--batch -` can only read stdin once".to_owned());
                        }
                        stdin_consumed = true;
                        read_bounded_utf8(&mut stdin_reader, MAX_BATCH_INPUT_BYTES)?
                    }
                    BatchSource::File(path) => {
                        let file = fs::File::open(path)
                            .map_err(|e| format!("failed to open batch {}: {e}", path.display()))?;
                        read_bounded_utf8(file, MAX_BATCH_INPUT_BYTES)?
                    }
                };
                let params = parse_batch_payload(&raw, batch_label)?;
                resolved.push(("edit.batch".to_owned(), params));
            }
        }
    }
    Ok(resolved)
}

pub(crate) fn run_exec(args: &[String]) -> Result<(), String> {
    run_exec_with_stdin(args, io::stdin().lock())
}

pub(crate) fn run_exec_with_stdin<R: Read>(args: &[String], stdin_reader: R) -> Result<(), String> {
    let parsed = parse_exec_args(args)?;
    let commands =
        resolve_planned_commands(&parsed.planned, parsed.batch_label.as_deref(), stdin_reader)?;

    let (mut session, search_dirs, mut loaded_files) = if parsed.new_doc {
        let mut session = Session::new();
        let name = parsed
            .doc_name
            .clone()
            .unwrap_or_else(|| "Untitled.lsch".to_owned());
        session
            .execute(
                "doc.load",
                &json!({ "text": "(lunarschem_sch (version 1))\n", "name": name }),
            )
            .map_err(|e| e.to_string())?;
        // A new document made in a workspace uses its settings and libraries, as a design
        // opened from it does.
        let start_dir = Path::new(".");
        crate::assets::load_project_files(&mut session, start_dir, None, None, false)?;
        let mut lib_dirs = parsed.lib_dirs.clone();
        for dir in session.resolve_project_lib_dirs(start_dir) {
            if !lib_dirs.contains(&dir) {
                lib_dirs.push(dir);
            }
        }
        session.set_library_provider(Some(std::sync::Arc::new(NativeLibraryProvider::discover(
            &lib_dirs,
        ))));
        let search_dirs = build_search_dirs(None, &lib_dirs);
        (session, search_dirs, BTreeSet::new())
    } else if let Some(input) = parsed.input.as_deref() {
        open_session_from_file(input, &parsed.lib_dirs, &parsed.descend_path)?
    } else {
        return Err("missing <input> or `--new`".to_owned());
    };
    session.set_sim_backend(Some(Box::new(NativeNgspiceBackend::default())));
    session.set_tool_host(Some(std::sync::Arc::new(
        lunarschem_engine::native_tool_host(),
    )));
    session.set_hdl_backends(lunarschem_hdl::native::native_backends());

    preload_symbols_from_commands(&mut session, &commands, &search_dirs, &mut loaded_files)?;

    let mut step_outputs = Vec::with_capacity(commands.len());
    for (cmd_id, params) in &commands {
        autoload_for_command(
            &mut session,
            cmd_id,
            params,
            &search_dirs,
            &mut loaded_files,
        )?;
        let result = session
            .execute(cmd_id, params)
            .map_err(|e| format!("command `{cmd_id}` failed: {e}"))?;
        step_outputs.push(json!({
            "id": cmd_id,
            "result": result,
        }));
    }

    autoload_referenced_symbols(&mut session, &search_dirs, &mut loaded_files)?;

    // `-o` writes the top sheet, the one the input file holds, also when the
    // batch descended into a subcircuit. Edits made inside a subcircuit
    // belong in that sheet's own file, which `exec` does not write; they are
    // named in the summary so they are not lost without a word.
    let saved_path = if let Some(out_path) = &parsed.output {
        let format = parsed
            .output_format
            .as_deref()
            .unwrap_or_else(|| infer_doc_format(out_path));
        let exported = session
            .execute("doc.export", &json!({ "format": format, "sheet": "top" }))
            .map_err(|e| e.to_string())?;
        let text = exported
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `text` in doc.export output".to_owned())?;
        write_file_with_dirs(out_path, text.as_bytes())?;
        Some(out_path.display().to_string())
    } else {
        None
    };

    let rendered_path = if let Some(render_path) = &parsed.render_output {
        let fmt = infer_render_format(render_path);
        render_session_to_file(
            &mut session,
            render_path,
            fmt,
            &parsed.palette,
            parsed.width,
            parsed.height,
            parsed.padding,
            parsed.grid,
        )?;
        Some(render_path.display().to_string())
    } else {
        None
    };

    let netlist_path = if let Some(nl_path) = &parsed.netlist_output {
        let nl = netlist_session(
            &mut session,
            &search_dirs,
            &mut loaded_files,
            &parsed.spice_opts,
        )?;
        let spice = nl
            .get("spice")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `spice` in netlist output".to_owned())?;
        write_file_with_dirs(nl_path, spice.as_bytes())?;
        Some(nl_path.display().to_string())
    } else {
        None
    };

    let unsaved_sheets: Vec<String> = session
        .execute("doc.sheets.unsaved", &Value::Null)
        .ok()
        .and_then(|list| {
            list.as_array().map(|sheets| {
                sheets
                    .iter()
                    .filter_map(|s| s.get("name").and_then(Value::as_str).map(str::to_owned))
                    .collect()
            })
        })
        .unwrap_or_default();
    if saved_path.is_some() && !unsaved_sheets.is_empty() && !parsed.json_output {
        eprintln!(
            "note: edits inside subcircuit sheet(s) {} were not written; `-o` writes the top sheet",
            unsaved_sheets.join(", ")
        );
    }

    if parsed.json_output {
        let summary = json!({
            "document": session.document_name,
            "revision": session.revision(),
            "steps": step_outputs,
            "saved": saved_path,
            "unsaved_sheets": unsaved_sheets,
            "rendered": rendered_path,
            "netlist": netlist_path,
        });
        let pretty = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
        println!("{pretty}");
    } else {
        let doc_label = session.document_name.as_deref().unwrap_or("Untitled");
        println!(
            "executed {} step(s) on {} (revision {})",
            step_outputs.len(),
            doc_label,
            session.revision()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
