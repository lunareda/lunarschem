// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli export` subcommand for format conversion (`.sch`/`.sym` ↔ `.fsch`/`.fsym`).

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::assets::{infer_doc_format, open_session_from_file, write_file_with_dirs};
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
    if format != "native" && format != "xschem" {
        return Err(format!(
            "unsupported `--format` `{format}` (expected `native` or `xschem`)"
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
    let (mut session, _, _) =
        open_session_from_file(&parsed.input, &parsed.lib_dirs, &parsed.descend_path)?;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_export_args_and_infers_format() -> Result<(), String> {
        let to_native = parse_export_args(&[
            "rc.sch".into(),
            "-o".into(),
            "rc.fsch".into(),
            "--json".into(),
        ])?;
        assert_eq!(to_native.format, "native");
        assert!(to_native.json_output);

        let to_xschem = parse_export_args(&["res.fsym".into(), "-o".into(), "res.sym".into()])?;
        assert_eq!(to_xschem.format, "xschem");

        let explicit = parse_export_args(&[
            "in.sch".into(),
            "-o".into(),
            "out.txt".into(),
            "--format".into(),
            "xschem".into(),
        ])?;
        assert_eq!(explicit.format, "xschem");

        assert!(
            parse_export_args(&[
                "in.sch".into(),
                "-o".into(),
                "out.sch".into(),
                "--format".into(),
                "spice".into(),
            ])
            .is_err()
        );
        assert!(parse_export_args(&["in.sch".into()]).is_err());
        Ok(())
    }
}
