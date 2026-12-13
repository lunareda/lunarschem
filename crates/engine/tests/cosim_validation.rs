// SPDX-License-Identifier: GPL-3.0-or-later
//! The validation pass for mixed runs (M11B phase 7): four designs with work on both sides of
//! the boundary, each drawn as a schematic with a Verilog block and run through FerroSchem, then
//! run again by hand (block built by ngspice's own route, a hand-written deck, ngspice from the
//! command line). The two runs must agree, and each must do what the circuit is for. The live
//! runs skip when ngspice or a simulator that can build blocks is missing.

#[path = "cosim_validation/support.rs"]
mod support;

use serde_json::{Value, json};
use support::{Design, Error, TestResult, mean, part, run_both};

const SAR: &str = include_str!("../../hdl/tests/fixtures/validation/sar_ctrl.v");
const PWM: &str = include_str!("../../hdl/tests/fixtures/validation/pwm_gen.v");
const LATCH: &str = include_str!("../../hdl/tests/fixtures/validation/sr_latch.v");
const PLL: &str = include_str!("../../hdl/tests/fixtures/validation/pll_digital.v");
const PWM_TB: &str = include_str!("../../hdl/tests/fixtures/validation/pwm_tb.v");

/// The converters a hand-written deck uses, at the default family's levels.
const BRIDGE_MODELS: &str = "\
.model to_digital adc_bridge(in_low=0.9 in_high=0.9)
.model to_analog dac_bridge(out_low=0 out_high=1.8 out_undef=0.9 t_rise=100p t_fall=100p)";

/// A 6-bit SAR ADC: the block drives an R-2R ladder, a behavioural comparator compares the
/// ladder with a 1.1 V input, and the code must settle at 39 (39/64 of 1.8 V is just under 1.1 V).
fn sar_adc() -> Design {
    let mut parts = vec![
        part(
            "devices/vsource.sym",
            "name=Vclk value=\"PULSE(0 1.8 0.5u 1n 1n 0.5u 1u)\"",
            "clk",
            "0",
        ),
        part(
            "devices/vsource.sym",
            "name=Vstart value=\"PULSE(0 1.8 1.2u 1n 1n 1u 100u)\"",
            "start",
            "0",
        ),
        part("devices/vsource.sym", "name=Vin value=1.1", "vin", "0"),
        part(
            "devices/bsource.sym",
            "name=Bcmp func=\"V=0.9+0.9*tanh(2000*(v(vin)-v(dac)))\"",
            "comp",
            "0",
        ),
        part("devices/res.sym", "name=Rdone value=100k", "done", "0"),
        part("devices/res.sym", "name=Rterm value=20k", "n0", "0"),
    ];
    let mut ladder = String::new();
    for bit in 0..6 {
        let node = format!("n{bit}");
        let next = if bit == 5 {
            "dac".to_owned()
        } else {
            format!("n{}", bit + 1)
        };
        let bit_net = format!("code[{bit}]");
        parts.push(part(
            "devices/res.sym",
            &format!("name=R2b{bit} value=20k"),
            &bit_net,
            &node,
        ));
        ladder.push_str(&format!("R2b{bit} code_{bit} {node} 20k\n"));
        if bit < 5 {
            parts.push(part(
                "devices/res.sym",
                &format!("name=Rs{bit} value=10k"),
                &node,
                &next,
            ));
            ladder.push_str(&format!("Rs{bit} {node} {next} 10k\n"));
        }
    }
    // The top node of the ladder is the DAC output itself.
    for p in &mut parts {
        if p.m == "n5" {
            p.m = "dac".into();
        }
    }
    ladder = ladder.replace(" n5 ", " dac ");
    let hand_deck = format!(
        "* SAR ADC by hand\n\
         Vclk clk 0 PULSE(0 1.8 0.5u 1n 1n 0.5u 1u)\n\
         Vstart start 0 PULSE(0 1.8 1.2u 1n 1n 1u 100u)\n\
         Vin vin 0 1.1\n\
         Bcmp comp 0 V=0.9+0.9*tanh(2000*(v(vin)-v(dac)))\n\
         Rdone done 0 100k\n\
         Rterm n0 0 20k\n\
         {ladder}\
         Ain [clk start comp] [d_clk d_start d_comp] to_digital\n\
         Aout [d_done d_c0 d_c1 d_c2 d_c3 d_c4 d_c5] [done code_0 code_1 code_2 code_3 code_4 code_5] to_analog\n\
         {BRIDGE_MODELS}\n\
         Asar [d_clk d_start d_comp] [d_done d_c5 d_c4 d_c3 d_c2 d_c1 d_c0] null dut\n\
         .tran 10n 12u"
    );
    Design {
        module: "sar_ctrl",
        file: "sar_ctrl.v",
        source: SAR,
        block_nets: vec![
            ("clk", "clk"),
            ("start", "start"),
            ("comp", "comp"),
            ("done", "done"),
            ("code[5:0]", "code[5:0]"),
        ],
        parts,
        step: "10n",
        stop: "12u",
        max_step: None,
        uic: false,
        hand_deck,
        verilator_line: None,
    }
}

/// A PWM block at a quarter duty cycle into an RC filter: the filter settles near a quarter of
/// 1.8 V.
fn pwm_filter() -> Design {
    Design {
        module: "pwm_gen",
        file: "pwm_gen.v",
        source: PWM,
        block_nets: vec![("clk", "clk"), ("out", "pwm")],
        parts: vec![
            part(
                "devices/vsource.sym",
                "name=Vclk value=\"PULSE(0 1.8 50n 1n 1n 49n 100n)\"",
                "clk",
                "0",
            ),
            part("devices/res.sym", "name=Rf value=10k", "pwm", "filt"),
            part("devices/capa.sym", "name=Cf value=1n", "filt", "0"),
        ],
        step: "5n",
        stop: "80u",
        max_step: Some("20n"),
        uic: false,
        hand_deck: format!(
            "* PWM and filter by hand\n\
             Vclk clk 0 PULSE(0 1.8 50n 1n 1n 49n 100n)\n\
             Rf pwm filt 10k\n\
             Cf filt 0 1n\n\
             Ain [clk] [d_clk] to_digital\n\
             Aout [d_out] [pwm] to_analog\n\
             {BRIDGE_MODELS}\n\
             Apwm [d_clk] [d_out] null dut\n\
             .tran 5n 80u 0 20n"
        ),
        verilator_line: None,
    }
}

/// A relaxation oscillator: a capacitor charges through 10 kOhm until the upper comparator sets
/// the latch, the latch's output discharges it through 500 Ohm until the lower comparator resets
/// it. Thresholds at 0.6 V and 1.2 V give a period of 7.30 us. The run starts from an empty
/// capacitor, since the loop has no steady operating point.
fn relaxation() -> Design {
    let set = "0.9+0.9*tanh(1000*(v(cap)-1.2))";
    let reset = "0.9+0.9*tanh(1000*(0.6-v(cap)))";
    let discharge = "v(q)/1.8*v(cap)/500";
    Design {
        module: "sr_latch",
        file: "sr_latch.v",
        source: LATCH,
        block_nets: vec![("set_in", "set"), ("reset_in", "reset"), ("q", "q")],
        parts: vec![
            part("devices/vsource.sym", "name=Vdd value=1.8", "vdd", "0"),
            part("devices/res.sym", "name=Rch value=10k", "vdd", "cap"),
            part("devices/capa.sym", "name=Ct value=1n", "cap", "0"),
            part(
                "devices/bsource.sym",
                &format!("name=Bset func=\"V={set}\""),
                "set",
                "0",
            ),
            part(
                "devices/bsource.sym",
                &format!("name=Breset func=\"V={reset}\""),
                "reset",
                "0",
            ),
            part(
                "devices/bsource.sym",
                &format!("name=Bdis func=\"I={discharge}\""),
                "cap",
                "0",
            ),
            part("devices/res.sym", "name=Rq value=100k", "q", "0"),
        ],
        step: "10n",
        stop: "100u",
        max_step: Some("20n"),
        uic: true,
        hand_deck: format!(
            "* Relaxation oscillator by hand\n\
             Vdd vdd 0 1.8\n\
             Rch vdd cap 10k\n\
             Ct cap 0 1n\n\
             Bset set 0 V={set}\n\
             Breset reset 0 V={reset}\n\
             Bdis cap 0 I={discharge}\n\
             Rq q 0 100k\n\
             Ain [set reset] [d_set d_reset] to_digital\n\
             Aout [d_q] [q] to_analog\n\
             {BRIDGE_MODELS}\n\
             Alatch [d_set d_reset] [d_q] null dut\n\
             .tran 10n 100u 0 20n uic"
        ),
        verilator_line: None,
    }
}

/// A charge-pump PLL: a behavioural oscillator (7 MHz plus 2 MHz per volt) divided by 8 in the
/// block, compared with a 1 MHz reference by the block's phase detector, whose up and down
/// outputs drive a charge pump into a loop filter. Locked, the oscillator runs at 8 MHz and the
/// control voltage sits at 0.5 V. The oscillator's phase is a capacitor's voltage, so the run
/// starts from zero rather than an operating point.
fn pll() -> Design {
    let vco_freq = "6.283185307*(7e6+2e6*v(vctrl))";
    let vco_out = "0.9+0.9*tanh(10*sin(v(ph)))";
    let pump = "50e-6*(v(up)-v(dn))/1.8";
    Design {
        module: "pll_digital",
        file: "pll_digital.v",
        source: PLL,
        block_nets: vec![
            ("refclk", "refclk"),
            ("vco", "vco"),
            ("up", "up"),
            ("dn", "dn"),
            ("fb", "fb"),
        ],
        parts: vec![
            part(
                "devices/vsource.sym",
                "name=Vref value=\"PULSE(0 1.8 0.5u 1n 1n 0.5u 1u)\"",
                "refclk",
                "0",
            ),
            part(
                "devices/bsource.sym",
                &format!("name=Bph func=\"I={vco_freq}\""),
                "0",
                "ph",
            ),
            part("devices/capa.sym", "name=Cph value=1", "ph", "0"),
            part(
                "devices/bsource.sym",
                &format!("name=Bvco func=\"V={vco_out}\""),
                "vco",
                "0",
            ),
            part(
                "devices/bsource.sym",
                &format!("name=Bcp func=\"I={pump}\""),
                "0",
                "vctrl",
            ),
            part("devices/res.sym", "name=Rlf value=10k", "vctrl", "lf"),
            part("devices/capa.sym", "name=Clf value=100p", "lf", "0"),
            part("devices/capa.sym", "name=C2 value=10p", "vctrl", "0"),
            part("devices/res.sym", "name=Rup value=100k", "up", "0"),
            part("devices/res.sym", "name=Rdn value=100k", "dn", "0"),
            part("devices/res.sym", "name=Rfb value=100k", "fb", "0"),
        ],
        step: "2n",
        stop: "60u",
        max_step: Some("2n"),
        uic: true,
        hand_deck: format!(
            "* PLL by hand\n\
             Vref refclk 0 PULSE(0 1.8 0.5u 1n 1n 0.5u 1u)\n\
             Bph 0 ph I={vco_freq}\n\
             Cph ph 0 1\n\
             Bvco vco 0 V={vco_out}\n\
             Bcp 0 vctrl I={pump}\n\
             Rlf vctrl lf 10k\n\
             Clf lf 0 100p\n\
             C2 vctrl 0 10p\n\
             Rup up 0 100k\n\
             Rdn dn 0 100k\n\
             Rfb fb 0 100k\n\
             Ain [refclk vco] [d_ref d_vco] to_digital\n\
             Aout [d_up d_dn d_fb] [up dn fb] to_analog\n\
             {BRIDGE_MODELS}\n\
             Apll [d_ref d_vco] [d_up d_dn d_fb] null dut\n\
             .tran 2n 60u 0 2n uic"
        ),
        // Verilator lists this block's outputs as fb, up, dn in its generated headers.
        verilator_line: Some((
            "Apll [d_ref d_vco] [d_up d_dn d_fb] null dut",
            "Apll [d_ref d_vco] [d_fb d_up d_dn] null dut",
        )),
    }
}

/// Every design netlists with a converter on each block pin, since each meets an analog net.
#[test]
fn each_design_gets_a_converter_on_every_boundary() -> TestResult {
    for (design, converters) in [
        (sar_adc(), 10),
        (pwm_filter(), 2),
        (relaxation(), 3),
        (pll(), 5),
    ] {
        let out = support::netlist(&design)?;
        let bridges = out["cosim"]["bridges"].as_array().map_or(0, Vec::len);
        assert_eq!(bridges, converters, "{}: {}", design.module, out["cosim"]);
        let deck = out["deck"].as_str().unwrap_or_default();
        assert!(
            deck.contains(&format!("ferro-cosim:{}", design.module)),
            "{deck}"
        );
    }
    Ok(())
}

#[test]
fn a_sar_adc_settles_on_the_same_code_both_ways() -> TestResult {
    let Some(runs) = run_both(&sar_adc())? else {
        return Ok(());
    };
    runs.assert_agree("v(dac)", 0.0, 12e-6, 1200, 1e-3)?;
    runs.assert_agree("v(done)", 0.0, 12e-6, 1200, 1e-3)?;
    let (dac, done) = (runs.traces("v(dac)")?.0, runs.traces("v(done)")?.0);
    // 39/64 of 1.8 V.
    assert!((dac.at(11e-6) - 1.096875).abs() < 1e-3, "{}", dac.at(11e-6));
    assert!(done.at(6.5e-6) < 0.1 && done.at(8.5e-6) > 1.7);
    Ok(())
}

#[test]
fn a_pwm_into_a_filter_averages_to_its_duty_cycle_both_ways() -> TestResult {
    let Some(runs) = run_both(&pwm_filter())? else {
        return Ok(());
    };
    runs.assert_agree("v(filt)", 0.0, 80e-6, 2000, 2e-3)?;
    let filt = runs.traces("v(filt)")?.0;
    let avg = mean(&filt, 64e-6, 80e-6, 4000);
    assert!(
        (avg - 0.45).abs() < 0.02,
        "filter settles at {avg} V, not 0.45 V"
    );
    Ok(())
}

#[test]
fn a_relaxation_oscillator_keeps_its_period_both_ways() -> TestResult {
    let Some(runs) = run_both(&relaxation())? else {
        return Ok(());
    };
    let (a, b) = runs.traces("v(q)")?;
    let period = |t: &support::Trace| -> Result<f64, Error> {
        let edges = t.rising_edges(0.9, 20e-6, 100e-6);
        let (Some(first), Some(last)) = (edges.first(), edges.last()) else {
            return Err("the latch never set".into());
        };
        let cycles = edges.len().saturating_sub(1).max(1) as f64;
        Ok((last - first) / cycles)
    };
    let (pa, pb) = (period(&a)?, period(&b)?);
    eprintln!("period: {pa:.4e} s through FerroSchem, {pb:.4e} s by hand");
    assert!((pa - 7.30e-6).abs() / 7.30e-6 < 0.03, "period {pa}");
    assert!((pa - pb).abs() / pb < 0.005, "{pa} against {pb}");
    Ok(())
}

#[test]
fn a_pll_locks_to_eight_times_its_reference_both_ways() -> TestResult {
    let Some(runs) = run_both(&pll())? else {
        return Ok(());
    };
    for (name, raw) in [("FerroSchem", &runs.ferroschem), ("by hand", &runs.by_hand)] {
        let fb = support::trace(raw, "v(fb)")?;
        let vctrl = support::trace(raw, "v(vctrl)")?;
        let edges = fb.rising_edges(0.9, 40e-6, 60e-6);
        let control = mean(&vctrl, 40e-6, 60e-6, 2000);
        eprintln!(
            "{name}: {} divider edges in 20 us, control {control:.3} V",
            edges.len()
        );
        assert!(
            (19..=21).contains(&edges.len()),
            "{name}: {} edges",
            edges.len()
        );
        assert!(
            (control - 0.5).abs() < 0.05,
            "{name}: control at {control} V"
        );
    }
    runs.assert_agree("v(vctrl)", 0.0, 60e-6, 600, 0.02)?;
    Ok(())
}

/// The netlist names every converter it added and the canvas can mark the nets they sit on.
#[test]
fn the_converters_added_are_listed_and_marked() -> TestResult {
    let design = sar_adc();
    let mut session = support::session_for(&design)?;
    let out = session.execute("netlist.spice", &json!({}))?;
    let deck = out["spice"].as_str().unwrap_or_default();
    assert!(
        deck.contains("* Converters FerroSchem added here (10)"),
        "{deck}"
    );
    assert!(
        deck.contains(
            "* ferro-cosim-ports sar_ctrl in=clk:1,start:1,comp:1 out=done:1,code:6 inout="
        ),
        "{deck}"
    );
    assert_eq!(out["cosim"]["bridges"].as_array().map_or(0, Vec::len), 10);
    let marked = session.execute("net.highlight.boundary", &json!({}))?;
    assert_eq!(marked["converters"], 10);
    let nets: Vec<&str> = marked["nets"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for (_, net) in &design.block_nets {
        assert!(
            nets.iter()
                .any(|n| n == net || n.starts_with(&format!("{net}["))),
            "{net} not in {nets:?}"
        );
    }
    let colors: std::collections::BTreeSet<u64> = marked["highlighted"]
        .as_array()
        .map(|a| a.iter().filter_map(|h| h["color"].as_u64()).collect())
        .unwrap_or_default();
    assert_eq!(colors.len(), 1, "one colour for every boundary net");
    Ok(())
}

/// Without co-simulation the PWM's testbench run is replayed into the filter, which settles at
/// the same quarter of 1.8 V as the mixed run.
#[test]
fn a_pwm_replayed_one_way_settles_like_the_mixed_run() -> TestResult {
    let Some((raw, deck)) =
        support::run_one_way(&pwm_filter(), ("pwm_tb.v", PWM_TB), "pwm_tb", "pwm_tb.dut")?
    else {
        return Ok(());
    };
    assert!(
        deck.contains("* One-way run: 1 block output bits"),
        "{deck}"
    );
    assert!(!deck.contains("ferro_cosim"), "{deck}");
    let filt = support::trace(&raw, "v(filt)")?;
    let avg = mean(&filt, 64e-6, 80e-6, 4000);
    eprintln!("one-way filter average {avg:.4} V");
    assert!(
        (avg - 0.45).abs() < 0.02,
        "filter settles at {avg} V, not 0.45 V"
    );
    Ok(())
}
