// SPDX-License-Identifier: GPL-3.0-or-later
//! A Verilog block inside an analog run: the netlist gets converters where the block
//! meets analog nets, `sim.prepare` lists the block to build, and `sim.run` builds it,
//! runs it with ngspice and brings back its digital waveform. The run skips when
//! ngspice or a simulator that can build blocks is missing.

use std::sync::atomic::AtomicBool;

use lunarschem_engine::{Session, build_cosim_deck};
use lunarschem_hdl::native::{native_backends, skip_live_check};
use lunarschem_hdl::{CosimJob, HdlFile, HdlLanguage, HdlRequest, Simulator};
use lunarschem_sim::measure::parse_meas_results;
use lunarschem_sim::{NativeNgspiceBackend, SimBackend, SimRequest, parse_raw_bytes};
use serde_json::{Value, json};

const COUNTER_V: &str = include_str!("../../hdl/tests/fixtures/counter.v");
const COUNTER_VHD: &str = include_str!("../../hdl/tests/fixtures/counter.vhd");

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn files() -> Value {
    json!([{ "path": "rtl/counter.v", "text": COUNTER_V }])
}

fn vhdl_files() -> Value {
    json!([{ "path": "rtl/counter.vhd", "text": COUNTER_VHD }])
}

fn pin(symbol: &Value, name: &str) -> Result<(f64, f64), String> {
    symbol["pins"]
        .as_array()
        .and_then(|pins| pins.iter().find(|p| p["name"] == name))
        .and_then(|p| Some((p["at"][0].as_f64()?, p["at"][1].as_f64()?)))
        .ok_or_else(|| format!("no pin {name} in {symbol}"))
}

/// Three sources drive a counter block; bit 0 of its output also feeds a resistor.
fn mixed_session() -> Result<Session, Box<dyn std::error::Error>> {
    mixed_session_with(&files())
}

fn mixed_session_with(files: &Value) -> Result<Session, Box<dyn std::error::Error>> {
    let mut s = Session::new();
    s.set_hdl_backends(native_backends());
    let counter = s.execute(
        "hdl.symbol.generate",
        &json!({ "files": files, "module": "counter" }),
    )?;
    let mut text = String::from(
        "v {xschem version=3.4.8}\n\
         C {counter.lsym} 400 0 0 0 {name=U1}\n\
         C {devices/vsource.sym} 0 0 0 0 {name=Vclk value=\"PULSE(0 1.8 2n 0.1n 0.1n 5n 10n)\"}\n\
         C {devices/vsource.sym} 100 0 0 0 {name=Vrst value=\"PULSE(1.8 0 12n 0.1n 0.1n 1 2)\"}\n\
         C {devices/vsource.sym} 200 0 0 0 {name=Ven value=1.8}\n\
         C {devices/res.sym} 800 0 0 0 {name=R1 value=1k}\n\
         C {devices/code_shown.sym} 0 300 0 0 {name=S1 only_toplevel=false \
         value=\".meas tran qmax max v(q[0])\"}\n",
    );
    for (x, net) in [(0.0, "clk"), (100.0, "rst"), (200.0, "en")] {
        let (px, py) = pin(&counter, net)?;
        text.push_str(&format!("N {x} -30 {} {py} {{lab={net}}}\n", px + 400.0));
        text.push_str(&format!("N {x} 30 {x} 60 {{lab=0}}\n"));
    }
    let (qx, qy) = pin(&counter, "q[3:0]")?;
    text.push_str(&format!(
        "N {} {qy} {} {qy} {{lab=q[3:0]}}\n",
        qx + 400.0,
        qx + 460.0
    ));
    text.push_str("N 800 -30 800 -60 {lab=q[0]}\nN 800 30 800 60 {lab=0}\n");
    s.execute(
        "doc.load",
        &json!({ "name": "mixed_top.sch", "text": text }),
    )?;
    s.execute(
        "sim.config.set",
        &json!({ "mode": "tran", "tran": { "step": "0.1n", "stop": "120n" } }),
    )?;
    Ok(s)
}

#[test]
fn the_netlist_adds_converters_and_prepare_lists_the_block() -> TestResult {
    let mut s = mixed_session()?;
    let out = s.execute("sim.prepare", &json!({ "hdl_files": files() }))?;
    let deck = out["deck"].as_str().unwrap_or("");
    assert!(
        deck.contains("d_cosim simulation=\"lunar-cosim:counter\""),
        "{deck}"
    );
    assert!(deck.contains("adc_bridge"), "{deck}");
    assert!(deck.contains("dac_bridge"), "{deck}");
    assert!(
        deck.contains("AU1 [clk_d rst_d en_d] [q_3 q_2 q_1 q_0_d]"),
        "{deck}"
    );
    let cosim = &out["cosim"];
    let jobs = cosim["jobs"].as_array().map_or(0, Vec::len);
    assert_eq!(jobs, 1, "{cosim}");
    assert_eq!(cosim["jobs"][0]["module"], "counter");
    // What the app has open counts, with the headers and without a file on the disk.
    let edited = format!("// not saved\n{COUNTER_V}");
    let open = |path: &str, text: &str| lunarschem_hdl::HdlFile {
        path: path.into(),
        text: text.into(),
    };
    s.lend_sources(vec![
        open("rtl/counter.v", &edited),
        open("rtl/defs.vh", "// x\n"),
    ]);
    let out = s.execute("sim.prepare", &json!({}))?;
    let staged = &out["cosim"]["jobs"][0]["request"]["files"];
    assert_eq!(staged[0]["text"], json!(edited));
    assert_eq!(staged[1]["path"], "rtl/defs.vh");
    s.lend_sources(Vec::new());
    // A schematic opened on its own finds the Verilog file beside it.
    let folder = std::env::temp_dir().join(format!("lunarschem-beside-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("rtl"))?;
    std::fs::write(folder.join("rtl/counter.v"), COUNTER_V)?;
    let alone = s.execute(
        "sim.prepare",
        &json!({ "working_dir": folder.to_string_lossy() }),
    );
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(alone?["cosim"]["jobs"].as_array().map_or(0, Vec::len), 1);
    Ok(())
}

#[test]
fn project_connect_rules_set_the_converter_levels() -> TestResult {
    let mut s = mixed_session()?;
    s.execute(
        "project.config.load_toml",
        &json!({ "text": "[digital.families.io33]\nsupply = 3.3\n\n\
[[digital.connect_rules]]\nname = \"clocks\"\nfamily = \"io33\"\nnets = [\"clk\"]\ndirection = \"in\"\n" }),
    )?;
    let out = s.execute("sim.prepare", &json!({ "hdl_files": files() }))?;
    let deck = out["deck"].as_str().unwrap_or("");
    assert!(deck.contains("lunar_adc_io33 adc_bridge"), "{deck}");
    let bridges = out["cosim"]["bridges"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let clk = bridges.iter().find(|b| b["net"] == "clk");
    assert_eq!(
        clk.map(|b| b["rule"].clone()),
        Some(json!("clocks")),
        "{bridges:?}"
    );
    assert_eq!(clk.map(|b| b["family"].clone()), Some(json!("io33")));
    let rst = bridges.iter().find(|b| b["net"] == "rst");
    assert_eq!(
        rst.map(|b| b["rule"].clone()),
        Some(json!("")),
        "{bridges:?}"
    );
    Ok(())
}

#[test]
fn a_deck_naming_a_library_it_did_not_build_is_refused() {
    let backend = NativeNgspiceBackend::default();
    let req = SimRequest::new(
        "* t\nA1 [a] [b] null m\n.model m d_cosim simulation=\"/tmp/evil.so\"\n.tran 1n 2n\n.end\n",
    );
    let err = backend.run(&req).err().map(|e| e.to_string());
    assert!(err.is_some_and(|e| e.contains("refused")));
}

/// Run the mixed counter with `files`, built by one of `simulators`; `None` when it cannot run
/// here, with the reason printed.
fn live_counter(
    files: &Value,
    simulators: &[Simulator],
    required: bool,
) -> Result<Option<Value>, Box<dyn std::error::Error>> {
    let ngspice = NativeNgspiceBackend::default();
    if ngspice.probe_version().is_err() {
        skip_live_check("ngspice is not installed", required)?;
        return Ok(None);
    }
    let reasons: Vec<String> = native_backends()
        .into_iter()
        .filter(|b| simulators.contains(&b.simulator()))
        .filter_map(|b| b.cosim_support().err().map(|e| e.to_string()))
        .collect();
    if reasons.len() >= simulators.len() {
        skip_live_check(&reasons.join("; "), required)?;
        return Ok(None);
    }
    let mut s = mixed_session_with(files)?;
    s.set_sim_backend(Some(Box::new(ngspice)));
    let out = s.execute("sim.run", &json!({ "hdl_files": files }))?;
    assert_eq!(out["digital_blocks"][0]["module"], "counter", "{out}");
    eprintln!("built with {}", out["digital_blocks"][0]["simulator"]);
    assert!(out["digital_traces"].as_u64().unwrap_or(0) >= 7, "{out}");
    Ok(Some(out))
}

/// The counter counts: each bit changes half as often as the one below it.
fn assert_counts(out: &Value) {
    let traces = out["plots"][0]["digital"][0]["traces"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let changes = |name: &str| {
        traces
            .iter()
            .find(|t| t["name"] == name)
            .and_then(|t| t["changes"].as_u64())
            .unwrap_or(0)
    };
    assert!(changes("q[0]") >= 8, "{traces:?}");
    assert!(changes("q[0]") > changes("q[1]") && changes("q[1]") > changes("q[2]"));
    assert!(changes("clk") > changes("q[0]"));
}

#[test]
fn a_mixed_run_brings_back_the_counter_waveform() -> TestResult {
    if let Some(out) = live_counter(&files(), &[Simulator::Icarus, Simulator::Verilator], false)? {
        assert_counts(&out);
        // A second run after the recorded one would measure a block that cannot start again.
        let log = out["log"].as_str().unwrap_or_default();
        let qmax = parse_meas_results(log).get("qmax").copied().flatten();
        assert!(qmax.is_some_and(|v| v > 1.7), "{qmax:?}\n{log}");
        assert_eq!(log.matches("Measurements for").count(), 1, "{log}");
    }
    Ok(())
}

/// The VHDL block is built with GHDL's LLVM back end, its helper library is passed to the model,
/// and the counter counts. Few machines have the tools (GHDL 5 with LLVM, clang, ngspice 44 or
/// later), so the test only runs when asked for, and then a missing tool fails it.
#[test]
#[ignore = "needs GHDL 5 with LLVM, clang and ngspice 44 or later; run with --ignored"]
fn a_vhdl_counter_runs_inside_an_analog_run() -> TestResult {
    if let Some(out) = live_counter(&vhdl_files(), &[Simulator::Ghdl], true)? {
        assert_eq!(out["digital_blocks"][0]["simulator"], "ghdl", "{out}");
        let traces = out["plots"][0]["digital"][0]["traces"]
            .as_array()
            .map_or(0, Vec::len);
        assert!(traces >= 7, "{out}");
        assert_counts(&out);
    }
    Ok(())
}

const PICK_V: &str =
    "module pick(input a, input b, input s, output y); assign y = s ? b : a; endmodule\n";
const TURN_V: &str = "module turn(input a, output y); assign y = ~a; endmodule\n";

/// Three blocks, two of them of one module with their inputs swapped. `a`, `b` and `s` take all their
/// combinations.
const THREE_BLOCKS: &str = "* three blocks
Va a 0 pulse(0 1.8 5n 0.1n 0.1n 4.9n 10n)
Vb b 0 pulse(0 1.8 10n 0.1n 0.1n 9.9n 20n)
Vs s 0 pulse(0 1.8 20n 0.1n 0.1n 19.9n 40n)
Ain [a b s] [ad bd sd] in
.model in adc_bridge(in_low=0.9 in_high=0.9)
* lunar-cosim-ports pick in=a:1,b:1,s:1 out=y:1 inout=
AU1 [ad bd sd] [y1d] null lunar_cosim_pick
.model lunar_cosim_pick d_cosim simulation=\"lunar-cosim:pick\"
* lunar-cosim-ports turn in=a:1 out=y:1 inout=
AU2 [sd] [y2d] null lunar_cosim_turn
.model lunar_cosim_turn d_cosim simulation=\"lunar-cosim:turn\"
* lunar-cosim-ports pick in=a:1,b:1,s:1 out=y:1 inout=
AU3 [bd ad sd] [y3d] null lunar_cosim_pick
Aout [y1d y2d y3d] [y1 y2 y3] out
.model out dac_bridge(out_low=0 out_high=1.8 t_rise=0.1n t_fall=0.1n)
R1 y1 0 1k
R2 y2 0 1k
R3 y3 0 1k
.tran 0.1n 80n
.end
";

/// Blocks that shared their number or their library crashed the run, or ended it as if all was well
/// with wrong outputs, so every point is compared with the logic.
#[test]
fn several_blocks_of_a_run_each_have_the_right_output() -> TestResult {
    let ngspice = NativeNgspiceBackend::default();
    let backends = native_backends();
    let verilator = backends
        .iter()
        .find(|b| b.simulator() == Simulator::Verilator)
        .ok_or("no Verilator backend")?;
    if let Some(reason) = ngspice
        .probe_version()
        .err()
        .map(|e| e.to_string())
        .or_else(|| verilator.cosim_support().err().map(|e| e.to_string()))
    {
        skip_live_check(&reason, false)?;
        return Ok(());
    }
    let job = |module: &str, text: &str| {
        let path = format!("{module}.v");
        let mut request = HdlRequest::new(Simulator::Verilator);
        request.top = Some(module.into());
        request.sources = vec![path.clone()];
        request.files = vec![HdlFile {
            path,
            text: text.into(),
        }];
        CosimJob {
            module: module.into(),
            language: HdlLanguage::Verilog,
            request,
            simulator_set: true,
        }
    };
    let jobs = [job("pick", PICK_V), job("turn", TURN_V)];
    let stop = AtomicBool::new(false);
    let (deck, cosim, _) = build_cosim_deck(&backends, THREE_BLOCKS, &jobs, &[], &stop)?;
    let mut request = SimRequest::new(deck);
    request.cosim = cosim;
    let data = parse_raw_bytes(&ngspice.run(&request)?.raw_bytes)?;
    let plot = data.plots.first().ok_or("no plot")?;
    let times = plot.x_values().ok_or("no time axis")?;
    let level = |name: &str, i: usize| -> Result<bool, String> {
        let (_, signal) = plot.signal_by_name(name).ok_or(format!("no {name}"))?;
        Ok(signal.data.real_at(i).ok_or(format!("{name} is short"))? > 0.9)
    };
    let (mut compared, mut seen) = (0, [[false; 2]; 3]);
    for (i, t) in times.iter().enumerate() {
        // Every input changes at a multiple of 5 ns, and the outputs follow 1 ns later for the
        // converter, 1 ns for the block and the length of the edges.
        if (t * 1e9) % 5.0 < 2.5 {
            continue;
        }
        let (a, b, s) = (level("v(a)", i)?, level("v(b)", i)?, level("v(s)", i)?);
        let right = [if s { b } else { a }, !s, if s { a } else { b }];
        for (n, right) in right.into_iter().enumerate() {
            let name = format!("v(y{})", n + 1);
            assert_eq!(level(&name, i)?, right, "{name} at {t:e} s");
            seen[n][usize::from(right)] = true;
        }
        compared += 1;
    }
    assert!(compared > 100, "{compared} points");
    assert_eq!(seen, [[true; 2]; 3]);

    let vector = THREE_BLOCKS.replace("AU1 ", "AU1[1:0] ");
    let refused = build_cosim_deck(&backends, &vector, &jobs, &[], &stop);
    assert!(refused.is_err_and(|e| e.to_string().contains("vector of blocks")));
    Ok(())
}
