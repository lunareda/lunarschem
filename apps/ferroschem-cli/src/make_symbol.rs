// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli make-symbol` subcommand generating `.fsym`/`.sym` symbols from schematics.

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::assets::{
    MAX_ASSET_FILE_BYTES, infer_doc_format, open_session_from_file, read_bounded_utf8,
    write_file_with_dirs,
};
use crate::print_usage;

pub(crate) struct MakeSymbolCliArgs {
    pub(crate) input: PathBuf,
    pub(crate) output: Option<PathBuf>,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
    pub(crate) layout: String,
    pub(crate) width: Option<f64>,
    pub(crate) spacing: Option<f64>,
    pub(crate) format: String,
    pub(crate) preserve_existing_props: bool,
    pub(crate) json_output: bool,
}

pub(crate) fn parse_make_symbol_args(args: &[String]) -> Result<MakeSymbolCliArgs, String> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
    let mut layout = "classic".to_owned();
    let mut width: Option<f64> = None;
    let mut spacing: Option<f64> = None;
    let mut format: Option<String> = None;
    let mut preserve_existing_props = true;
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
            "--layout" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing mode after `--layout`".to_owned())?;
                if !matches!(val.as_str(), "classic" | "power-tb" | "power_tb") {
                    return Err(format!(
                        "unsupported `--layout` `{val}` (expected `classic` or `power-tb`)"
                    ));
                }
                layout = if val == "power-tb" {
                    "power_tb".to_owned()
                } else {
                    val.clone()
                };
            }
            "--width" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing number after `--width`".to_owned())?;
                let num = val
                    .parse::<f64>()
                    .map_err(|_| format!("invalid `--width` `{val}`"))?;
                if !num.is_finite() || num < 40.0 {
                    return Err("`--width` must be a finite number >= 40".to_owned());
                }
                width = Some(num);
            }
            "--spacing" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing number after `--spacing`".to_owned())?;
                let num = val
                    .parse::<f64>()
                    .map_err(|_| format!("invalid `--spacing` `{val}`"))?;
                if !num.is_finite() || num < 10.0 {
                    return Err("`--spacing` must be a finite number >= 10".to_owned());
                }
                spacing = Some(num);
            }
            "--format" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value after `--format`".to_owned())?;
                if val != "native" && val != "xschem" {
                    return Err(format!(
                        "unsupported `--format` `{val}` (expected `native` or `xschem`)"
                    ));
                }
                format = Some(val.clone());
            }
            "--no-preserve-props" => preserve_existing_props = false,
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

    let input = input.ok_or_else(|| "missing <input> schematic path".to_owned())?;
    let format = format.unwrap_or_else(|| {
        output
            .as_deref()
            .map_or_else(|| infer_doc_format(&input), infer_doc_format)
            .to_owned()
    });

    Ok(MakeSymbolCliArgs {
        input,
        output,
        lib_dirs,
        descend_path,
        layout,
        width,
        spacing,
        format,
        preserve_existing_props,
        json_output,
    })
}

pub(crate) fn run_make_symbol(args: &[String]) -> Result<(), String> {
    let parsed = parse_make_symbol_args(args)?;
    let (mut session, _, _) =
        open_session_from_file(&parsed.input, &parsed.lib_dirs, &parsed.descend_path)?;

    let mut params = json!({
        "format": parsed.format,
        "pin_layout": parsed.layout,
        "preserve_existing_props": parsed.preserve_existing_props,
    });
    if let Some(out_path) = &parsed.output
        && let Some(file_name) = out_path.file_name().and_then(|s| s.to_str())
    {
        params["symbol_name"] = json!(file_name);
    }
    if let Some(w) = parsed.width {
        params["width"] = json!(w);
    }
    if let Some(s) = parsed.spacing {
        params["spacing"] = json!(s);
    }
    if parsed.preserve_existing_props
        && let Some(out_path) = &parsed.output
        && out_path.is_file()
    {
        let file = fs::File::open(out_path)
            .map_err(|e| format!("failed to open {}: {e}", out_path.display()))?;
        let existing_text = read_bounded_utf8(file, MAX_ASSET_FILE_BYTES)?;
        params["existing_symbol_text"] = json!(existing_text);
    }

    let result = session
        .execute("sym.generate_from_schematic", &params)
        .map_err(|e| e.to_string())?;
    let text = result
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing `text` in sym.generate_from_schematic output".to_owned())?;

    if let Some(out_path) = &parsed.output {
        write_file_with_dirs(out_path, text.as_bytes())?;
    } else if !parsed.json_output {
        print!("{text}");
    }

    if parsed.json_output {
        let mut summary = json!({
            "symbol_name": result.get("symbol_name"),
            "format": result.get("format"),
            "pin_layout": result.get("pin_layout"),
            "pin_count": result.get("pin_count"),
            "pins": result.get("pins"),
            "warnings": result.get("warnings"),
            "preserved_existing_props": result.get("preserved_existing_props"),
        });
        if let Some(out_path) = &parsed.output {
            summary["output"] = json!(out_path.display().to_string());
        } else {
            summary["text"] = json!(text);
        }
        println!("{summary}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_make_symbol_cli_flags_and_infers_formats() -> Result<(), String> {
        let args = [
            "amp.fsch".to_owned(),
            "-o".to_owned(),
            "out/amp.sym".to_owned(),
            "--layout".to_owned(),
            "power-tb".to_owned(),
            "--width".to_owned(),
            "180".to_owned(),
            "--spacing".to_owned(),
            "30".to_owned(),
            "--no-preserve-props".to_owned(),
            "--json".to_owned(),
        ];
        let parsed = parse_make_symbol_args(&args)?;
        assert_eq!(parsed.format, "xschem");
        assert_eq!(parsed.layout, "power_tb");
        assert_eq!(parsed.width, Some(180.0));
        assert_eq!(parsed.spacing, Some(30.0));
        assert!(!parsed.preserve_existing_props);
        assert!(parsed.json_output);
        Ok(())
    }

    #[test]
    fn rejects_invalid_make_symbol_flags() {
        assert!(parse_make_symbol_args(&[]).is_err());
        assert!(
            parse_make_symbol_args(&["a.sch".into(), "--layout".into(), "bogus".into()]).is_err()
        );
        assert!(parse_make_symbol_args(&["a.sch".into(), "--width".into(), "10".into()]).is_err());
    }
}
