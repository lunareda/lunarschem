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

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use ferroschem_engine::{Session, base64};
use serde_json::{Value, json};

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
        "usage:\n  ferroschem-cli render <input> -o <output> [--format svg|png] [--palette dark_ic|light_cad|paper] [--width N] [--height N] [--padding F] [--grid]"
    );
}

struct RenderCliArgs {
    input: PathBuf,
    output: PathBuf,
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
        format,
        palette,
        width,
        height,
        padding,
        grid,
    })
}

fn run_render(args: &[String]) -> Result<(), String> {
    let parsed = parse_render_args(args)?;
    let text = fs::read_to_string(&parsed.input)
        .map_err(|e| format!("failed to read {}: {e}", parsed.input.display()))?;

    let mut session = Session::new();
    session
        .execute("doc.load", &json!({ "text": text }))
        .map_err(|e| e.to_string())?;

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

    println!(
        "rendered {} -> {} ({}x{}, {}, {})",
        parsed.input.display(),
        parsed.output.display(),
        parsed.width,
        parsed.height,
        parsed.format,
        parsed.palette
    );
    Ok(())
}
