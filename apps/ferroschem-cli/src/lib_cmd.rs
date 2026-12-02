// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli lib <list|search|inspect>` subcommand for browsing built-in
//! fundamentals, user directories, and discovered open-source PDK libraries.

use std::path::PathBuf;
use std::sync::Arc;

use ferroschem_engine::{NativeLibraryProvider, Session, base64};
use serde_json::{Value, json};

use crate::assets::write_file_with_dirs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LibSubcommand {
    List,
    Search { query: String },
    Inspect { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LibCliArgs {
    pub subcommand: LibSubcommand,
    pub lib_dirs: Vec<PathBuf>,
    pub library: Option<String>,
    pub category: Option<String>,
    pub kind: Option<String>,
    pub limit: Option<usize>,
    pub png_out: Option<PathBuf>,
    pub palette: String,
    pub json_out: bool,
}

pub(crate) fn parse_lib_args(args: &[String]) -> Result<LibCliArgs, String> {
    let Some(sub_raw) = args.first().map(String::as_str) else {
        return Err("usage: ferroschem-cli lib <list|search|inspect> [options]".to_owned());
    };

    let mut idx = 1usize;
    let subcommand = match sub_raw {
        "list" => LibSubcommand::List,
        "search" => {
            let query = args
                .get(idx)
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(|| "missing <query> after `lib search`".to_owned())?
                .clone();
            idx += 1;
            LibSubcommand::Search { query }
        }
        "inspect" => {
            let id = args
                .get(idx)
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(|| "missing <symbol-id> after `lib inspect`".to_owned())?
                .clone();
            idx += 1;
            LibSubcommand::Inspect { id }
        }
        other => {
            return Err(format!(
                "unknown `lib` subcommand `{other}` (expected list, search, or inspect)"
            ));
        }
    };

    let mut lib_dirs = Vec::new();
    let mut library = None;
    let mut category = None;
    let mut kind = None;
    let mut limit = None;
    let mut png_out = None;
    let mut palette = "dark_ic".to_owned();
    let mut json_out = false;

    while idx < args.len() {
        let Some(flag) = args.get(idx).map(String::as_str) else {
            break;
        };
        match flag {
            "--lib" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "missing directory after `--lib`".to_owned())?;
                lib_dirs.push(PathBuf::from(val));
            }
            "--library" => {
                idx += 1;
                library = Some(
                    args.get(idx)
                        .ok_or_else(|| "missing value after `--library`".to_owned())?
                        .clone(),
                );
            }
            "--category" => {
                idx += 1;
                category = Some(
                    args.get(idx)
                        .ok_or_else(|| "missing value after `--category`".to_owned())?
                        .clone(),
                );
            }
            "--kind" => {
                idx += 1;
                kind = Some(
                    args.get(idx)
                        .ok_or_else(|| "missing value after `--kind`".to_owned())?
                        .clone(),
                );
            }
            "--limit" => {
                idx += 1;
                let raw = args
                    .get(idx)
                    .ok_or_else(|| "missing integer after `--limit`".to_owned())?;
                let parsed = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid `--limit` value `{raw}`"))?;
                limit = Some(parsed);
            }
            "--png" => {
                idx += 1;
                let val = args
                    .get(idx)
                    .ok_or_else(|| "missing path after `--png`".to_owned())?;
                png_out = Some(PathBuf::from(val));
            }
            "--palette" => {
                idx += 1;
                palette = args
                    .get(idx)
                    .ok_or_else(|| "missing preset after `--palette`".to_owned())?
                    .clone();
            }
            "--json" => json_out = true,
            other => return Err(format!("unknown flag `{other}` for `lib`")),
        }
        idx += 1;
    }

    Ok(LibCliArgs {
        subcommand,
        lib_dirs,
        library,
        category,
        kind,
        limit,
        png_out,
        palette,
        json_out,
    })
}

pub(crate) fn run_lib(args: &[String]) -> Result<(), String> {
    let parsed = parse_lib_args(args)?;
    let mut session = Session::new();
    session.set_library_provider(Some(Arc::new(NativeLibraryProvider::discover(
        &parsed.lib_dirs,
    ))));

    let out = match &parsed.subcommand {
        LibSubcommand::List => session
            .execute(
                "lib.list",
                &json!({
                    "library": parsed.library,
                    "category": parsed.category,
                    "kind": parsed.kind,
                    "limit": parsed.limit,
                }),
            )
            .map_err(|e| e.to_string())?,
        LibSubcommand::Search { query } => session
            .execute(
                "lib.search",
                &json!({
                    "query": query,
                    "library": parsed.library,
                    "category": parsed.category,
                    "limit": parsed.limit,
                }),
            )
            .map_err(|e| e.to_string())?,
        LibSubcommand::Inspect { id } => {
            let mut res = session
                .execute(
                    "lib.inspect",
                    &json!({
                        "id": id,
                        "render_png": parsed.png_out.is_some(),
                        "palette": parsed.palette,
                    }),
                )
                .map_err(|e| e.to_string())?;
            if let Some(png_path) = &parsed.png_out {
                if let Some(b64) = res.get("png_base64").and_then(Value::as_str) {
                    let bytes = base64::decode(b64).map_err(|e| e.to_string())?;
                    write_file_with_dirs(png_path, &bytes)?;
                }
                if let Some(obj) = res.as_object_mut() {
                    obj.remove("png_base64");
                    obj.insert(
                        "png_path".to_owned(),
                        Value::String(png_path.to_string_lossy().into_owned()),
                    );
                }
            }
            res
        }
    };

    if parsed.json_out {
        let text = serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?;
        println!("{text}");
        return Ok(());
    }

    match &parsed.subcommand {
        LibSubcommand::List | LibSubcommand::Search { .. } => {
            if let Some(items) = out.get("items").and_then(Value::as_array) {
                for item in items {
                    let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                    let lib = item.get("library").and_then(Value::as_str).unwrap_or("");
                    let cat = item.get("category").and_then(Value::as_str).unwrap_or("");
                    let desc = item
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    println!("{id:<28} [{lib}/{cat}] {desc}");
                }
            }
            let total = out.get("total").and_then(Value::as_u64).unwrap_or(0);
            println!("total: {total}");
        }
        LibSubcommand::Inspect { .. } => {
            let id = out.get("id").and_then(Value::as_str).unwrap_or("");
            let lib = out.get("library").and_then(Value::as_str).unwrap_or("");
            let desc = out.get("description").and_then(Value::as_str).unwrap_or("");
            let pins = out.get("pin_count").and_then(Value::as_u64).unwrap_or(0);
            let fmt = out.get("format").and_then(Value::as_str).unwrap_or("");
            println!("{id} ({lib}, {pins} pins)");
            if !desc.is_empty() {
                println!("  description: {desc}");
            }
            if !fmt.is_empty() {
                println!("  format: {fmt}");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lib_cli_flags() -> Result<(), String> {
        let list = parse_lib_args(&[
            "list".into(),
            "--category".into(),
            "passives".into(),
            "--json".into(),
        ])?;
        assert_eq!(list.subcommand, LibSubcommand::List);
        assert_eq!(list.category.as_deref(), Some("passives"));
        assert!(list.json_out);

        let inspect = parse_lib_args(&[
            "inspect".into(),
            "devices/res.sym".into(),
            "--png".into(),
            "out.png".into(),
        ])?;
        assert_eq!(
            inspect.subcommand,
            LibSubcommand::Inspect {
                id: "devices/res.sym".into()
            }
        );
        assert_eq!(inspect.png_out, Some(PathBuf::from("out.png")));
        Ok(())
    }
}
