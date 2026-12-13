// SPDX-License-Identifier: GPL-3.0-or-later
use ferroschem_sim::RawLoadOptions;

use super::*;
use crate::simulation::wave_load::{WaveFormat, read_wave_bytes};

const VCD: &str = "$timescale 1ns $end
$scope module tb $end
$var wire 1 ! clk $end
$var wire 1 $ q $end
$scope module dut $end
$var reg 1 \" q $end
$var reg 2 # code [1:0] $end
$upscope $end
$upscope $end
$enddefinitions $end
#0
0!
0$
0\"
b00 #
#10
1$
1\"
b10 #
#20
0$
0\"
b01 #
";

const DECK: &str = "* title
R1 q_a 0 1k
* ferro-cosim-ports blk in=clk:1 out=q:1,code:2 inout=
AU1 [d_clk] [d_q d_c1 d_c0] null ferro_cosim_blk
Aferro_adc0 [clk] [d_clk] ferro_adc_default
Aferro_dac1 [d_q] [q_a] ferro_dac_default
Aferro_dac2 [d_c1] [c1] ferro_dac_default
.model ferro_cosim_blk d_cosim simulation=\"ferro-cosim:blk\"
.model ferro_adc_default adc_bridge(in_low=0.9 in_high=0.9)
.model ferro_dac_default dac_bridge(out_low=0 out_high=1.8 t_rise=100p t_fall=100p)
.end
";

fn wave() -> Result<WaveformDataset, EngineError> {
    read_wave_bytes(
        VCD.as_bytes(),
        WaveFormat::Vcd,
        &RawLoadOptions::default(),
        None,
    )
}

#[test]
fn block_outputs_become_pwl_sources_on_their_analog_nets() -> Result<(), EngineError> {
    let (deck, report) = one_way_deck(DECK, &wave()?, None)?;
    assert!(
        deck.starts_with("* title\n* One-way run: 2 block output bits"),
        "{deck}"
    );
    for gone in [
        "AU1",
        "Aferro_",
        "d_cosim",
        "adc_bridge",
        "dac_bridge",
        "ferro-cosim-ports",
    ] {
        assert!(!deck.contains(gone), "{gone} left in:\n{deck}");
    }
    assert!(deck.contains("R1 q_a 0 1k"));
    assert!(
        deck.contains("Vferro_oneway0 q_a 0 PWL(0 0 1e-08 0 1.01e-08 1.8 2e-08 1.8 2.01e-08 0)"),
        "{deck}"
    );
    // code[1] is the most significant bit: 0, then 1 at 10 ns, then 0 at 20 ns.
    assert!(
        deck.contains("Vferro_oneway1 c1 0 PWL(0 0 1e-08 0"),
        "{deck}"
    );
    assert_eq!(report.sources.len(), 2);
    assert_eq!(report.sources[0], ("q_a".to_owned(), "tb.dut.q".to_owned()));
    assert_eq!(report.sources[1].1, "tb.dut.code[1]");
    assert!(
        report.warnings.iter().any(|w| w.contains("tb.dut.code[0]")),
        "{:?}",
        report.warnings
    );
    Ok(())
}

#[test]
fn a_scope_picks_the_instance() -> Result<(), EngineError> {
    let (deck, report) = one_way_deck(DECK, &wave()?, Some("tb.dut"))?;
    assert_eq!(report.sources[0].1, "tb.dut.q");
    assert!(deck.contains("Vferro_oneway0"));
    let missing = one_way_deck(DECK, &wave()?, Some("tb.other"));
    assert!(missing.is_err_and(|e| e.to_string().contains("recorded no 1-bit `q`")));
    Ok(())
}

#[test]
fn an_inout_pin_cannot_go_one_way() -> Result<(), EngineError> {
    let deck = DECK
        .replace("inout=", "inout=pad:1")
        .replace("[d_q d_c1 d_c0] null", "[d_q d_c1 d_c0] [d_pad]");
    let refused = one_way_deck(&deck, &wave()?, None);
    assert!(refused.is_err_and(|e| e.to_string().contains("goes both ways")));
    Ok(())
}

#[test]
fn a_deck_without_blocks_is_left_alone() -> Result<(), EngineError> {
    let plain = "* title\nR1 a 0 1k\n.end\n";
    let (deck, report) = one_way_deck(plain, &wave()?, None)?;
    assert_eq!(deck, plain);
    assert!(report.sources.is_empty());
    Ok(())
}
