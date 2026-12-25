// SPDX-License-Identifier: GPL-3.0-or-later
//! Small test circuits that show whether an imported model works.
//!
//! Each part kind gets one circuit that a working model passes easily and a broken
//! one fails: an op-amp as a voltage follower, a transistor's transfer sweep, a
//! diode's forward sweep, a regulator's load step, a comparator's ramp and a
//! reference's line sweep. [`build_testbench`] writes the deck (dot analyses only,
//! no `.control`, the model text inline so it runs in an empty folder) and
//! [`judge`] reads the waveforms back and explains each check.

use ferrosignal::{Plot, WaveformDataset};
use serde::{Deserialize, Serialize};

use super::ModelError;
use super::inspect::{EntryKind, ModelEntry, PartKind};
use super::pins::PinRole;

/// Time limit for one test circuit run.
pub const TESTBENCH_TIMEOUT_MS: u64 = 20_000;

/// A deck ready to run and the checks to apply to its results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestBench {
    pub deck: String,
    pub part_kind: PartKind,
    /// One sentence on what the circuit does, for the user.
    pub description: String,
    pub checks: Vec<Check>,
}

/// One measurement and its pass rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case")]
pub enum Check {
    /// The signal rises (allowing small dips) over the sweep and ends above `min_end`.
    Rises { signal: String, min_end: f64 },
    /// The signal stays within `tolerance` of `reference` at every point after `after`.
    Tracks {
        signal: String,
        reference: String,
        tolerance: f64,
        after: f64,
    },
    /// The signal swings by at least `min_swing` over the run.
    Swings { signal: String, min_swing: f64 },
    /// The signal's last value lies between `min` and `max`.
    EndsBetween { signal: String, min: f64, max: f64 },
    /// Between x = `from` and x = `to`, the signal changes by less than `max_change`
    /// relative to its value at `to`.
    Flat {
        signal: String,
        from: f64,
        to: f64,
        max_change: f64,
    },
}

/// The outcome of one [`Check`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckResult {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

/// The outcome of a whole test circuit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub passed: bool,
    pub checks: Vec<CheckResult>,
    /// Error lines from the simulator log.
    pub errors: Vec<String>,
    /// Warning lines from the simulator log (unknown parameters and the like).
    pub warnings: Vec<String>,
    /// The common causes found in the log, in plain words.
    #[serde(default)]
    pub causes: Vec<String>,
}

/// Parse a SPICE number with an optional scale suffix and unit (`4.7k`, `10uF`, `1meg`).
#[must_use]
pub fn parse_spice_number(raw: &str) -> Option<f64> {
    let t = raw
        .trim()
        .trim_matches(['{', '}', '\'', '"'])
        .to_ascii_lowercase();
    let end = t
        .char_indices()
        .find(|(i, c)| {
            !(c.is_ascii_digit()
                || *c == '.'
                || ((*c == '-' || *c == '+')
                    && (*i == 0 || t.as_bytes().get(i - 1) == Some(&b'e')))
                || (*c == 'e'
                    && t.as_bytes()
                        .get(i + 1)
                        .is_some_and(|n| n.is_ascii_digit() || *n == b'-' || *n == b'+')))
        })
        .map_or(t.len(), |(i, _)| i);
    let value: f64 = t.get(..end)?.parse().ok()?;
    let suffix = t.get(end..).unwrap_or("");
    // Small scales divide, so `10u` is exactly the same number as `10e-6`.
    let v = if suffix.starts_with("meg") {
        value * 1e6
    } else if suffix.starts_with("mil") {
        value * 25.4 / 1e6
    } else {
        match suffix.chars().next() {
            Some('t') => value * 1e12,
            Some('g') => value * 1e9,
            Some('k') => value * 1e3,
            Some('m') => value / 1e3,
            Some('u') => value / 1e6,
            Some('n') => value / 1e9,
            Some('p') => value / 1e12,
            Some('f') => value / 1e15,
            _ => value,
        }
    };
    v.is_finite().then_some(v)
}

/// Write the test circuit for `entry`, whose model text is `model_text`.
/// `roles` overrides the pin roles (the order the user confirmed), one per pin.
///
/// # Errors
/// [`ModelError::Refused`] when the pins do not give the circuit what it needs
/// (an op-amp without an output pin, for example).
pub fn build_testbench(
    entry: &ModelEntry,
    model_text: &str,
    roles: Option<&[PinRole]>,
) -> Result<TestBench, ModelError> {
    let roles: Vec<PinRole> = match roles {
        Some(r) if r.len() == entry.pins.len() => r.to_vec(),
        Some(_) => {
            return Err(ModelError::Refused(
                "pin roles do not match the number of pins".into(),
            ));
        }
        None => entry.pins.iter().map(|p| p.role).collect(),
    };
    let mut deck = format!("* FerroSchem model check for {}\n", entry.name);
    deck.push_str(model_text.trim_end());
    deck.push_str("\n\n");
    let (body, description, checks) = match entry.part_kind {
        PartKind::Diode => diode(entry, &roles),
        PartKind::Npn | PartKind::Pnp => bjt(entry, &roles),
        PartKind::Nmos | PartKind::Pmos => mosfet(entry, &roles),
        PartKind::Njf | PartKind::Pjf => jfet(entry),
        PartKind::OpAmp => opamp(entry, &roles)?,
        PartKind::Comparator => comparator(entry, &roles)?,
        PartKind::Regulator => regulator(entry, &roles)?,
        PartKind::Reference => reference(entry, &roles),
        PartKind::Switch | PartKind::Other => generic(entry),
    };
    deck.push_str(&body);
    deck.push_str(".end\n");
    Ok(TestBench {
        deck,
        part_kind: entry.part_kind,
        description,
        checks,
    })
}

type Bench = (String, String, Vec<Check>);

/// `X1 <nets> NAME` with each pin's net picked by its role; pins with no use in
/// this circuit get their own net tied to ground through 1 GOhm.
fn x_line(
    entry: &ModelEntry,
    roles: &[PinRole],
    net_for: impl Fn(PinRole) -> Option<&'static str>,
) -> String {
    let mut nets = Vec::new();
    let mut extras = String::new();
    for (idx, role) in roles.iter().enumerate() {
        match net_for(*role) {
            Some(n) => nets.push(n.to_owned()),
            None => {
                let n = format!("nc{idx}");
                extras.push_str(&format!("Rnc{idx} {n} 0 1G\n"));
                nets.push(n);
            }
        }
    }
    format!("X1 {} {}\n{extras}", nets.join(" "), entry.name)
}

fn is_model(entry: &ModelEntry) -> bool {
    entry.kind == EntryKind::Model
}

fn diode(entry: &ModelEntry, roles: &[PinRole]) -> Bench {
    let dut = if is_model(entry) {
        format!("D1 k 0 {}\n", entry.name)
    } else {
        let has_roles = roles.contains(&PinRole::Anode) || roles.contains(&PinRole::Cathode);
        let mut nets = Vec::new();
        for (i, r) in roles.iter().enumerate() {
            nets.push(match (r, has_roles, i) {
                (PinRole::Anode, _, _) | (_, false, 0) => "k".to_owned(),
                _ => "0".to_owned(),
            });
        }
        format!("X1 {} {}\n", nets.join(" "), entry.name)
    };
    let body = format!("V1 a 0 DC 0\nR1 a k 1\n{dut}.dc V1 0 3.5 0.02\n");
    let checks = vec![Check::Rises {
        signal: "-i(v1)".into(),
        min_end: 1e-6,
    }];
    (
        body,
        "forward sweep from 0 to 3.5 V through 1 ohm: the current must rise".into(),
        checks,
    )
}

fn bjt(entry: &ModelEntry, roles: &[PinRole]) -> Bench {
    let pnp = entry.part_kind == PartKind::Pnp;
    let (vce, vbe_end, sign) = if pnp {
        (-5.0, -0.9, "")
    } else {
        (5.0, 0.9, "-")
    };
    let dut = if is_model(entry) {
        format!("Q1 c b 0 {}\n", entry.name)
    } else {
        let known = roles
            .iter()
            .any(|r| matches!(r, PinRole::Base | PinRole::Collector | PinRole::Emitter));
        let nets: Vec<&str> = roles
            .iter()
            .enumerate()
            .map(|(i, r)| match (r, known, i) {
                (PinRole::Collector, _, _) | (_, false, 0) => "c",
                (PinRole::Base, _, _) | (_, false, 1) => "b",
                _ => "0",
            })
            .collect();
        format!("X1 {} {}\n", nets.join(" "), entry.name)
    };
    let step = vbe_end / 90.0;
    let body = format!("VCE c 0 DC {vce}\nVBE b 0 DC 0\n{dut}.dc VBE 0 {vbe_end} {step}\n");
    let checks = vec![Check::Rises {
        signal: format!("{sign}i(vce)"),
        min_end: 1e-6,
    }];
    (
        body,
        format!(
            "collector current while the base-emitter voltage sweeps to {vbe_end} V at {vce} V: it must rise"
        ),
        checks,
    )
}

/// Highest safe test voltage for a MOSFET model: thin gate oxides (integrated
/// processes) break down far below the 10 V a discrete part takes.
fn mosfet_supply(entry: &ModelEntry) -> f64 {
    let tox = entry
        .params
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("toxe") || k.eq_ignore_ascii_case("tox"))
        .and_then(|(_, v)| parse_spice_number(v));
    match tox {
        Some(t) if t > 0.0 && t < 2.0e-9 => 1.0,
        Some(t) if t > 0.0 && t < 4.0e-9 => 1.8,
        Some(t) if t > 0.0 && t < 8.0e-9 => 3.3,
        Some(t) if t > 0.0 && t < 20.0e-9 => 5.0,
        _ => 10.0,
    }
}

fn mosfet(entry: &ModelEntry, roles: &[PinRole]) -> Bench {
    let p = entry.part_kind == PartKind::Pmos;
    let supply = mosfet_supply(entry);
    let (vds, vgs_end, sign) = if p {
        (-supply / 2.0, -supply, "")
    } else {
        (supply / 2.0, supply, "-")
    };
    let dut = if is_model(entry) {
        let three_node = entry.device_type.as_deref() == Some("VDMOS");
        if three_node {
            format!("M1 d g 0 {}\n", entry.name)
        } else if supply < 1.5 {
            // Deep-submicron cards are binned for short channels.
            format!("M1 d g 0 0 {} W=1u L=0.1u\n", entry.name)
        } else if supply < 10.0 {
            format!("M1 d g 0 0 {} W=10u L=1u\n", entry.name)
        } else {
            format!("M1 d g 0 0 {}\n", entry.name)
        }
    } else {
        let known = roles
            .iter()
            .any(|r| matches!(r, PinRole::Gate | PinRole::Drain | PinRole::Source));
        let nets: Vec<&str> = roles
            .iter()
            .enumerate()
            .map(|(i, r)| match (r, known, i) {
                (PinRole::Drain, _, _) | (_, false, 0) => "d",
                (PinRole::Gate, _, _) | (_, false, 1) => "g",
                _ => "0",
            })
            .collect();
        format!("X1 {} {}\n", nets.join(" "), entry.name)
    };
    let step = vgs_end / 100.0;
    let body = format!("VDS d 0 DC {vds}\nVGS g 0 DC 0\n{dut}.dc VGS 0 {vgs_end} {step}\n");
    let checks = vec![Check::Rises {
        signal: format!("{sign}i(vds)"),
        min_end: 1e-6,
    }];
    (
        body,
        format!(
            "drain current while the gate voltage sweeps to {vgs_end} V at {vds} V: it must rise"
        ),
        checks,
    )
}

fn jfet(entry: &ModelEntry) -> Bench {
    let p = entry.part_kind == PartKind::Pjf;
    let (vds, vgs_start, sign) = if p { (-5.0, 5.0, "") } else { (5.0, -5.0, "-") };
    let step = -vgs_start / 100.0;
    let body = format!(
        "VDS d 0 DC {vds}\nVGS g 0 DC 0\nJ1 d g 0 {}\n.dc VGS {vgs_start} 0 {step}\n",
        entry.name
    );
    let checks = vec![Check::Rises {
        signal: format!("{sign}i(vds)"),
        min_end: 1e-7,
    }];
    (
        body,
        "drain current while the gate opens from pinch-off to 0 V: it must rise".into(),
        checks,
    )
}

fn need(roles: &[PinRole], want: &[PinRole], what: &str) -> Result<(), ModelError> {
    for r in want {
        if !roles.contains(r) {
            return Err(ModelError::Refused(format!(
                "the {what} test needs a pin marked {r:?}; confirm the pin order first"
            )));
        }
    }
    Ok(())
}

fn opamp(entry: &ModelEntry, roles: &[PinRole]) -> Result<Bench, ModelError> {
    need(
        roles,
        &[PinRole::InPlus, PinRole::InMinus, PinRole::Output],
        "op-amp",
    )?;
    let x = x_line(entry, roles, |r| match r {
        PinRole::InPlus => Some("inp"),
        PinRole::InMinus => Some("inm"),
        PinRole::Output => Some("out"),
        PinRole::SupplyPos | PinRole::Enable => Some("vcc"),
        PinRole::SupplyNeg => Some("vee"),
        PinRole::Ground => Some("0"),
        _ => None,
    });
    // The feedback resistor keeps current-feedback amplifiers stable and does not
    // change a voltage-feedback follower.
    let body = format!(
        "VCC vcc 0 DC 5\nVEE vee 0 DC -5\nVIN inp 0 DC 0 SIN(0 1 1k)\nRF out inm 1k\nRL out 0 10k\n{x}.tran 5u 3m\n"
    );
    let checks = vec![
        Check::Tracks {
            signal: "v(out)".into(),
            reference: "v(inp)".into(),
            tolerance: 0.1,
            after: 1e-3,
        },
        Check::Swings {
            signal: "v(out)".into(),
            min_swing: 1.6,
        },
    ];
    Ok((
        body,
        "voltage follower on +/-5 V with a 1 V, 1 kHz sine: the output must follow the input"
            .into(),
        checks,
    ))
}

fn comparator(entry: &ModelEntry, roles: &[PinRole]) -> Result<Bench, ModelError> {
    need(
        roles,
        &[PinRole::InPlus, PinRole::InMinus, PinRole::Output],
        "comparator",
    )?;
    let x = x_line(entry, roles, |r| match r {
        PinRole::InPlus => Some("inp"),
        PinRole::InMinus => Some("ref"),
        PinRole::Output => Some("out"),
        PinRole::SupplyPos | PinRole::Enable => Some("vcc"),
        PinRole::SupplyNeg | PinRole::Ground => Some("0"),
        _ => None,
    });
    let body = format!(
        "VCC vcc 0 DC 5\nVREF ref 0 DC 2.5\nVIN inp 0 PWL(0 0 1m 5)\nRPU out vcc 10k\n{x}.tran 2u 1m\n"
    );
    let checks = vec![Check::Swings {
        signal: "v(out)".into(),
        min_swing: 2.0,
    }];
    Ok((body, "input ramps 0 to 5 V against 2.5 V on a 5 V supply with a 10 k pull-up: the output must switch".into(), checks))
}

fn regulator(entry: &ModelEntry, roles: &[PinRole]) -> Result<Bench, ModelError> {
    need(roles, &[PinRole::RegIn, PinRole::Output], "regulator")?;
    let adjustable = roles.contains(&PinRole::Adjust);
    let upper = entry.name.to_ascii_uppercase();
    let neg = upper.contains("NEG")
        || upper.contains("7905")
        || upper.contains("7912")
        || upper.contains("7915")
        || upper.contains("79L");
    let x = x_line(entry, roles, |r| match r {
        PinRole::RegIn | PinRole::Enable => Some("vin"),
        PinRole::Output => Some("out"),
        PinRole::Ground | PinRole::SupplyNeg => Some("0"),
        PinRole::Adjust => Some("adj"),
        _ => None,
    });
    let divider = if adjustable {
        "R1 out adj 240\nR2 adj 0 720\n"
    } else {
        ""
    };
    let (vin, iload, min, max, label) = if neg {
        ("-12", "-50m", -11.9, -0.5, "-12 V in")
    } else {
        ("12", "50m", 0.5, 11.9, "12 V in")
    };
    let body = format!(
        "VIN vin 0 DC {vin}\nCIN vin 0 1u\nCOUT out 0 10u\nRL out 0 1k\nILOAD out 0 PULSE(0 {iload} 2m 10u 10u 2m 10m)\n{divider}{x}.tran 10u 6m\n"
    );
    let checks = vec![
        Check::EndsBetween {
            signal: "v(out)".into(),
            min,
            max,
        },
        Check::Flat {
            signal: "v(out)".into(),
            from: 1.5e-3,
            to: 5.9e-3,
            max_change: 0.1,
        },
    ];
    Ok((
        body,
        format!(
            "{label}, 1 k load, then a 50 mA load step: the output must settle and hold within 10 %"
        ),
        checks,
    ))
}

fn reference(entry: &ModelEntry, roles: &[PinRole]) -> Bench {
    let series = roles.contains(&PinRole::RegIn) && roles.contains(&PinRole::Output);
    if series {
        let x = x_line(entry, roles, |r| match r {
            PinRole::RegIn | PinRole::Enable => Some("vin"),
            PinRole::Output => Some("out"),
            PinRole::Ground | PinRole::SupplyNeg => Some("0"),
            _ => None,
        });
        let body = format!("VIN vin 0 DC 0\nRL out 0 10k\n{x}.dc VIN 0 15 0.05\n");
        let checks = vec![Check::Flat {
            signal: "v(out)".into(),
            from: 10.0,
            to: 15.0,
            max_change: 0.01,
        }];
        return (body, "series reference with the input swept to 15 V: the output must hold within 1 % from 10 to 15 V".into(), checks);
    }
    let x = x_line(entry, roles, |r| match r {
        PinRole::Cathode | PinRole::Adjust | PinRole::Output => Some("k"),
        PinRole::Anode | PinRole::Ground => Some("0"),
        _ => None,
    });
    let body = format!("VS s 0 DC 0\nRS s k 1k\n{x}.dc VS 0 15 0.05\n");
    let checks = vec![
        Check::Flat {
            signal: "v(k)".into(),
            from: 10.0,
            to: 15.0,
            max_change: 0.05,
        },
        Check::EndsBetween {
            signal: "v(k)".into(),
            min: 0.5,
            max: 14.0,
        },
    ];
    (body, "shunt reference fed through 1 k from a supply swept to 15 V: the clamp voltage must hold within 5 %".into(), checks)
}

fn generic(entry: &ModelEntry) -> Bench {
    let body = if is_model(entry) {
        // A primitive this circuit cannot place: only check that the card loads.
        "V1 a 0 DC 1\nR1 a 0 1k\n.op\n".to_owned()
    } else {
        let mut nets = Vec::new();
        let mut extra = String::new();
        for i in 0..entry.pins.len() {
            nets.push(format!("n{i}"));
            extra.push_str(&format!("R{i} n{i} 0 1meg\n"));
        }
        format!("{extra}X1 {} {}\n.op\n", nets.join(" "), entry.name)
    };
    (body, "loads the model and solves the operating point with every pin tied to ground through 1 Mohm".into(), Vec::new())
}

/// Judge a run of `bench` from its waveforms and log.
#[must_use]
pub fn judge(bench: &TestBench, dataset: Option<&WaveformDataset>, log: &str) -> Verdict {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    for line in log.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let lower = line.to_ascii_lowercase();
        if lower.contains("error")
            || lower.contains("fatal")
            || lower.contains("singular matrix")
            || lower.contains("timestep too small")
        {
            if errors.len() < 20 {
                errors.push(line.to_owned());
            }
        } else if (lower.contains("warning") || lower.contains("unrecognized parameter"))
            && warnings.len() < 20
        {
            warnings.push(line.to_owned());
        }
    }
    let plot = dataset.and_then(|d| d.plots.last());
    let mut checks = Vec::new();
    match plot {
        None => checks.push(CheckResult {
            name: "simulation ran".into(),
            passed: false,
            detail: "no results came back".into(),
        }),
        Some(p) => {
            checks.push(CheckResult {
                name: "simulation ran".into(),
                passed: true,
                detail: format!("{} points", p.signals.first().map_or(0, |s| s.data.len())),
            });
            for c in &bench.checks {
                checks.push(run_check(c, p));
            }
        }
    }
    let passed = errors.is_empty() && checks.iter().all(|c| c.passed);
    Verdict {
        passed,
        checks,
        errors,
        warnings,
        causes: explain_log(log),
    }
}

/// Plain sentences for the simulator messages that point to a cause the user can act on.
fn explain_log(log: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: String| {
        if !out.contains(&s) && out.len() < 6 {
            out.push(s);
        }
    };
    for line in log.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.split("undefined parameter [").nth(1) {
            let name = rest.split(']').next().unwrap_or("").trim();
            add(format!(
                "The model uses the parameter `{name}`, which the file does not define. It may come from another file of the same family."
            ));
        } else if let Some(rest) = lower.split("can't find model '").nth(1) {
            let name = rest.split('\'').next().unwrap_or("").trim();
            add(format!(
                "The model uses `{name}`, which is not in the file. It may come from another file."
            ));
        } else if lower.contains("unknown subckt") {
            add("A subcircuit the model calls is not in the file.".into());
        } else if lower.contains("could not find a valid modelname") {
            add("A model name could not be read; names that look like numbers do not work in ngspice.".into());
        } else if lower.contains("timestep too small") {
            add("The simulation did not converge in the test circuit.".into());
        }
    }
    out
}

/// Values of `name`, negated when it starts with `-`. Branch currents appear as
/// `i(vx)` or `vx#branch` depending on the simulator version.
fn values(plot: &Plot, name: &str) -> Option<Vec<f64>> {
    let (neg, bare) = match name.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, name),
    };
    let alt = bare
        .strip_prefix("i(")
        .and_then(|s| s.strip_suffix(')'))
        .map(|s| format!("{s}#branch"));
    let (_, sig) = plot
        .signal_by_name(bare)
        .or_else(|| alt.as_deref().and_then(|a| plot.signal_by_name(a)))?;
    let v: Vec<f64> = (0..sig.data.len())
        .filter_map(|i| sig.data.real_at(i))
        .map(|x| if neg { -x } else { x })
        .collect();
    Some(v)
}

fn x_values(plot: &Plot) -> Vec<f64> {
    plot.signals
        .get(plot.x_index)
        .map(|s| {
            (0..s.data.len())
                .filter_map(|i| s.data.real_at(i))
                .collect()
        })
        .unwrap_or_default()
}

fn missing(name: &str) -> CheckResult {
    CheckResult {
        name: name.to_owned(),
        passed: false,
        detail: format!("`{name}` is not in the results"),
    }
}

/// A value to read: plain in the everyday range, with an exponent outside it.
fn short(value: f64) -> String {
    if value == 0.0 || (0.01..10_000.0).contains(&value.abs()) {
        format!("{value:.3}")
    } else {
        format!("{value:.3e}")
    }
}

fn run_check(check: &Check, plot: &Plot) -> CheckResult {
    let x = x_values(plot);
    match check {
        Check::Rises { signal, min_end } => {
            let Some(v) = values(plot, signal) else {
                return missing(signal);
            };
            let finite = v.iter().all(|x| x.is_finite());
            let end = v.last().copied().unwrap_or(0.0);
            let peak = v.iter().copied().fold(f64::MIN, f64::max).max(1e-30);
            // Small dips (solver noise, self-heating) are allowed: at most 2 % of the peak.
            let dips = v
                .windows(2)
                .filter(|w| {
                    w.get(1) < w.first()
                        && (w.first().copied().unwrap_or(0.0) - w.get(1).copied().unwrap_or(0.0))
                            > 0.02 * peak
                })
                .count();
            let passed = finite && end >= *min_end && dips == 0;
            CheckResult {
                name: format!("{signal} rises"),
                passed,
                detail: match dips {
                    0 => format!("ends at {}", short(end)),
                    1 => format!("ends at {}, with 1 dip", short(end)),
                    n => format!("ends at {}, with {n} dips", short(end)),
                },
            }
        }
        Check::Tracks {
            signal,
            reference,
            tolerance,
            after,
        } => {
            let (Some(v), Some(r)) = (values(plot, signal), values(plot, reference)) else {
                return missing(signal);
            };
            let worst = x
                .iter()
                .zip(v.iter().zip(r.iter()))
                .filter(|(t, _)| **t >= *after)
                .map(|(_, (a, b))| (a - b).abs())
                .fold(0.0f64, f64::max);
            CheckResult {
                name: format!("{signal} follows {reference}"),
                passed: worst.is_finite() && worst <= *tolerance,
                detail: format!("largest difference {worst:.3} V"),
            }
        }
        Check::Swings { signal, min_swing } => {
            let Some(v) = values(plot, signal) else {
                return missing(signal);
            };
            let hi = v.iter().copied().fold(f64::MIN, f64::max);
            let lo = v.iter().copied().fold(f64::MAX, f64::min);
            let swing = hi - lo;
            CheckResult {
                name: format!("{signal} swings"),
                passed: swing.is_finite() && swing >= *min_swing,
                detail: format!("from {lo:.3} to {hi:.3} V"),
            }
        }
        Check::EndsBetween { signal, min, max } => {
            let Some(v) = values(plot, signal) else {
                return missing(signal);
            };
            let end = v.last().copied().unwrap_or(f64::NAN);
            CheckResult {
                name: format!("{signal} in range"),
                passed: end >= *min && end <= *max,
                detail: format!("ends at {end:.3}"),
            }
        }
        Check::Flat {
            signal,
            from,
            to,
            max_change,
        } => {
            let Some(v) = values(plot, signal) else {
                return missing(signal);
            };
            let window: Vec<f64> = x
                .iter()
                .zip(v.iter())
                .filter(|(t, _)| **t >= *from && **t <= *to)
                .map(|(_, y)| *y)
                .collect();
            let end = window.last().copied().unwrap_or(f64::NAN);
            let hi = window.iter().copied().fold(f64::MIN, f64::max);
            let lo = window.iter().copied().fold(f64::MAX, f64::min);
            let rel = if end.abs() > 1e-12 {
                (hi - lo) / end.abs()
            } else {
                f64::INFINITY
            };
            CheckResult {
                name: format!("{signal} holds"),
                passed: !window.is_empty() && rel <= *max_change,
                detail: format!("varies {:.2} % around {end:.3}", rel * 100.0),
            }
        }
    }
}

#[cfg(test)]
#[path = "testbench_tests.rs"]
mod tests;
