// SPDX-License-Identifier: GPL-3.0-or-later
//! `ferroschem-cli sim` subcommand for running `ngspice` simulations on
//! schematics (`.sch`/`.fsch`) or SPICE decks (`.cir`/`.spice`/`.sp`),
//! inspecting `.raw` files, computing measurements, and rendering SVG/PNG plots.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use ferroschem_engine::{NativeLibraryProvider, Session, base64};
use ferroschem_sim::{
    AcConfig, AcSweepKind, AnalysisConfig, AnalysisMode, CornerSpec, DcConfig, MAX_DECK_BYTES,
    NativeNgspiceBackend, RawLoadOptions, SimBackend, SimRequest, TranConfig, validate_corners,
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
    pub(crate) overlay_raws: Vec<PathBuf>,
    pub(crate) max_points: Option<usize>,
    pub(crate) signals_filter: Vec<String>,
    pub(crate) corners: Vec<CornerSpec>,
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
    let mut overlay_raws = Vec::new();
    let mut max_points: Option<usize> = None;
    let mut signals_filter = Vec::new();
    let mut corners = Vec::new();

    let mut i = 0;
    while i < args.len() {
        let Some(arg) = args.get(i) else {
            break;
        };
        match arg.as_str() {
            "--raw" => {
                raw_input = Some(PathBuf::from(next_val(args, &mut i, "--raw")?));
            }
            "--overlay-raw" => {
                overlay_raws.push(PathBuf::from(next_val(args, &mut i, "--overlay-raw")?));
            }
            "--max-points" => {
                let raw = next_val(args, &mut i, "--max-points")?;
                let parsed_pts = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid `--max-points` integer `{raw}`"))?;
                if parsed_pts == 0 {
                    return Err("`--max-points` must be >= 1".to_owned());
                }
                max_points = Some(parsed_pts);
            }
            "--signals" => {
                let raw = next_val(args, &mut i, "--signals")?;
                for tok in raw.split(',') {
                    let trimmed = tok.trim();
                    if !trimmed.is_empty() {
                        signals_filter.push(trimmed.to_owned());
                    }
                }
            }
            "--corner" => {
                let spec_str = next_val(args, &mut i, "--corner")?;
                corners.push(parse_corner_flag(&spec_str)?);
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
            "--no-currents" => {
                config.save_currents = false;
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
    if !corners.is_empty() && raw_input.is_some() {
        return Err("cannot pass both `--corner` and `--raw`".to_owned());
    }
    if !corners.is_empty() {
        validate_corners(&corners).map_err(|e| e.to_string())?;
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
        overlay_raws,
        max_points,
        signals_filter,
        corners,
    })
}

fn parse_corner_flag(raw: &str) -> Result<CornerSpec, String> {
    let mut parts = raw.splitn(3, ':');
    let name = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("invalid `--corner` `{raw}`: expected <name[:temp[:lib_sec]]>`"))?;
    let mut spec = CornerSpec::new(name);
    if let Some(temp_raw) = parts.next() {
        let t = temp_raw.trim();
        if !t.is_empty() {
            let temp_c = t
                .parse::<f64>()
                .map_err(|_| format!("invalid temperature `{t}` in `--corner {raw}`"))?;
            spec.temp_c = Some(temp_c);
        }
    }
    if let Some(sec_raw) = parts.next() {
        let s = sec_raw.trim();
        if !s.is_empty() {
            spec.lib_section = Some(s.to_owned());
        }
    }
    Ok(spec)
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
        let primary_corner = (!parsed.overlay_raws.is_empty()).then(|| stem_label(raw_path));
        let mut loaded = stream_raw_path(
            &mut session,
            raw_path,
            false,
            primary_corner,
            parsed.max_points,
            &parsed.signals_filter,
        )?;
        for ov_path in &parsed.overlay_raws {
            loaded = stream_raw_path(
                &mut session,
                ov_path,
                true,
                Some(stem_label(ov_path)),
                parsed.max_points,
                &parsed.signals_filter,
            )?;
        }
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
            crate::assets::load_project_files(
                &mut session,
                start_dir,
                parsed.rcfile.as_deref(),
                parsed.project.as_deref(),
                parsed.no_rcfile,
            )?;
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

        let backend = match &parsed.ngspice_bin {
            Some(bin) => NativeNgspiceBackend::with_binary(bin),
            None => NativeNgspiceBackend::default(),
        };
        let working_dir = input_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.display().to_string());

        if !parsed.corners.is_empty() {
            run_meta = Some(run_corners_and_write_outputs(
                &mut session,
                &backend,
                &parsed,
                &prep_map,
                working_dir,
            )?);
        } else {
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
            for ov_path in &parsed.overlay_raws {
                stream_raw_path(
                    &mut session,
                    ov_path,
                    true,
                    Some(stem_label(ov_path)),
                    parsed.max_points,
                    &parsed.signals_filter,
                )?;
            }

            run_meta = Some(json!({
                "simulator_version": sim_out.simulator_version,
                "duration_ms": sim_out.duration_ms,
                "exit_code": sim_out.exit_code,
                "analysis_summary": prepared.get("analysis_summary"),
                "diagnostics": prepared.get("diagnostics"),
                "plots": loaded.get("plots"),
            }));
        }
    }

    let mut measure_results = Vec::new();
    for sig_name in &parsed.measures {
        let (plot_sel, has_multi) = choose_measure_plot_with_compat(&session, sig_name);
        let mut meas_params = json!({ "signal": sig_name, "plot": plot_sel });
        if has_multi && let Some(obj) = meas_params.as_object_mut() {
            obj.insert("all_corners".to_owned(), json!(true));
        }
        let meas = session
            .execute("sim.measure", &meas_params)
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
        let (plot_sel, compat_plots) = choose_default_plot_with_compat(&session);
        let plot_signals: &[String] =
            if parsed.plot_signals.is_empty() && !parsed.measures.is_empty() {
                &parsed.measures
            } else {
                &parsed.plot_signals
            };
        let mut render_params = json!({
            "plot": plot_sel,
            "signals": plot_signals,
            "format": fmt,
            "theme": parsed.theme,
            "width": parsed.width,
            "height": parsed.height,
        });
        if compat_plots.len() > 1
            && let Some(obj) = render_params.as_object_mut()
        {
            obj.insert("plots".to_owned(), json!(compat_plots));
        }
        let rendered = session
            .execute("sim.plot.render", &render_params)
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

fn stem_label(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("corner")
        .to_owned()
}

fn stream_raw_path(
    session: &mut Session,
    path: &Path,
    append: bool,
    corner_label: Option<String>,
    max_points: Option<usize>,
    signals_filter: &[String],
) -> Result<Value, String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let reader = BufReader::with_capacity(64 * 1024, file);
    let mut opts = RawLoadOptions::streaming_default();
    opts.corner_label = corner_label;
    if let Some(m) = max_points {
        opts.max_points_per_signal = Some(m);
    }
    if !signals_filter.is_empty() {
        opts.signal_filter = Some(signals_filter.to_vec());
    }
    session
        .load_raw_reader(
            reader,
            &opts,
            append,
            Some(format!("Loaded {}", path.display())),
        )
        .map_err(|e| e.to_string())
}

fn choose_default_plot_with_compat(session: &Session) -> (Value, Vec<usize>) {
    let Some(ds) = session.sim_dataset() else {
        return (Value::Null, Vec::new());
    };
    let idx = ds
        .plots
        .iter()
        .position(|p| p.point_count() > 1)
        .unwrap_or(0);
    let compat = ds.compatible_plot_indices(idx);
    (json!(idx), compat)
}

fn choose_measure_plot_with_compat(session: &Session, signal: &str) -> (Value, bool) {
    let Some(ds) = session.sim_dataset() else {
        return (Value::Null, false);
    };
    let idx = ds
        .plots
        .iter()
        .position(|p| p.point_count() > 1 && p.signal_by_name(signal).is_some())
        .or_else(|| {
            ds.plots
                .iter()
                .position(|p| p.signal_by_name(signal).is_some())
        })
        .unwrap_or(0);
    let compat = ds.compatible_plot_indices(idx);
    (json!(idx), compat.len() > 1)
}

fn sanitize_corner_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut prev_underscore = true;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            if ch == '_' {
                if !prev_underscore {
                    out.push('_');
                    prev_underscore = true;
                }
            } else {
                out.push(ch);
                prev_underscore = false;
            }
        } else if !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "corner".to_owned()
    } else {
        out
    }
}

fn resolve_corner_output_path(
    base: &Path,
    corner_name: &str,
    corner_count: usize,
    default_ext: &str,
) -> PathBuf {
    let sanitized = sanitize_corner_filename(corner_name);
    let raw_str = base.to_string_lossy();
    let is_dir_target = base.is_dir() || raw_str.ends_with('/') || raw_str.ends_with('\\');
    if is_dir_target {
        return base.join(format!("{sanitized}.{default_ext}"));
    }
    if corner_count <= 1 {
        return base.to_path_buf();
    }
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("out");
    let ext = base
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or(default_ext);
    let file_name = if ext.is_empty() {
        format!("{stem}_{sanitized}")
    } else {
        format!("{stem}_{sanitized}.{ext}")
    };
    match base.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(file_name),
        _ => PathBuf::from(file_name),
    }
}

fn run_corners_and_write_outputs(
    session: &mut Session,
    backend: &NativeNgspiceBackend,
    parsed: &SimCliArgs,
    prep_map: &serde_json::Map<String, Value>,
    working_dir: Option<String>,
) -> Result<Value, String> {
    session
        .execute("sim.corners.set", &json!({ "corners": parsed.corners }))
        .map_err(|e| e.to_string())?;
    let corner_params = if prep_map.is_empty() {
        Value::Null
    } else {
        Value::Object(prep_map.clone())
    };
    let prepared = session
        .execute("sim.corners.prepare", &corner_params)
        .map_err(|e| e.to_string())?;
    let corners = prepared
        .get("corners")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing `corners` in sim.corners.prepare result".to_owned())?;
    let corner_count = corners.len();

    let mut corner_reports = Vec::with_capacity(corner_count);
    let mut combined_log = String::new();
    let mut total_plots = 0usize;
    let mut last_plots = Value::Array(Vec::new());

    for (idx, item) in corners.iter().enumerate() {
        let corner_name = item
            .get("corner")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `corner` name in sim.corners.prepare item".to_owned())?;
        let deck_text = item
            .get("deck")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing `deck` in sim.corners.prepare item".to_owned())?;
        let timeout_ms = item
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| parsed.config.effective_timeout_ms());
        let explicit_spiceinit = item
            .get("spiceinit")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);

        let deck_written = if let Some(deck_base) = &parsed.deck_out {
            let out_path = resolve_corner_output_path(deck_base, corner_name, corner_count, "cir");
            write_file_with_dirs(&out_path, deck_text.as_bytes())?;
            Some(out_path.display().to_string())
        } else {
            None
        };

        let req = SimRequest {
            deck: deck_text.to_owned(),
            timeout_ms,
            working_dir: working_dir.clone(),
            extra_files: Vec::new(),
            spiceinit: explicit_spiceinit,
        };
        let sim_out = backend.run(&req).map_err(|e| e.to_string())?;

        let raw_written = if let Some(raw_base) = &parsed.raw_out {
            let out_path = resolve_corner_output_path(raw_base, corner_name, corner_count, "raw");
            write_file_with_dirs(&out_path, &sim_out.raw_bytes)?;
            Some(out_path.display().to_string())
        } else {
            None
        };

        if !sim_out.log.trim().is_empty() {
            if !combined_log.is_empty() {
                combined_log.push('\n');
            }
            combined_log.push_str(&format!("=== Corner: {corner_name} ===\n{}", sim_out.log));
        }

        let mut load_map = serde_json::Map::new();
        load_map.insert(
            "raw_base64".to_owned(),
            Value::String(base64::encode(&sim_out.raw_bytes)),
        );
        load_map.insert("append".to_owned(), Value::Bool(idx > 0));
        load_map.insert("corner".to_owned(), Value::String(corner_name.to_owned()));
        if let Some(mp) = parsed.max_points {
            load_map.insert("max_points".to_owned(), json!(mp));
        }
        if !parsed.signals_filter.is_empty() {
            load_map.insert("signals".to_owned(), json!(parsed.signals_filter));
        }
        if idx + 1 == corner_count && !combined_log.is_empty() {
            load_map.insert("log".to_owned(), Value::String(combined_log.clone()));
        }

        let loaded = session
            .execute("sim.load_raw", &Value::Object(load_map))
            .map_err(|e| e.to_string())?;
        if let Some(plots_val) = loaded.get("plots") {
            let new_total = plots_val.as_array().map_or(total_plots, Vec::len);
            let corner_plots = new_total.saturating_sub(total_plots);
            total_plots = new_total;
            last_plots = plots_val.clone();

            let mut report = json!({
                "corner": corner_name,
                "duration_ms": sim_out.duration_ms,
                "plots": corner_plots,
                "simulator_version": sim_out.simulator_version,
            });
            if let Some(obj) = report.as_object_mut() {
                if let Some(path) = deck_written {
                    obj.insert("deck_out".to_owned(), Value::String(path));
                }
                if let Some(path) = raw_written {
                    obj.insert("raw_out".to_owned(), Value::String(path));
                }
            }
            corner_reports.push(report);
        } else {
            return Err("missing `plots` in sim.load_raw result".to_owned());
        }
    }

    for ov_path in &parsed.overlay_raws {
        stream_raw_path(
            session,
            ov_path,
            true,
            Some(stem_label(ov_path)),
            parsed.max_points,
            &parsed.signals_filter,
        )?;
    }

    Ok(json!({
        "backend": backend.name(),
        "analysis_summary": prepared.get("analysis_summary"),
        "diagnostics": prepared.get("diagnostics"),
        "corners": corner_reports,
        "stale": false,
        "plots": last_plots,
    }))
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

    #[test]
    fn parses_multi_corner_streaming_and_validates_corner_flags() -> Result<(), String> {
        let corners_parsed = parse_sim_args(&[
            "amp.cir".into(),
            "--corner".into(),
            "tt:27:tt".into(),
            "--corner".into(),
            "ff:-40:ff".into(),
            "--corner".into(),
            "ss:125:ss".into(),
            "--plot".into(),
            "corners.svg".into(),
            "--measure".into(),
            "v(out)".into(),
            "--json".into(),
        ])?;
        assert_eq!(corners_parsed.corners.len(), 3);
        assert_eq!(corners_parsed.corners[0].name, "tt");
        assert_eq!(corners_parsed.corners[0].temp_c, Some(27.0));
        assert_eq!(corners_parsed.corners[0].lib_section.as_deref(), Some("tt"));
        assert_eq!(corners_parsed.corners[1].name, "ff");
        assert_eq!(corners_parsed.corners[1].temp_c, Some(-40.0));
        assert_eq!(corners_parsed.corners[1].lib_section.as_deref(), Some("ff"));
        assert_eq!(corners_parsed.corners[2].name, "ss");
        assert_eq!(corners_parsed.corners[2].temp_c, Some(125.0));
        assert_eq!(corners_parsed.corners[2].lib_section.as_deref(), Some("ss"));

        let stream_parsed = parse_sim_args(&[
            "--raw".into(),
            "tt.raw".into(),
            "--max-points".into(),
            "16".into(),
            "--signals".into(),
            "v(out), i(r1)".into(),
            "--overlay-raw".into(),
            "ff.raw".into(),
            "--plot".into(),
            "overlay.svg".into(),
            "--measure".into(),
            "v(out)".into(),
            "--json".into(),
        ])?;
        assert_eq!(stream_parsed.raw_input, Some(PathBuf::from("tt.raw")));
        assert_eq!(stream_parsed.max_points, Some(16));
        assert_eq!(
            stream_parsed.signals_filter,
            vec!["v(out)".to_owned(), "i(r1)".to_owned()]
        );
        assert_eq!(stream_parsed.overlay_raws, vec![PathBuf::from("ff.raw")]);

        // Reject combining `--corner` and `--raw`, `--max-points 0`, and invalid corners.
        assert!(
            parse_sim_args(&[
                "--raw".into(),
                "tt.raw".into(),
                "--corner".into(),
                "tt:27:tt".into(),
            ])
            .is_err()
        );
        assert!(
            parse_sim_args(&[
                "--raw".into(),
                "tt.raw".into(),
                "--max-points".into(),
                "0".into()
            ])
            .is_err()
        );
        assert!(
            parse_sim_args(&["amp.cir".into(), "--corner".into(), "tt:abc:tt".into()]).is_err()
        );
        assert!(
            parse_sim_args(&["amp.cir".into(), "--corner".into(), "tt:-500:tt".into()]).is_err()
        );
        Ok(())
    }

    #[test]
    fn sanitizes_corner_names_and_resolves_corner_output_paths() {
        assert_eq!(sanitize_corner_filename("../../etc/passwd"), "etc_passwd");
        assert_eq!(sanitize_corner_filename("tt; !whoami"), "tt_whoami");
        assert_eq!(sanitize_corner_filename(""), "corner");
        assert_eq!(sanitize_corner_filename("tt-27C_fast"), "tt-27C_fast");

        let dir_target = Path::new("/tmp/corner_out/");
        assert_eq!(
            resolve_corner_output_path(dir_target, "tt:27", 3, "raw"),
            PathBuf::from("/tmp/corner_out/tt_27.raw")
        );

        let single_file = Path::new("/tmp/single.cir");
        assert_eq!(
            resolve_corner_output_path(single_file, "tt", 1, "cir"),
            PathBuf::from("/tmp/single.cir")
        );

        let multi_file = Path::new("/tmp/decks/run.cir");
        assert_eq!(
            resolve_corner_output_path(multi_file, "ff_high", 3, "cir"),
            PathBuf::from("/tmp/decks/run_ff_high.cir")
        );
    }
}
