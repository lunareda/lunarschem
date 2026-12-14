// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared parts of the validation pass: a small schematic writer for a block and analog parts,
//! the run through FerroSchem, and the same circuit run by hand with ngspice's own scripts and
//! a hand-written deck.

use ferroschem_engine::Session;
use ferroschem_hdl::Simulator;
use ferroschem_hdl::native::native_backends;
use ferroschem_sim::{NativeNgspiceBackend, parse_raw_bytes};

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

pub type TestResult = Result<(), Box<dyn std::error::Error>>;
pub type Error = Box<dyn std::error::Error>;

/// One analog part: a two-pin symbol, its properties and the nets on its `p` and `m` pins.
pub struct Part {
    pub symbol: &'static str,
    pub props: String,
    pub p: String,
    pub m: String,
}

pub fn part(symbol: &'static str, props: &str, p: &str, m: &str) -> Part {
    Part {
        symbol,
        props: props.to_owned(),
        p: p.to_owned(),
        m: m.to_owned(),
    }
}

/// A design to validate: one Verilog module as a block, its pins' nets, the analog parts, the
/// transient settings, and the hand-written deck body (everything but the block's model line).
pub struct Design {
    pub module: &'static str,
    pub file: &'static str,
    pub source: &'static str,
    pub block_nets: Vec<(&'static str, &'static str)>,
    pub parts: Vec<Part>,
    pub step: &'static str,
    pub stop: &'static str,
    pub max_step: Option<&'static str>,
    /// Start the transient from zero instead of an operating point, for circuits that have none.
    pub uic: bool,
    pub hand_deck: String,
    /// For a Verilator build, a block line of `hand_deck` and what it becomes when its nodes
    /// follow Verilator's generated port headers, which is the order that route binds in.
    pub verilator_line: Option<(&'static str, &'static str)>,
}

/// Both runs of one design, as `.raw` bytes.
pub struct Runs {
    pub ferroschem: Vec<u8>,
    pub by_hand: Vec<u8>,
}

/// One real signal of a transient run.
pub struct Trace {
    pub xs: Vec<f64>,
    pub ys: Vec<f64>,
}

fn files(design: &Design) -> Value {
    json!([{ "path": format!("rtl/{}", design.file), "text": design.source }])
}

fn pin(symbol: &Value, name: &str) -> Result<(f64, f64), String> {
    symbol["pins"]
        .as_array()
        .and_then(|pins| pins.iter().find(|p| p["name"] == name))
        .and_then(|p| Some((p["at"][0].as_f64()?, p["at"][1].as_f64()?)))
        .ok_or_else(|| format!("no pin {name} in {symbol}"))
}

/// The schematic: parts in a row, each pin given its net by a short labelled wire, and the
/// block to the right with a labelled wire on every pin.
pub fn session_for(design: &Design) -> Result<Session, Error> {
    let mut s = Session::new();
    s.set_hdl_backends(native_backends());
    let block = s.execute(
        "hdl.symbol.generate",
        &json!({ "files": files(design), "module": design.module }),
    )?;
    let mut text = String::from("v {xschem version=3.4.8}\n");
    let bx = 4000.0;
    text.push_str(&format!(
        "C {{{}.fsym}} {bx} 0 0 0 {{name=U1}}\n",
        design.module
    ));
    for (pin_name, net) in &design.block_nets {
        let (px, py) = pin(&block, pin_name)?;
        let dx = if px <= 0.0 { -40.0 } else { 40.0 };
        text.push_str(&format!(
            "N {} {py} {} {py} {{lab={net}}}\n",
            px + bx,
            px + bx + dx
        ));
    }
    for (i, p) in design.parts.iter().enumerate() {
        let x = i as f64 * 100.0;
        text.push_str(&format!("C {{{}}} {x} 0 0 0 {{{}}}\n", p.symbol, p.props));
        text.push_str(&format!("N {x} -30 {x} -60 {{lab={}}}\n", p.p));
        text.push_str(&format!("N {x} 30 {x} 60 {{lab={}}}\n", p.m));
    }
    s.execute(
        "doc.load",
        &json!({ "name": format!("{}_top.sch", design.module), "text": text }),
    )?;
    s.execute(
        "sim.config.set",
        &json!({ "mode": "tran", "tran": {
            "step": design.step, "stop": design.stop, "max_step": design.max_step,
            "uic": design.uic,
        } }),
    )?;
    Ok(s)
}

/// The netlist FerroSchem writes for the design, with its converters.
pub fn netlist(design: &Design) -> Result<Value, Error> {
    let mut s = session_for(design)?;
    Ok(s.execute("sim.prepare", &json!({ "hdl_files": files(design) }))?)
}

/// Why the live runs cannot happen here, if they cannot.
pub fn skip_reason() -> Option<String> {
    if NativeNgspiceBackend::default().probe_version().is_err() {
        return Some("ngspice is not installed".into());
    }
    let ok = native_backends()
        .into_iter()
        .filter(|b| matches!(b.simulator(), Simulator::Icarus | Simulator::Verilator))
        .any(|b| b.cosim_support().is_ok());
    (!ok).then(|| "no Verilog simulator here can build blocks".into())
}

fn ngspice_program() -> PathBuf {
    std::env::var_os("NGSPICE_BIN").map_or_else(|| PathBuf::from("ngspice"), PathBuf::from)
}

/// The run through FerroSchem: netlist, converters, block build and ngspice.
fn run_ferroschem(design: &Design) -> Result<(Vec<u8>, Simulator), Error> {
    let mut s = session_for(design)?;
    s.set_sim_backend(Some(Box::new(NativeNgspiceBackend::default())));
    let out = s.execute("sim.run", &json!({ "hdl_files": files(design) }))?;
    let simulator = match out["digital_blocks"][0]["simulator"].as_str() {
        Some("icarus") => Simulator::Icarus,
        Some("verilator") => Simulator::Verilator,
        other => return Err(format!("unexpected simulator {other:?}: {out}").into()),
    };
    let raw = s
        .sim_last_raw_bytes()
        .ok_or("no .raw from the run")?
        .to_vec();
    Ok((raw, simulator))
}

fn run_tool(cmd: &mut Command, what: &str) -> Result<(), Error> {
    let out = cmd.output()?;
    if !out.status.success() {
        return Err(format!(
            "{what} failed: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    Ok(())
}

/// Build the block by hand the way ngspice's manual describes, and return its model line.
fn hand_model(design: &Design, simulator: Simulator, dir: &Path) -> Result<String, Error> {
    let src = dir.join(design.file);
    std::fs::write(&src, design.source)?;
    match simulator {
        Simulator::Verilator => {
            run_tool(
                Command::new(ngspice_program())
                    .current_dir(dir)
                    .args(["-b", "vlnggen", "--", "--timescale", "1ns/1ps"])
                    .arg(&src),
                "vlnggen",
            )?;
            let lib = dir.join(format!("{}.so", design.module));
            Ok(format!(
                ".model dut d_cosim simulation=\"{}\"",
                lib.display()
            ))
        }
        Simulator::Icarus => {
            let vvp = dir.join(format!("{}.vvp", design.module));
            // Without a default unit Icarus counts in seconds and the block's outputs never
            // move, so the hand route sets the same 1 ns that FerroSchem supplies.
            let unit = dir.join("unit.cf");
            std::fs::write(&unit, "+timescale+1ns/1ps\n")?;
            run_tool(
                Command::new("iverilog")
                    .arg("-c")
                    .arg(&unit)
                    .arg("-o")
                    .arg(&vvp)
                    .arg(&src),
                "iverilog",
            )?;
            let ngspice = which(&ngspice_program()).ok_or("ngspice not on PATH")?;
            let lib = ngspice
                .parent()
                .and_then(Path::parent)
                .map(|root| root.join("lib/ngspice/ivlng.so"))
                .ok_or("no ngspice library folder")?;
            Ok(format!(
                ".model dut d_cosim simulation=\"{}\" sim_args=[\"{}\"]",
                lib.display(),
                vvp.display()
            ))
        }
        Simulator::Ghdl => Err("GHDL is not part of this pass".into()),
    }
}

fn which(program: &Path) -> Option<PathBuf> {
    if program.is_absolute() {
        return Some(program.to_path_buf());
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(program))
            .find(|p| p.is_file())
    })
}

/// The same circuit by hand: the block built by ngspice's own route, a hand-written deck with
/// its converters, and ngspice run from the command line.
fn run_by_hand(design: &Design, simulator: Simulator) -> Result<Vec<u8>, Error> {
    let dir = std::env::temp_dir().join(format!(
        "ferroschem-validation-{}-{}",
        design.module,
        std::process::id()
    ));
    std::fs::create_dir_all(&dir)?;
    let result = run_in(design, simulator, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn run_in(design: &Design, simulator: Simulator, dir: &Path) -> Result<Vec<u8>, Error> {
    let model = hand_model(design, simulator, dir)?;
    let hand_deck = match (simulator, design.verilator_line) {
        (Simulator::Verilator, Some((from, to))) => design.hand_deck.replace(from, to),
        _ => design.hand_deck.clone(),
    };
    // `-r` with a `.tran` line runs the circuit twice, and the second start of a block sees
    // nothing; `run` and `write` in a control section run it once.
    let deck = format!("{hand_deck}\n{model}\n.control\nrun\nwrite hand.raw\n.endc\n.end\n");
    let deck_path = dir.join("hand.cir");
    let raw_path = dir.join("hand.raw");
    std::fs::write(&deck_path, deck)?;
    run_tool(
        Command::new(ngspice_program())
            .current_dir(dir)
            .arg("-b")
            .arg(&deck_path),
        "ngspice",
    )?;
    Ok(std::fs::read(&raw_path)?)
}

/// Run the design both ways; `None` when the tools are missing here.
pub fn run_both(design: &Design) -> Result<Option<Runs>, Error> {
    if let Some(reason) = skip_reason() {
        ferroschem_hdl::native::skip_live_check(&reason, false)?;
        return Ok(None);
    }
    let (ferroschem, simulator) = run_ferroschem(design)?;
    eprintln!("{} built with {simulator:?}", design.module);
    let by_hand = run_by_hand(design, simulator)?;
    Ok(Some(Runs {
        ferroschem,
        by_hand,
    }))
}

/// The real signal `name` of the first plot in `raw`.
pub fn trace(raw: &[u8], name: &str) -> Result<Trace, Error> {
    let data = parse_raw_bytes(raw)?;
    let plot = data.plots.first().ok_or("no plot")?;
    let xs = plot.x_values().ok_or("no time axis")?;
    let (_, sig) = plot
        .signal_by_name(name)
        .ok_or_else(|| format!("no signal {name}"))?;
    let ys = (0..xs.len()).filter_map(|i| sig.data.real_at(i)).collect();
    Ok(Trace { xs, ys })
}

impl Trace {
    /// The value at `t`, read straight between the samples on either side.
    pub fn at(&self, t: f64) -> f64 {
        let i = self.xs.partition_point(|&x| x < t);
        match (
            i.checked_sub(1)
                .and_then(|j| self.xs.get(j).zip(self.ys.get(j))),
            self.xs.get(i).zip(self.ys.get(i)),
        ) {
            (Some((&x0, &y0)), Some((&x1, &y1))) if x1 > x0 => {
                y0 + (t - x0) / (x1 - x0) * (y1 - y0)
            }
            (_, Some((_, &y))) | (Some((_, &y)), None) => y,
            (None, None) => f64::NAN,
        }
    }

    /// Times at which the trace rises through `level` between `from` and `to`.
    pub fn rising_edges(&self, level: f64, from: f64, to: f64) -> Vec<f64> {
        let mut edges = Vec::new();
        for (x, y) in self.xs.windows(2).zip(self.ys.windows(2)) {
            let (&[x0, x1], &[y0, y1]) = (x, y) else {
                continue;
            };
            if y0 < level && y1 >= level && x1 >= from && x0 <= to {
                edges.push(x0 + (level - y0) / (y1 - y0) * (x1 - x0));
            }
        }
        edges
    }
}

impl Runs {
    /// Both runs' `signal`, FerroSchem's first.
    pub fn traces(&self, signal: &str) -> Result<(Trace, Trace), Error> {
        Ok((
            trace(&self.ferroschem, signal)?,
            trace(&self.by_hand, signal)?,
        ))
    }

    /// The two runs agree on `signal` within `tol` at `points` times spread from `from` to `to`.
    pub fn assert_agree(
        &self,
        signal: &str,
        from: f64,
        to: f64,
        points: usize,
        tol: f64,
    ) -> Result<(), Error> {
        let (a, b) = self.traces(signal)?;
        let steps = points.max(2) - 1;
        let mut worst = (0.0_f64, from);
        for i in 0..=steps {
            let t = from + (to - from) * i as f64 / steps as f64;
            let diff = (a.at(t) - b.at(t)).abs();
            if diff > worst.0 || diff.is_nan() {
                worst = (diff, t);
            }
        }
        eprintln!(
            "{signal}: largest difference {:.3e} at {:.3e} s",
            worst.0, worst.1
        );
        if worst.0.is_nan() || worst.0 > tol {
            return Err(format!(
                "{signal} differs by {} at {} s between FerroSchem and the hand run",
                worst.0, worst.1
            )
            .into());
        }
        Ok(())
    }
}

/// The mean of a trace over `[from, to]`, weighting each sample by the time it covers.
pub fn mean(trace: &Trace, from: f64, to: f64, points: usize) -> f64 {
    let n = points.max(1);
    (0..n)
        .map(|i| trace.at(from + (to - from) * (i as f64 + 0.5) / n as f64))
        .sum::<f64>()
        / n as f64
}

/// The one-way route: the testbench run on its own, then the analog circuit with the block's
/// recorded outputs replayed as sources. `None` when the tools are missing.
pub fn run_one_way(
    design: &Design,
    testbench: (&str, &str),
    top: &str,
    scope: &str,
) -> Result<Option<(Vec<u8>, String)>, Error> {
    if let Some(reason) = skip_reason() {
        eprintln!("skipped: {reason}");
        return Ok(None);
    }
    let mut s = session_for(design)?;
    s.set_sim_backend(Some(Box::new(NativeNgspiceBackend::default())));
    let (tb_file, tb_source) = testbench;
    let sources = json!([
        { "path": format!("rtl/{}", design.file), "text": design.source },
        { "path": format!("tb/{tb_file}"), "text": tb_source },
    ]);
    let run = s.execute("hdl.sim.run", &json!({ "files": sources, "top": top }))?;
    if run["ok"] != true {
        return Err(format!("the testbench run failed: {run}").into());
    }
    let one_way = json!({ "one_way": { "scope": scope } });
    let deck = s.execute("sim.prepare", &one_way)?["deck"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    s.execute("sim.run", &one_way)?;
    let raw = s
        .sim_last_raw_bytes()
        .ok_or("no .raw from the run")?
        .to_vec();
    Ok(Some((raw, deck)))
}
