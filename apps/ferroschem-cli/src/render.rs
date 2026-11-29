// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli render` subcommand and reusable SVG/PNG render helper.

use std::path::{Path, PathBuf};

use ferroschem_engine::{Session, base64};
use serde_json::{Value, json};

use crate::assets::{infer_render_format, open_session_from_file, write_file_with_dirs};
use crate::print_usage;

pub(crate) struct RenderCliArgs {
    pub(crate) input: PathBuf,
    pub(crate) output: PathBuf,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
    pub(crate) format: String,
    pub(crate) palette: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) padding: f64,
    pub(crate) grid: bool,
}

pub(crate) fn parse_render_args(args: &[String]) -> Result<RenderCliArgs, String> {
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
    let format = format.unwrap_or_else(|| infer_render_format(&output).to_owned());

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

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_session_to_file(
    session: &mut Session,
    output: &Path,
    format: &str,
    palette: &str,
    width: u32,
    height: u32,
    padding: f64,
    grid: bool,
) -> Result<(), String> {
    let result = session
        .execute(
            "view.render",
            &json!({
                "format": format,
                "palette": palette,
                "width": width,
                "height": height,
                "padding": padding,
                "grid": grid,
            }),
        )
        .map_err(|e| e.to_string())?;

    if format.eq_ignore_ascii_case("png") {
        let b64 = result
            .get("png_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `png_base64` in render output".to_owned())?;
        let bytes = base64::decode(b64)?;
        write_file_with_dirs(output, &bytes)
    } else {
        let svg = result
            .get("svg")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `svg` in render output".to_owned())?;
        write_file_with_dirs(output, svg.as_bytes())
    }
}

pub(crate) fn run_render(args: &[String]) -> Result<(), String> {
    let parsed = parse_render_args(args)?;
    let (mut session, _, _) =
        open_session_from_file(&parsed.input, &parsed.lib_dirs, &parsed.descend_path)?;

    render_session_to_file(
        &mut session,
        &parsed.output,
        &parsed.format,
        &parsed.palette,
        parsed.width,
        parsed.height,
        parsed.padding,
        parsed.grid,
    )?;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_render_cli_flags() -> Result<(), String> {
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
        assert!(parse_render_args(&["--unknown".into()]).is_err());
        assert!(parse_render_args(&[]).is_err());
        Ok(())
    }
}
