// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli export` subcommand for format conversion (`.sch`/`.sym` ↔ `.fsch`/`.fsym`).

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::assets::{
    autoload_hierarchy_for_netlist, infer_doc_format, open_session_from_file, write_file_with_dirs,
};
use crate::print_usage;

pub(crate) struct ExportCliArgs {
    pub(crate) input: PathBuf,
    pub(crate) output: PathBuf,
    pub(crate) format: String,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
    pub(crate) json_output: bool,
}

pub(crate) fn parse_export_args(args: &[String]) -> Result<ExportCliArgs, String> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut format: Option<String> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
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
            "--format" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value after `--format`".to_owned())?;
                format = Some(val.clone());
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
    let output = output.ok_or_else(|| "missing `-o <output>` file path".to_owned())?;
    let format = format.unwrap_or_else(|| infer_doc_format(&output).to_owned());
    if !matches!(format.as_str(), "native" | "xschem" | "xschem-project") {
        return Err(format!(
            "unsupported `--format` `{format}` (expected `native`, `xschem` or `xschem-project`)"
        ));
    }

    Ok(ExportCliArgs {
        input,
        output,
        format,
        lib_dirs,
        descend_path,
        json_output,
    })
}

pub(crate) fn run_export(args: &[String]) -> Result<(), String> {
    let parsed = parse_export_args(args)?;
    let (mut session, search_dirs, mut loaded_files) =
        open_session_from_file(&parsed.input, &parsed.lib_dirs, &parsed.descend_path)?;

    if parsed.format == "xschem-project" {
        autoload_hierarchy_for_netlist(&mut session, &search_dirs, &mut loaded_files)?;
        return export_project(&mut session, &parsed);
    }

    let result = session
        .execute("doc.export", &json!({ "format": parsed.format }))
        .map_err(|e| e.to_string())?;
    let text = result
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing `text` in doc.export output".to_owned())?;
    let kind = result
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("document");

    write_file_with_dirs(&parsed.output, text.as_bytes())?;

    if parsed.json_output {
        let summary = json!({
            "input": parsed.input.display().to_string(),
            "output": parsed.output.display().to_string(),
            "format": parsed.format,
            "kind": kind,
            "bytes": text.len(),
        });
        let pretty = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
        println!("{pretty}");
    } else {
        println!(
            "exported {} -> {} ({}, {})",
            parsed.input.display(),
            parsed.output.display(),
            parsed.format,
            kind
        );
    }
    Ok(())
}

/// Write the whole design into the folder `--output`, which must be new or empty.
fn export_project(
    session: &mut ferroschem_engine::Session,
    parsed: &ExportCliArgs,
) -> Result<(), String> {
    let out = &parsed.output;
    if std::fs::read_dir(out).is_ok_and(|mut files| files.next().is_some()) {
        return Err(format!("{} is not empty", out.display()));
    }
    let mut result = session
        .execute("doc.export_xschem", &json!({}))
        .map_err(|e| e.to_string())?;
    let files = result
        .get_mut("files")
        .and_then(Value::as_array_mut)
        .map(std::mem::take)
        .ok_or_else(|| "missing `files` in doc.export_xschem output".to_owned())?;
    let mut names = Vec::new();
    for file in &files {
        let get = |key: &str| file.get(key).and_then(Value::as_str);
        if let (Some(name), Some(text)) = (get("name"), get("text")) {
            write_file_with_dirs(&out.join(name), text.as_bytes())?;
            names.push(name);
        }
    }
    let top = result
        .get("top")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if parsed.json_output {
        let summary = json!({
            "input": parsed.input.display().to_string(),
            "output": out.display().to_string(),
            "format": parsed.format,
            "top": top,
            "files": names,
            "notes": result.get("notes"),
        });
        let pretty = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
        println!("{pretty}");
        return Ok(());
    }
    println!(
        "exported {} -> {} ({} files, open {top})",
        parsed.input.display(),
        out.display(),
        names.len()
    );
    for note in result
        .get("notes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        eprintln!("note: {}", note.as_str().unwrap_or_default());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
