// SPDX-License-Identifier: GPL-3.0-or-later
//! `lunarschem-cli layout`: look into a GDSII or Magic layout and draw it.

use std::path::Path;

use lunarschem_engine::{Session, base64};
use serde_json::{Map, Value, json};

use super::verify_cmd::{failure, new_session};
use crate::assets::{infer_render_format, write_file_with_dirs};
use crate::flags::Flags;

const LOAD: &[&str] = &["cell", "pdk", "pdk-root", "layer-properties"];

pub(crate) fn run_layout(args: &[String]) -> Result<(), String> {
    let (action, rest) = args
        .split_first()
        .ok_or("missing action: `layout inspect` or `layout render`")?;
    let mut accepted = LOAD.to_vec();
    accepted.extend(["output", "width", "height", "view", "layer"]);
    let flags = Flags::parse(rest, &accepted, &["json", "cells"])?;
    let [file] = flags.positional.as_slice() else {
        return Err("pass one layout file (.gds or .mag)".to_owned());
    };

    let mut session = new_session(file)?;
    let mut load = Map::from_iter([("path".to_owned(), Value::from(file.as_str()))]);
    flags.copy_text(LOAD, &mut load);
    run(&mut session, "layout.load", &Value::Object(load))?;

    match action.as_str() {
        "inspect" => {
            let cells = flags.has("cells");
            let info = run(&mut session, "layout.inspect", &json!({ "cells": cells }))?;
            if flags.has("json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?
                );
            } else {
                print_summary(&info);
            }
            Ok(())
        }
        "render" => {
            let out = flags
                .one("output")
                .ok_or("missing `-o <file.png|file.svg>`")?;
            render(&mut session, &flags, Path::new(out))
        }
        other => Err(format!("unknown action `layout {other}`")),
    }
}

fn run(session: &mut Session, id: &str, params: &Value) -> Result<Value, String> {
    session.execute(id, params).map_err(|e| failure(&e))
}

fn render(session: &mut Session, flags: &Flags, out: &Path) -> Result<(), String> {
    let format = infer_render_format(out);
    let mut params = Map::from_iter([("format".to_owned(), Value::from(format))]);
    for key in ["width", "height"] {
        if let Some(v) = flags.one(key) {
            let n: u32 = v
                .parse()
                .map_err(|_| format!("`--{key}` needs a whole number, not `{v}`"))?;
            params.insert(key.to_owned(), Value::from(n));
        }
    }
    if let Some(view) = flags.one("view") {
        let numbers: Result<Vec<f64>, _> = view.split(',').map(|n| n.trim().parse()).collect();
        let numbers = numbers.map_err(|_| "`--view` needs x0,y0,x1,y1 in micrometres")?;
        params.insert("view".to_owned(), Value::from(numbers));
    }
    if !flags.all("layer").is_empty() {
        params.insert("layers".to_owned(), Value::from(flags.all("layer")));
    }
    let picture = run(session, "layout.render", &Value::Object(params))?;
    let text = |key: &str| picture.get(key).and_then(Value::as_str);
    let bytes = match (text("svg"), text("png_base64")) {
        (Some(svg), _) => svg.as_bytes().to_vec(),
        (_, Some(png)) => base64::decode(png)?,
        _ => return Err("the picture is missing in the result".to_owned()),
    };
    write_file_with_dirs(out, &bytes)?;
    println!("wrote {}", out.display());
    if picture.get("truncated").and_then(Value::as_bool) == Some(true) {
        eprintln!("warning: the layout is too large to draw completely; use --view");
    }
    Ok(())
}

fn print_summary(info: &Value) {
    let text = |key: &str| info.get(key).and_then(Value::as_str).unwrap_or("-");
    println!("cell {} ({})", text("cell"), text("path"));
    if let Some(b) = info.get("bbox_um").and_then(Value::as_array) {
        let n: Vec<f64> = b.iter().filter_map(Value::as_f64).collect();
        if let &[x0, y0, x1, y1] = n.as_slice() {
            println!(
                "size {:.3} x {:.3} um, from ({x0}, {y0}) to ({x1}, {y1})",
                x1 - x0,
                y1 - y0
            );
        }
    }
    println!(
        "{} cells in the file",
        info.get("cell_count").unwrap_or(&Value::Null)
    );
    for layer in info
        .get("layers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        println!(
            "  {:<32} {:>12} shapes",
            layer.get("name").and_then(Value::as_str).unwrap_or("?"),
            layer.get("shapes_flat").unwrap_or(&Value::Null)
        );
    }
    let cells = info.get("cells").and_then(Value::as_array);
    if let Some(cells) = cells.filter(|cells| !cells.is_empty()) {
        println!("cells:");
        for cell in cells {
            println!(
                "  {:<32} {:>12} shapes",
                cell.get("name").and_then(Value::as_str).unwrap_or("?"),
                cell.get("shapes_flat").unwrap_or(&Value::Null)
            );
        }
    }
    for w in info
        .get("warnings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        eprintln!("warning: {w}");
    }
}
