// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli sim` subcommand for running `ngspice` simulations on
//! schematics (`.sch`/`.fsch`) or SPICE decks (`.cir`/`.spice`/`.sp`),
//! inspecting `.raw` files, computing measurements, and rendering SVG/PNG plots.

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use ferroschem_engine::{NativeLibraryProvider, Session, base64};
use ferroschem_sim::{
    AcConfig, AcSweepKind, AnalysisConfig, AnalysisMode, DcConfig, MAX_DECK_BYTES, MAX_RAW_BYTES,
    NativeNgspiceBackend, SimBackend, SimRequest, TranConfig,
};
use serde_json::{Value, json};

use crate::assets::{
    autoload_hierarchy_for_netlist, infer_render_format, open_session_from_file_with_project,
    read_bounded_utf8, write_file_with_dirs,
};
use crate::print_usage;

pub(crate) struct SimCliArgs {
    pub(crate) input: Option<PathBuf>,
    pub(crate) raw_input: Option<PathBuf>,
    pub(crate) lib_dirs: Vec<PathBuf>,
    pub(crate) descend_path: Vec<String>,
    pub(crate) rcfile: Option<PathBuf>,
    pub(crate) project: Option<PathBuf>,
    pub(crate) no_rcfile: bool,
    pub(crate) spiceinit: Option<PathBuf>,
    pub(crate) config: AnalysisConfig,
    pub(crate) deck_out: Option<PathBuf>,
    pub(crate) raw_out: Option<PathBuf>,
    pub(crate) plot_out: Option<PathBuf>,
    pub(crate) plot_signals: Vec<String>,
    pub(crate) theme: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) measures: Vec<String>,
    pub(crate) op_summary: bool,
    pub(crate) ngspice_bin: Option<PathBuf>,
    pub(crate) json_output: bool,
}

fn next_val(args: &[String], idx: &mut usize, flag: &str) -> Result<String, String> {
    *idx += 1;
    args.get(*idx)
        .cloned()
        .ok_or_else(|| format!("missing value after `{flag}`"))
}

pub(crate) fn parse_sim_args(args: &[String]) -> Result<SimCliArgs, String> {
    let mut input: Option<PathBuf> = None;
    let mut raw_input: Option<PathBuf> = None;
    let mut lib_dirs = Vec::new();
    let mut descend_path = Vec::new();
    let mut rcfile: Option<PathBuf> = None;
    let mut project: Option<PathBuf> = None;
    let mut no_rcfile = false;
    let mut spiceinit: Option<PathBuf> = None;
    let mut config = AnalysisConfig::default();
    let mut deck_out: Option<PathBuf> = None;
    let mut raw_out: Option<PathBuf> = None;
    let mut plot_out: Option<PathBuf> = None;
    let mut plot_signals = Vec::new();
    let mut theme = "dark".to_owned();
    let mut width: u32 = 800;
    let mut height: u32 = 500;
    let mut measures = Vec::new();
    let mut op_summary = false;
    let mut ngspice_bin: Option<PathBuf> = None;
    let mut json_output = false;

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "--raw" => {
                raw_input = Some(PathBuf::from(next_val(args, &mut i, "--raw")?));
            }
            "--lib" => {
                lib_dirs.push(PathBuf::from(next_val(args, &mut i, "--lib")?));
            }
            "--descend" => {
                descend_path.push(next_val(args, &mut i, "--descend")?);
            }
            "--rcfile" => {
                rcfile = Some(PathBuf::from(next_val(args, &mut i, "--rcfile")?));
            }
            "--project" => {
                project = Some(PathBuf::from(next_val(args, &mut i, "--project")?));
            }
            "--no-rcfile" => {
                no_rcfile = true;
            }
            "--spiceinit" => {
                spiceinit = Some(PathBuf::from(next_val(args, &mut i, "--spiceinit")?));
            }
            "--op" => {
                config.mode = AnalysisMode::Op;
            }
            "--tran" => {
                let step = next_val(args, &mut i, "--tran <step>")?;
                let stop = next_val(args, &mut i, "--tran <stop>")?;
                let start = match args.get(i + 1) {
                    Some(tok) if !tok.starts_with('-') => {
                        i += 1;
                        Some(tok.clone())
                    }
                    _ => None,
                };
                config.mode = AnalysisMode::Tran;
                config.tran = Some(TranConfig {
                    step,
                    stop,
                    start,
                    max_step: None,
                    uic: false,
                });
            }
            "--ac" => {
                let sweep_str = next_val(args, &mut i, "--ac <dec|oct|lin>")?;
                let sweep = match sweep_str.to_ascii_lowercase().as_str() {
                    "dec" => AcSweepKind::Dec,
                    "oct" => AcSweepKind::Oct,
                    "lin" => AcSweepKind::Lin,
                    _ => return Err(format!("invalid AC sweep `{sweep_str}` (dec|oct|lin)")),
                };
                let pts_str = next_val(args, &mut i, "--ac <points>")?;
                let points = pts_str
                    .parse::<u32>()
                    .map_err(|_| format!("invalid AC points `{pts_str}`"))?;
                let f_start = next_val(args, &mut i, "--ac <f_start>")?;
                let f_stop = next_val(args, &mut i, "--ac <f_stop>")?;
                config.mode = AnalysisMode::Ac;
                config.ac = Some(AcConfig {
                    sweep,
                    points,
                    f_start,
                    f_stop,
                });
            }
            "--dc" => {
                let source = next_val(args, &mut i, "--dc <source>")?;
                let start = next_val(args, &mut i, "--dc <start>")?;
                let stop = next_val(args, &mut i, "--dc <stop>")?;
                let step = next_val(args, &mut i, "--dc <step>")?;
                config.mode = AnalysisMode::Dc;
                config.dc = Some(DcConfig {
                    source,
                    start,
                    stop,
                    step,
                });
            }
            "--timeout" => {
                let secs_str = next_val(args, &mut i, "--timeout")?;
                let secs = secs_str
                    .parse::<u64>()
                    .map_err(|_| format!("invalid `--timeout` seconds `{secs_str}`"))?;
                config.timeout_ms = Some(secs.saturating_mul(1_000));
            }
            "--ngspice" => {
                ngspice_bin = Some(PathBuf::from(next_val(args, &mut i, "--ngspice")?));
            }
            "--deck-out" => {
                deck_out = Some(PathBuf::from(next_val(args, &mut i, "--deck-out")?));
            }
            "--raw-out" => {
                raw_out = Some(PathBuf::from(next_val(args, &mut i, "--raw-out")?));
            }
            "--plot" => {
                plot_out = Some(PathBuf::from(next_val(args, &mut i, "--plot")?));
            }
            "--signal" => {
                plot_signals.push(next_val(args, &mut i, "--signal")?);
            }
            "--theme" => {
                theme = next_val(args, &mut i, "--theme")?;
            }
            "--width" => {
                let w = next_val(args, &mut i, "--width")?;
                width = w
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--width` `{w}`"))?;
            }
            "--height" => {
                let h = next_val(args, &mut i, "--height")?;
                height = h
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--height` `{h}`"))?;
            }
            "--measure" => {
                measures.push(next_val(args, &mut i, "--measure")?);
            }
            "--op-summary" => {
                op_summary = true;
            }
            "--json" => {
                json_output = true;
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

    if input.is_none() && raw_input.is_none() {
        return Err("provide <input> (.sch/.fsch/.cir) or `--raw <file>`".to_owned());
    }
    if input.is_some() && raw_input.is_some() {
        return Err("cannot pass both <input> and `--raw`".to_owned());
    }
    config.validate().map_err(|e| e.to_string())?;

    Ok(SimCliArgs {
        input,
        raw_input,
        lib_dirs,
        descend_path,
        rcfile,
        project,
        no_rcfile,
        spiceinit,
        config,
        deck_out,
        raw_out,
        plot_out,
        plot_signals,
        theme,
        width,
        height,
        measures,
        op_summary,
        ngspice_bin,
        json_output,
    })
}

fn is_spice_deck_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("cir")
                || ext.eq_ignore_ascii_case("spice")
                || ext.eq_ignore_ascii_case("sp")
                || ext.eq_ignore_ascii_case("net")
        })
}

pub(crate) fn run_sim(args: &[String]) -> Result<(), String> {
    let parsed = parse_sim_args(args)?;
    let mut session = Session::new();

    let cfg_val = serde_json::to_value(&parsed.config).map_err(|e| e.to_string())?;

    let mut run_meta: Option<Value> = None;

    if let Some(raw_path) = &parsed.raw_input {
        session.set_library_provider(Some(std::sync::Arc::new(NativeLibraryProvider::discover(
            &parsed.lib_dirs,
        ))));
        session
            .execute("sim.config.set", &cfg_val)
            .map_err(|e| e.to_string())?;
        let raw_bytes = read_bounded_bytes(raw_path, MAX_RAW_BYTES)?;
        let raw_b64 = base64::encode(&raw_bytes);
        let loaded = session
            .execute("sim.load_raw", &json!({ "raw_base64": raw_b64 }))
            .map_err(|e| e.to_string())?;
        run_meta = Some(loaded);
    } else if let Some(input_path) = &parsed.input {
        let direct_deck = if is_spice_deck_path(input_path) {
            session.set_library_provider(Some(std::sync::Arc::new(
                NativeLibraryProvider::discover(&parsed.lib_dirs),
            )));
            session
                .execute("sim.config.set", &cfg_val)
                .map_err(|e| e.to_string())?;
            let start_dir = input_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            session
                .discover_and_load_project_files(
                    start_dir,
                    parsed.rcfile.as_deref(),
                    parsed.project.as_deref(),
                    parsed.no_rcfile,
                )
                .map_err(|e| e.to_string())?;
            let file = File::open(input_path)
                .map_err(|e| format!("failed to open {}: {e}", input_path.display()))?;
            Some(read_bounded_utf8(file, MAX_DECK_BYTES as u64)?)
        } else {
            let (loaded_session, search_dirs, mut loaded_files) =
                open_session_from_file_with_project(
                    input_path,
                    &parsed.lib_dirs,
                    &parsed.descend_path,
                    parsed.rcfile.as_deref(),
                    parsed.project.as_deref(),
                    parsed.no_rcfile,
                )?;
            session = loaded_session;
            session
                .execute("sim.config.set", &cfg_val)
                .map_err(|e| e.to_string())?;
            autoload_hierarchy_for_netlist(&mut session, &search_dirs, &mut loaded_files)?;
            None
        };

        let mut prep_map = serde_json::Map::new();
        if let Some(deck) = &direct_deck {
            prep_map.insert("deck".to_owned(), Value::String(deck.clone()));
        }
        if let Some(sp_path) = &parsed.spiceinit {
            prep_map.insert(
                "spiceinit".to_owned(),
                Value::String(sp_path.to_string_lossy().into_owned()),
            );
        }
        let prep_params = if prep_map.is_empty() {
            Value::Null
        } else {
            Value::Object(prep_map)
        };
        let prepared = session
            .execute("sim.prepare", &prep_params)
            .map_err(|e| e.to_string())?;
        let deck_text = prepared
            .get("deck")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `deck` in sim.prepare result".to_owned())?
            .to_owned();

        if let Some(deck_out) = &parsed.deck_out {
            write_file_with_dirs(deck_out, deck_text.as_bytes())?;
        }

        let explicit_spiceinit = prepared
            .get("spiceinit")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);

        let backend = match &parsed.ngspice_bin {
            Some(bin) => NativeNgspiceBackend::with_binary(bin),
            None => NativeNgspiceBackend::default(),
        };
        let working_dir = input_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.display().to_string());

        let req = SimRequest {
            deck: deck_text,
            timeout_ms: parsed.config.effective_timeout_ms(),
            working_dir,
            extra_files: Vec::new(),
            spiceinit: explicit_spiceinit,
        };
        let sim_out = backend.run(&req).map_err(|e| e.to_string())?;

        if let Some(raw_out) = &parsed.raw_out {
            write_file_with_dirs(raw_out, &sim_out.raw_bytes)?;
        }

        let raw_b64 = base64::encode(&sim_out.raw_bytes);
        let loaded = session
            .execute(
                "sim.load_raw",
                &json!({ "raw_base64": raw_b64, "log": sim_out.log }),
            )
            .map_err(|e| e.to_string())?;

        run_meta = Some(json!({
            "simulator_version": sim_out.simulator_version,
            "duration_ms": sim_out.duration_ms,
            "exit_code": sim_out.exit_code,
            "analysis_summary": prepared.get("analysis_summary"),
            "diagnostics": prepared.get("diagnostics"),
            "plots": loaded.get("plots"),
        }));
    }

    let mut measure_results = Vec::new();
    for sig_name in &parsed.measures {
        let plot_sel = choose_measure_plot(&session, sig_name);
        let meas = session
            .execute(
                "sim.measure",
                &json!({ "signal": sig_name, "plot": plot_sel }),
            )
            .map_err(|e| e.to_string())?;
        measure_results.push(meas);
    }

    let op_res = if parsed.op_summary {
        Some(
            session
                .execute("sim.op.summary", &Value::Null)
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };

    let plot_info = if let Some(plot_path) = &parsed.plot_out {
        let fmt = infer_render_format(plot_path);
        let plot_sel = choose_default_plot(&session);
        let rendered = session
            .execute(
                "sim.plot.render",
                &json!({
                    "plot": plot_sel,
                    "signals": parsed.plot_signals,
                    "format": fmt,
                    "theme": parsed.theme,
                    "width": parsed.width,
                    "height": parsed.height,
                }),
            )
            .map_err(|e| e.to_string())?;
        if fmt == "png" {
            let b64 = rendered
                .get("png_base64")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing `png_base64`".to_owned())?;
            let bytes = base64::decode(b64)?;
            write_file_with_dirs(plot_path, &bytes)?;
        } else {
            let svg = rendered
                .get("svg")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing `svg`".to_owned())?;
            write_file_with_dirs(plot_path, svg.as_bytes())?;
        }
        Some(json!({
            "path": plot_path.display().to_string(),
            "format": fmt,
            "plot_name": rendered.get("plot_name"),
            "width": parsed.width,
            "height": parsed.height,
        }))
    } else {
        None
    };

    let signals = session
        .execute("sim.signals", &Value::Null)
        .map_err(|e| e.to_string())?;

    if parsed.json_output {
        let out = json!({
            "run": run_meta,
            "signals": signals,
            "measurements": measure_results,
            "op_summary": op_res,
            "plot": plot_info,
        });
        let pretty = serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?;
        println!("{pretty}");
    } else {
        if let Some(meta) = &run_meta {
            let ver = meta
                .get("simulator_version")
                .and_then(Value::as_str)
                .unwrap_or("ngspice");
            if let Some(dur) = meta.get("duration_ms").and_then(Value::as_u64) {
                println!("simulated via {ver} in {dur} ms");
            }
        }
        if let Some(plots) = signals.get("plots").and_then(Value::as_array) {
            for p in plots {
                let name = p.get("plot_name").and_then(Value::as_str).unwrap_or("plot");
                let pts = p.get("point_count").and_then(Value::as_u64).unwrap_or(0);
                println!("  plot: {name} ({pts} points)");
            }
        }
        if let Some(pinfo) = &plot_info {
            println!(
                "wrote plot {}",
                pinfo.get("path").and_then(Value::as_str).unwrap_or("")
            );
        }
    }
    Ok(())
}

fn choose_default_plot(session: &Session) -> Value {
    let Some(ds) = session.sim_dataset() else {
        return Value::Null;
    };
    if let Some((idx, _)) = ds
        .plots
        .iter()
        .enumerate()
        .find(|(_, p)| p.point_count() > 1)
    {
        return json!(idx);
    }
    json!(0)
}

fn choose_measure_plot(session: &Session, signal: &str) -> Value {
    let Some(ds) = session.sim_dataset() else {
        return Value::Null;
    };
    if let Some((idx, _)) = ds
        .plots
        .iter()
        .enumerate()
        .find(|(_, p)| p.point_count() > 1 && p.signal_by_name(signal).is_some())
    {
        return json!(idx);
    }
    if let Some((idx, _)) = ds
        .plots
        .iter()
        .enumerate()
        .find(|(_, p)| p.signal_by_name(signal).is_some())
    {
        return json!(idx);
    }
    json!(0)
}

fn read_bounded_bytes(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let cap = u64::try_from(max_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut buf = Vec::new();
    file.take(cap)
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "{} exceeds maximum size ({max_bytes} bytes)",
            path.display()
        ));
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sim_cli_flags_for_ac_tran_and_raw() -> Result<(), String> {
        let ac = parse_sim_args(&[
            "rc.cir".into(),
            "--ac".into(),
            "dec".into(),
            "20".into(),
            "10".into(),
            "10Meg".into(),
            "--plot".into(),
            "bode.png".into(),
            "--measure".into(),
            "v(out)".into(),
            "--json".into(),
        ])?;
        assert_eq!(ac.config.mode, AnalysisMode::Ac);
        assert_eq!(ac.width, 800);
        assert!(ac.json_output);

        let raw = parse_sim_args(&["--raw".into(), "out.raw".into(), "--op-summary".into()])?;
        assert_eq!(raw.raw_input, Some(PathBuf::from("out.raw")));
        assert!(raw.op_summary);

        assert!(parse_sim_args(&["a.cir".into(), "--raw".into(), "b.raw".into()]).is_err());
        assert!(parse_sim_args(&[]).is_err());
        Ok(())
    }
}
