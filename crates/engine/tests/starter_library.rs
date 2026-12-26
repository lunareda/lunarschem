// SPDX-License-Identifier: GPL-3.0-or-later
//! Starter library against the numbers its data-sheet classes promise: each
//! model passes its own test circuit, device curves land on typical values, and
//! classic reference circuits (active filter, amplifier bandwidth, audio stage,
//! oscillator, buck converter, linear regulators) behave as their textbook
//! formulas say. Skipped when no simulator is installed.
use lunarschem_engine::{Session, builtin_fundamentals, starter_model_text};
use lunarschem_sim::{NativeNgspiceBackend, SimBackend, SimRequest};
use serde_json::json;

type R = Result<(), Box<dyn std::error::Error>>;

fn backend() -> Option<NativeNgspiceBackend> {
    let b = NativeNgspiceBackend::default();
    b.probe_version().is_ok().then_some(b)
}

/// Traces of one run: the sweep axis and each saved vector (magnitude for AC).
struct Run {
    x: Vec<f64>,
    traces: Vec<(String, Vec<f64>)>,
}

impl Run {
    fn trace(&self, name: &str) -> Result<&[f64], String> {
        // Branch currents come back as `i(v1)` or `v1#branch`.
        let branch = name
            .strip_prefix("i(")
            .and_then(|r| r.strip_suffix(')'))
            .map(|r| format!("{r}#branch"));
        self.traces
            .iter()
            .find(|(n, _)| {
                n.eq_ignore_ascii_case(name)
                    || branch.as_ref().is_some_and(|b| n.eq_ignore_ascii_case(b))
            })
            .map(|(_, v)| v.as_slice())
            .ok_or_else(|| format!("`{name}` not saved"))
    }

    /// Value of `name` at sweep point `at`, read between samples.
    fn at(&self, name: &str, at: f64) -> Result<f64, String> {
        let y = self.trace(name)?;
        for i in 1..self.x.len().min(y.len()) {
            let (x0, x1) = (self.x[i - 1], self.x[i]);
            if (x0..=x1).contains(&at) {
                let t = if x1 > x0 { (at - x0) / (x1 - x0) } else { 0.0 };
                return Ok(y[i - 1] + t * (y[i] - y[i - 1]));
            }
        }
        Err(format!("{at} is outside the sweep"))
    }

    /// Sweep points where `name` crosses `level` going up (`rising`) or down.
    fn crossings(&self, name: &str, level: f64, rising: bool) -> Result<Vec<f64>, String> {
        let y = self.trace(name)?;
        let mut out = Vec::new();
        for i in 1..self.x.len().min(y.len()) {
            let (a, b) = (y[i - 1] - level, y[i] - level);
            let crosses = if rising {
                a < 0.0 && b >= 0.0
            } else {
                a > 0.0 && b <= 0.0
            };
            if crosses {
                let t = a / (a - b);
                out.push(self.x[i - 1] + t * (self.x[i] - self.x[i - 1]));
            }
        }
        Ok(out)
    }

    fn window(&self, name: &str, from: f64, to: f64) -> Result<Vec<f64>, String> {
        let y = self.trace(name)?;
        Ok(self
            .x
            .iter()
            .zip(y)
            .filter(|(x, _)| (from..=to).contains(*x))
            .map(|(_, v)| *v)
            .collect())
    }

    fn max(&self, name: &str, from: f64, to: f64) -> Result<f64, String> {
        Ok(self
            .window(name, from, to)?
            .into_iter()
            .fold(f64::NEG_INFINITY, f64::max))
    }

    fn min(&self, name: &str, from: f64, to: f64) -> Result<f64, String> {
        Ok(self
            .window(name, from, to)?
            .into_iter()
            .fold(f64::INFINITY, f64::min))
    }

    /// Time average of `name` from `from` to `to`.
    fn avg(&self, name: &str, from: f64, to: f64) -> Result<f64, String> {
        let y = self.trace(name)?;
        let (mut area, mut span) = (0.0, 0.0);
        for i in 1..self.x.len().min(y.len()) {
            let (x0, x1) = (self.x[i - 1].max(from), self.x[i].min(to));
            if x1 > x0 {
                area += (x1 - x0) * (y[i - 1] + y[i]) / 2.0;
                span += x1 - x0;
            }
        }
        if span > 0.0 {
            Ok(area / span)
        } else {
            Err("empty window".into())
        }
    }
}

/// Run `circuit` with the starter models.
fn run(
    b: &NativeNgspiceBackend,
    title: &str,
    circuit: &str,
) -> Result<Run, Box<dyn std::error::Error>> {
    let deck = format!("* {title}\n{}\n{circuit}\n.end\n", starter_model_text());
    let out = b.run(&SimRequest::new(deck))?;
    let ds = lunarschem_sim::parse_raw_bytes(&out.raw_bytes)?;
    let plot = ds.plots.first().ok_or("no plot")?;
    let x = plot.x_values().ok_or("no sweep axis")?;
    let traces = plot
        .signals
        .iter()
        .map(|sig| {
            let values = (0..sig.data.len())
                .filter_map(|i| {
                    if sig.data.is_complex() {
                        sig.data.complex_at(i).map(|c| c.magnitude())
                    } else {
                        sig.data.real_at(i)
                    }
                })
                .collect();
            (sig.name.clone(), values)
        })
        .collect();
    Ok(Run { x, traces })
}

fn within(name: &str, v: f64, lo: f64, hi: f64) -> R {
    assert!(
        (lo..=hi).contains(&v),
        "{name} = {v}, expected {lo} to {hi}"
    );
    Ok(())
}

#[test]
fn every_starter_model_passes_its_test_circuit() -> R {
    let Some(b) = backend() else {
        return Ok(());
    };
    let mut s = Session::new();
    s.set_sim_backend(Some(Box::new(b)));
    for entry in &builtin_fundamentals().starter_entries {
        let r = s.execute(
            "model.validate",
            &json!({ "text": starter_model_text(), "file_name": "starter.lib", "entry": entry.name }),
        )?;
        assert_eq!(r["verdict"]["passed"], json!(true), "{}: {r:#}", entry.name);
    }
    Ok(())
}

#[test]
fn diodes_and_transistors_match_typical_data_sheet_values() -> R {
    let Some(b) = backend() else {
        return Ok(());
    };
    let found = run(
        &b,
        "device curves",
        "VX x 0 0
I1 0 a1 10m
D1 a1 0 GEN_1N4148
I2 0 a2 1
D2 a2 0 GEN_1N4007
I3 0 a3 1
D3 a3 0 GEN_1N5819
I4 0 k4 5m
D4 0 k4 GEN_ZENER_5V1
VC5 c5 0 1
IB5 0 b5 50u
Q5 c5 b5 0 GEN_2N3904
VC6 c6 0 -1
IB6 b6 0 50u
Q6 c6 b6 0 GEN_2N3906
VG7 g7 0 10
ID7 0 d7 0.5
M7 d7 g7 0 GEN_2N7002
ID8 0 d8 250u
M8 d8 d8 0 GEN_2N7002
VG9 g9 0 10
ID9 0 d9 15
M9 d9 g9 0 GEN_NMOS_100V
VG10 g10 0 -10
ID10 d10 0 0.1
M10 d10 g10 0 GEN_PMOS_50V
.save v(a1) v(a2) v(a3) v(k4) i(vc5) i(vc6) v(d7) v(d8) v(d9) v(d10)
.dc VX 0 1 0.5",
    )?;
    // Forward drops: small-signal at 10 mA, rectifier and Schottky at 1 A.
    within("1N4148 class at 10 mA", found.at("v(a1)", 0.5)?, 0.65, 0.85)?;
    within("1N4007 class at 1 A", found.at("v(a2)", 0.5)?, 0.85, 1.1)?;
    within("1N5819 class at 1 A", found.at("v(a3)", 0.5)?, 0.35, 0.6)?;
    within("zener at 5 mA", found.at("v(k4)", 0.5)?, 4.95, 5.25)?;
    // Current gain at 10 mA lies in the 100 to 300 band; 50 uA of base drive.
    let hfe_npn = -found.at("i(vc5)", 0.5)? / 50e-6;
    let hfe_pnp = found.at("i(vc6)", 0.5)? / 50e-6;
    assert!((100.0..=300.0).contains(&hfe_npn), "NPN gain {hfe_npn}");
    assert!((100.0..=300.0).contains(&hfe_pnp), "PNP gain {hfe_pnp}");
    // On-resistance at 10 V of gate drive, threshold at 250 uA.
    let r_small = found.at("v(d7)", 0.5)? / 0.5;
    let r_power = found.at("v(d9)", 0.5)? / 15.0;
    let r_p = -found.at("v(d10)", 0.5)? / 0.1;
    assert!(
        (1.0..=4.0).contains(&r_small),
        "small N on-resistance {r_small}"
    );
    assert!(
        (0.03..=0.077).contains(&r_power),
        "power N on-resistance {r_power}"
    );
    assert!((2.0..=10.0).contains(&r_p), "small P on-resistance {r_p}");
    within("small N threshold", found.at("v(d8)", 0.5)?, 1.0, 2.5)?;
    Ok(())
}

#[test]
fn active_filter_and_amplifier_bandwidth_follow_their_formulas() -> R {
    let Some(b) = backend() else {
        return Ok(());
    };
    // Unity-gain Sallen-Key low-pass, Butterworth at 1 kHz: f = 1 / (2 pi R sqrt(C1 C2)).
    let filter = run(
        &b,
        "sallen-key",
        "VCC vcc 0 15
VEE vee 0 -15
VIN in 0 DC 0 AC 1
R1 in a 10k
R2 a b 10k
C1 a out 22.5n
C2 b 0 11.25n
XU1 b out vcc vee out GEN_OPAMP_741
.save v(out)
.ac dec 100 10 100k",
    )?;
    within(
        "filter pass-band gain",
        filter.at("v(out)", 10.0)?,
        0.99,
        1.01,
    )?;
    let corner = filter.crossings("v(out)", std::f64::consts::FRAC_1_SQRT_2, false)?;
    within(
        "filter corner",
        corner.first().copied().unwrap_or(0.0),
        950.0,
        1050.0,
    )?;
    // Second order: a decade past the corner is 40 dB down.
    within(
        "filter gain at 10 kHz",
        filter.at("v(out)", 10e3)?,
        0.008,
        0.012,
    )?;

    // Inverting gain of 10: bandwidth is the gain-bandwidth (10 MHz) over the
    // noise gain of 11.
    let amp = run(
        &b,
        "inverting",
        "VCC vcc 0 2.5
VEE vee 0 -2.5
VIN in 0 DC 0 AC 1
RI in m 1k
RF m out 10k
RL out 0 10k
XU1 0 m vcc vee out GEN_OPAMP_RRIO
.save v(out)
.ac dec 100 10 100Meg",
    )?;
    within("amplifier gain", amp.at("v(out)", 100.0)?, 9.95, 10.05)?;
    let corner = amp.crossings("v(out)", 10.0 * std::f64::consts::FRAC_1_SQRT_2, false)?;
    within(
        "amplifier bandwidth",
        corner.first().copied().unwrap_or(0.0),
        0.8e6,
        1.0e6,
    )?;
    Ok(())
}

#[test]
fn audio_stage_and_wien_oscillator_work() -> R {
    let Some(b) = backend() else {
        return Ok(());
    };
    // Gain-of-11 stage with a diode-biased push-pull output into 100 ohm.
    let audio = run(
        &b,
        "audio stage",
        "VCC vcc 0 15
VEE vee 0 -15
VIN in 0 DC 0 SIN(0 0.5 1k)
XU1 in m vcc vee oa GEN_OPAMP_JFET
R1 vcc b1 4.7k
D1 b1 oa GEN_1N4148
D2 oa b2 GEN_1N4148
R2 b2 vee 4.7k
Q1 vcc b1 e1 GEN_2N3904
Q2 vee b2 e2 GEN_2N3906
RE1 e1 out 2.2
RE2 e2 out 2.2
RL out 0 100
RF out m 10k
RG m 0 1k
.save v(out)
.tran 2u 5m",
    )?;
    within("audio peak", audio.max("v(out)", 3e-3, 5e-3)?, 5.39, 5.61)?;
    within(
        "audio trough",
        audio.min("v(out)", 3e-3, 5e-3)?,
        -5.61,
        -5.39,
    )?;

    // Wien bridge with diode amplitude control: f = 1 / (2 pi R C) = 1591.5 Hz.
    let osc = run(
        &b,
        "wien bridge",
        "VCC vcc 0 15
VEE vee 0 -15
XU1 p m vcc vee out GEN_OPAMP_JFET
RS out s 10k
CS s p 10n
RP p 0 10k
CP p 0 10n IC=0.1
RG m 0 10k
RF1 out x 18k
RF2 x m 10k
DA x m GEN_1N4148
DB m x GEN_1N4148
.save v(out)
.tran 1u 40m uic",
    )?;
    let rises = osc.crossings("v(out)", 0.0, true)?;
    let (t1, t2) = (
        rises.get(29).copied().ok_or("too few cycles")?,
        rises.get(49).copied().ok_or("too few cycles")?,
    );
    let freq = 20.0 / (t2 - t1);
    assert!((1512.0..=1671.0).contains(&freq), "oscillates at {freq} Hz");
    // The diodes hold the amplitude well inside the rails.
    within(
        "oscillator amplitude",
        osc.max("v(out)", 30e-3, 40e-3)?,
        3.0,
        13.0,
    )?;
    Ok(())
}

#[test]
fn buck_converter_and_linear_regulators_hold_their_outputs() -> R {
    let Some(b) = backend() else {
        return Ok(());
    };
    // 12 V buck at 50 % duty, 100 kHz: about half the input less the diode share.
    let buck = run(
        &b,
        "buck",
        "VIN vin 0 12
VDRV g sw PULSE(0 10 0 20n 20n 4.98u 10u)
M1 vin g sw GEN_NMOS_100V
D1 0 sw GEN_1N5819
L1 sw out 100u
C1 out 0 47u
RL out 0 10
.save v(out)
.tran 50n 4m",
    )?;
    within("buck output", buck.avg("v(out)", 3e-3, 4e-3)?, 5.4, 6.0)?;
    let ripple = buck.max("v(out)", 3e-3, 4e-3)? - buck.min("v(out)", 3e-3, 4e-3)?;
    assert!(ripple < 0.05, "ripple {ripple} V");

    // Adjustable regulator with 240/720 ohm: 1.25 V * 4 + 50 uA * 720 ohm = 5.036 V,
    // the same at 8 V and 15 V in. Fixed 5 V part. Current limit into 1 ohm.
    // Shunt reference with a 10k/10k divider: 2 * 2.495 V + 2 uA * 10 k = 5.01 V.
    let regs = run(
        &b,
        "regulators",
        "VIN vin 0 PWL(0 8 1m 8 1.01m 15 2m 15)
X1 vin adj o1 GEN_REG_ADJ
R1 o1 adj 240
R2 adj 0 720
RL1 o1 0 100
C1 o1 0 10u
X2 vin 0 o2 GEN_REG_5V
RL2 o2 0 50
X3 vin adj3 o3 GEN_REG_ADJ
R31 o3 adj3 240
R32 adj3 0 720
RL3 o3 0 1
VS s 0 15
RS s k 1k
X4 k 0 r GEN_REF_SHUNT
RA k r 10k
RB r 0 10k
.save v(o1) v(o2) v(o3) v(k)
.tran 10u 2m",
    )?;
    let (vo_8, vo_15) = (regs.at("v(o1)", 0.9e-3)?, regs.at("v(o1)", 1.9e-3)?);
    within("adjustable regulator", vo_8, 4.98, 5.09)?;
    let line = (vo_15 - vo_8).abs();
    assert!(line < 0.01, "line regulation {line} V");
    within("fixed regulator", regs.at("v(o2)", 1.9e-3)?, 4.9, 5.1)?;
    within(
        "current limit into 1 ohm",
        regs.at("v(o3)", 1.9e-3)?,
        1.3,
        1.7,
    )?;
    within("shunt reference", regs.at("v(k)", 1.9e-3)?, 4.95, 5.07)?;
    Ok(())
}

#[test]
fn starter_mosfet_schematic_simulates_both_models_together() -> R {
    let Some(b) = backend() else {
        return Ok(());
    };
    let mut s = Session::new();
    s.set_sim_backend(Some(Box::new(b)));
    // Complementary push-pull/inverter with starter N and P MOSFETs on one schematic.
    // Starter PMOS pin order is d (at 20,30), g (-20,0), s (20,-30); NMOS is d (20,-30), g (-20,0), s (20,30).
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/vsource.sym", "pos": [-100.0, 0.0], "name": "Vdd", "props": { "value": "5" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/gnd.sym", "pos": [-100.0, 30.0], "name": "g1" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [-100.0, -30.0], "name": "l1", "props": { "lab": "VDD" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/vsource.sym", "pos": [-40.0, 0.0], "name": "Vin", "props": { "value": "5" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/gnd.sym", "pos": [-40.0, 30.0], "name": "g2" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [-40.0, -30.0], "name": "l2", "props": { "lab": "VIN" } }),
    )?;
    // PMOS at (100, -40): s=(120,-70), g=(80,-40), d=(120,-10)
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "starter/GEN_PMOS_50V.sym", "pos": [100.0, -40.0], "name": "M1" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [120.0, -70.0], "name": "l3", "props": { "lab": "VDD" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [80.0, -40.0], "name": "l4", "props": { "lab": "VIN" } }),
    )?;
    // NMOS at (100, 40): d=(120,10), g=(80,40), s=(120,70)
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "starter/GEN_2N7002.sym", "pos": [100.0, 40.0], "name": "M2" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [80.0, 40.0], "name": "l5", "props": { "lab": "VIN" } }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/gnd.sym", "pos": [120.0, 70.0], "name": "g3" }),
    )?;
    s.execute(
        "sch.wire.add",
        &json!({ "a": [120.0, -10.0], "b": [120.0, 10.0], "lab": "VOUT" }),
    )?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/lab_pin.sym", "pos": [120.0, 0.0], "name": "l6", "props": { "lab": "VOUT" } }),
    )?;

    let res = s.execute("sim.run", &json!({ "config": { "mode": "op" } }))?;
    assert_eq!(res["exit_code"], json!(0), "{res:#}");
    let op = s.execute("sim.op.summary", &json!({}))?;
    let vout = op["node_voltages"]
        .as_array()
        .and_then(|nodes| {
            nodes.iter().find(|n| {
                n["name"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("v(vout)"))
            })
        })
        .and_then(|n| n["value"].as_f64())
        .ok_or_else(|| format!("missing v(vout) in {op:#}"))?;
    assert!(vout < 0.05, "expected low output for VIN=5V, got {vout}");
    Ok(())
}

#[test]
fn new_starter_parts_characterize_leds_zeners_jfet_regulators_comparator_and_555() -> R {
    let Some(b) = backend() else {
        return Ok(());
    };

    // 1. LEDs, Zeners, N-JFET, 3.3V LDO, -5V regulator, and 393 comparator.
    let r = run(
        &b,
        "new_starter_dc",
        "
V5 v5 0 5
Dled v5 nled GEN_LED_RED
Rled nled 0 330
Dz 0 nz GEN_ZENER_3V3
Rz v5 nz 330
J1 jd 0 0 GEN_JFET_N
Rd v5 jd 200
X33 v5 0 out33 GEN_REG_3V3
R33 out33 0 100
Vn5 vn5 0 -8
Xn5 vn5 0 outn5 GEN_REG_NEG5V
Rn5 outn5 0 100
Vref nref 0 2.0
Vin nin 0 3.0
Xcmp nin nref v5 0 cmpout GEN_COMP_393
Rcmp v5 cmpout 2.2k
.op
",
    )?;
    let vled = r.trace("v(v5)")?[0] - r.trace("v(nled)")?[0];
    let vz = r.trace("v(nz)")?[0];
    let id_jfet = (5.0 - r.trace("v(jd)")?[0]) / 200.0;
    let v33 = r.trace("v(out33)")?[0];
    let vn5 = r.trace("v(outn5)")?[0];
    let vcmp = r.trace("v(cmpout)")?[0];
    assert!(vled > 1.5 && vled < 2.1, "LED Vf = {vled}");
    assert!(vz > 3.1 && vz < 3.6, "3.3V Zener = {vz}");
    assert!(id_jfet > 4e-3 && id_jfet < 15e-3, "JFET Idss = {id_jfet}");
    assert!((v33 - 3.3).abs() < 0.05, "3.3V LDO = {v33}");
    assert!((vn5 + 5.0).abs() < 0.05, "-5V reg = {vn5}");
    assert!(vcmp > 4.9, "393 open-collector high = {vcmp}");

    // 2. 555 astable oscillator: Ra=10k, Rb=10k, C=10n -> f ≈ 1.44 / (30k * 10n) = 4.8 kHz (T ≈ 208 us).
    let astable = run(
        &b,
        "timer_555_astable",
        "
Vcc vcc 0 5
Ra vcc disch 10k
Rb disch thres 10k
Ccap thres 0 10n
X555 0 thres out vcc ctrl thres disch vcc GEN_TIMER_555
.tran 5u 2m
",
    )?;
    // It starts by itself at an ordinary step, without `uic`; every period is right, and the
    // discharge pin stays between the supplies (it used to stall, then ring up to 6.8 V).
    let rises = astable.crossings("v(out)", 2.5, true)?;
    assert!(rises.len() >= 9, "555 rising edges: {rises:?}");
    for pair in rises.windows(2).skip(1) {
        let period = pair[1] - pair[0];
        assert!(period > 195e-6 && period < 222e-6, "555 period = {period}");
    }
    let disch = astable.trace("v(disch)")?;
    assert!(disch.iter().all(|v| (-0.1..5.0).contains(v)));
    Ok(())
}
