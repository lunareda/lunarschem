// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::safety::validate_bridge_control_safety;

#[test]
fn auto_mode_runs_the_control_block_as_written_and_a_chosen_analysis_replaces_it()
-> Result<(), SimError> {
    let netlist = "\
** sch_path: rc.sch
V1 in 0 AC 1
R1 in out 1k
C1 out 0 1n
.model dmod D
.param rval=1k
.control
save all
ac dec 10 1k 1Meg
plot vdb(out)
alterparam rval=2k; shell_like_typo
write rc.raw
write $dir/out.raw
quit
.endc
.end
";
    let prepared = prepare_deck(netlist, &AnalysisConfig::default())?;
    let kept = ".control\nsave all\nac dec 10 1k 1Meg\nplot vdb(out)\nalterparam rval=2k\n\
                write rc.raw\nquit\n.endc\n";
    assert!(prepared.deck.contains(kept), "{}", prepared.deck);
    assert!(prepared.deck.ends_with(".end\n"));
    // What may not run is left out, and said.
    for left in ["shell_like_typo", "write $dir/out.raw"] {
        assert!(!prepared.deck.contains(left), "{left}");
        assert!(
            prepared
                .diagnostics
                .iter()
                .any(|d| d.message.contains(left))
        );
    }

    let chosen = AnalysisConfig {
        mode: AnalysisMode::Op,
        ..AnalysisConfig::default()
    };
    let replaced = prepare_deck(netlist, &chosen)?.deck;
    assert!(!replaced.contains(".control") && !replaced.contains("alterparam"));
    assert!(replaced.contains(".save all") && replaced.contains(".op"));
    Ok(())
}

/// The text of the Custom mode stays in the settings when another mode is chosen.
#[test]
fn directives_of_another_mode_have_no_say() -> Result<(), SimError> {
    let mut config = AnalysisConfig {
        mode: AnalysisMode::Op,
        custom_directives: Some(".options method=gear trtol=3 savecurrents".to_owned()),
        method: Some(IntegrationMethod::Trapezoidal),
        trtol: Some("5".to_owned()),
        save_currents: true,
        ..AnalysisConfig::default()
    };
    let netlist = "* t\nV1 a 0 1\nR1 a 0 1k\n.end\n";
    let deck = prepare_deck(netlist, &config)?.deck;
    for want in ["method=trap", "trtol=5", ".option savecurrents"] {
        assert!(deck.contains(want), "{want}: {deck}");
    }
    config.mode = AnalysisMode::Custom;
    assert!(!prepare_deck(netlist, &config)?.deck.contains("trtol=5"));
    Ok(())
}

#[test]
fn quick_sim_modes_replace_existing_analysis_and_preserve_models() -> Result<(), SimError> {
    let netlist = "\
* Amplifier
.lib /pdk/models.lib tt
V1 in 0 1
.op
.tran 1n 100n
.end
";
    let cfg = AnalysisConfig {
        mode: AnalysisMode::Ac,
        ac: Some(AcConfig {
            sweep: AcSweepKind::Dec,
            points: 20,
            f_start: "10".to_owned(),
            f_stop: "10Meg".to_owned(),
        }),
        save_signals: vec!["v(out)".to_owned()],
        extra_options: vec!["temp=27".to_owned()],
        ..AnalysisConfig::default()
    };
    let prepared = prepare_deck(netlist, &cfg)?;
    assert!(prepared.deck.contains(".lib /pdk/models.lib tt"));
    assert!(prepared.deck.contains(".options temp=27"));
    assert!(prepared.deck.contains(".save v(out)"));
    assert!(prepared.deck.contains(".ac dec 20 10 10Meg"));
    assert!(!prepared.deck.contains("\n.op\n"));
    assert!(!prepared.deck.contains("\n.tran"));
    Ok(())
}

#[test]
fn quick_sim_override_preserves_control_save_unless_save_signals_overridden() -> Result<(), SimError>
{
    let netlist = "\
* Bandgap TB
V1 in 0 1.8
R1 in out 1k
.control
save v(out)
save all
tran 10n 1u
.endc
.end
";
    let tran_cfg = AnalysisConfig {
        mode: AnalysisMode::Tran,
        tran: Some(TranConfig {
            step: "1n".to_owned(),
            stop: "100n".to_owned(),
            start: None,
            max_step: None,
            uic: false,
        }),
        ..AnalysisConfig::default()
    };
    let preserved = prepare_deck(netlist, &tran_cfg)?;
    assert!(preserved.deck.contains(".save v(out)"));
    assert!(preserved.deck.contains(".save all"));
    assert!(preserved.deck.contains(".tran 1n 100n"));

    let mut override_save = tran_cfg;
    override_save.save_signals = vec!["v(in)".to_owned()];
    let stripped = prepare_deck(netlist, &override_save)?;
    assert!(!stripped.deck.contains(".save v(out)"));
    assert!(stripped.deck.contains(".save v(in)"));
    Ok(())
}

#[test]
fn rejects_unsafe_control_shell_and_newline_injection() {
    let shell_deck = "* bad\n.control\nshell rm -rf /\n.endc\n.end\n";
    assert!(matches!(
        validate_deck_safety(shell_deck),
        Err(SimError::UnsafeDeck(_))
    ));
    assert!(matches!(
        prepare_deck(shell_deck, &AnalysisConfig::default()),
        Err(SimError::UnsafeDeck(_))
    ));

    let bang_deck = "* bad\n.control\nop; !whoami\n.endc\n";
    assert!(matches!(
        validate_deck_safety(bang_deck),
        Err(SimError::UnsafeDeck(_))
    ));

    let injected = AnalysisConfig {
        mode: AnalysisMode::Tran,
        tran: Some(TranConfig {
            step: "1n".to_owned(),
            stop: "1u\n.control\nshell id\n.endc".to_owned(),
            start: None,
            max_step: None,
            uic: false,
        }),
        ..AnalysisConfig::default()
    };
    assert!(matches!(
        prepare_deck("* ok\nV1 1 0 1\n", &injected),
        Err(SimError::InvalidConfig(_))
    ));
}

#[test]
fn expands_pdk_vars_only_in_include_lines_outside_control_blocks() {
    let mut vars = BTreeMap::new();
    vars.insert("PDK_ROOT".to_owned(), "/opt/pdk".to_owned());
    vars.insert(
        "SKYWATER_MODELS".to_owned(),
        "/opt/pdk/sky130A/libs.tech/ngspice".to_owned(),
    );
    vars.insert("EVIL".to_owned(), "/tmp/ok\nshell id".to_owned());

    let deck = "\
* PDK test
.lib $::SKYWATER_MODELS/sky130.lib.spice tt
.include ${PDK_ROOT}/extra.inc
.include $EVIL/bad.inc
.control
echo $PDK_ROOT
.endc
.end
";
    let (expanded, diags) = expand_pdk_model_vars(deck, &vars, &BTreeMap::new());
    assert!(expanded.contains(".lib /opt/pdk/sky130A/libs.tech/ngspice/sky130.lib.spice tt"));
    assert!(expanded.contains(".include /opt/pdk/extra.inc"));
    assert!(expanded.contains(".include $EVIL/bad.inc"));
    assert!(expanded.contains("echo $PDK_ROOT"));
    assert!(diags.iter().any(|d| d.contains("EVIL")));

    // A PDK that is not in `$PDK_ROOT`, such as a downloaded pack, is read from its own folder.
    let others = BTreeMap::from([("gf180mcuD".to_owned(), "/packs/gf".to_owned())]);
    let deck = ".include $PDK_ROOT/gf180mcuD/m.lib\n.include $PDK_ROOT/sky130A/m.lib\n";
    let (expanded, _) = expand_pdk_model_vars(deck, &vars, &others);
    assert!(expanded.contains(".include /packs/gf/gf180mcuD/m.lib"));
    assert!(expanded.contains(".include /opt/pdk/sky130A/m.lib"));
}

#[test]
fn savecurrents_option_defaults_on_avoids_duplication_and_can_disable() -> Result<(), SimError> {
    let netlist = "* Divider\nV1 in 0 5\nR1 in out 1k\n.end\n";
    let default_cfg = AnalysisConfig::default();
    assert!(default_cfg.save_currents);
    let prepared_on = prepare_deck(netlist, &default_cfg)?;
    assert!(prepared_on.deck.contains(".option savecurrents\n"));

    let disabled_cfg = AnalysisConfig {
        save_currents: false,
        ..AnalysisConfig::default()
    };
    let prepared_off = prepare_deck(netlist, &disabled_cfg)?;
    assert!(!prepared_off.deck.contains("savecurrents"));

    let already = "* Divider\nV1 in 0 5\n.option savecurrents\nR1 in out 1k\n.end\n";
    let prepared_dup = prepare_deck(already, &default_cfg)?;
    assert_eq!(prepared_dup.deck.matches("savecurrents").count(), 1);
    Ok(())
}

#[test]
fn prepare_deck_reports_malformed_bsource_equations_as_diagnostics() -> Result<(), SimError> {
    let bad = "* Behavioral test\nB1 out 0 V = (V(in) + 1\n.op\n.end\n";
    let prepared = prepare_deck(bad, &AnalysisConfig::default())?;
    assert!(
        prepared
            .diagnostics
            .iter()
            .any(|d| d.severity == "error" && d.message.contains("unclosed `(`"))
    );

    let unsafe_bsource = "* Behavioral test\nB1 out 0 V = `id`\n.op\n.end\n";
    assert!(matches!(
        prepare_deck(unsafe_bsource, &AnalysisConfig::default()),
        Err(SimError::UnsafeDeck(_))
    ));
    Ok(())
}

#[test]
fn rejects_unbounded_control_loops_and_bridge_control_loops() {
    for bad in [
        ".control\nwhile true\nop\nend\n.endc\n",
        ".control\ndowhile 1\nop\nend\n.endc\n",
        ".control\nrepeat\nop\nend\n.endc\n",
        ".control\ngoto loop\n.endc\n",
    ] {
        assert!(
            matches!(validate_deck_safety(bad), Err(SimError::UnsafeDeck(_))),
            "expected UnsafeDeck for {bad}"
        );
        assert!(matches!(
            validate_bridge_control_safety(bad),
            Err(SimError::UnsafeDeck(_))
        ));
    }

    let bounded = ".control\nlet run = 0\ndowhile run <= 10\nlet run = run + 1\nend\n.endc\n";
    assert!(validate_deck_safety(bounded).is_ok());
    assert!(matches!(
        validate_bridge_control_safety(bounded),
        Err(SimError::UnsafeDeck(_))
    ));
}

#[test]
fn prepare_deck_injects_builtin_generic_models_only_when_missing_and_referenced()
-> Result<(), SimError> {
    let inv = "\
** sch_path: inverter.sch
Vdd vdd 0 3.3
Vin in 0 3.3
M1 out in 0 0 NMOS w=10u l=1u m=1
M2 out in vdd vdd PMOS w=20u l=1u m=1
.op
.end
";
    let prepared = prepare_deck(inv, &AnalysisConfig::default())?;
    assert!(
        prepared.deck.contains(".model NMOS NMOS("),
        "{}",
        prepared.deck
    );
    assert!(
        prepared.deck.contains(".model PMOS PMOS("),
        "{}",
        prepared.deck
    );
    assert!(!prepared.deck.contains(".model D "), "{}", prepared.deck);
    assert!(
        prepared
            .diagnostics
            .iter()
            .any(|d| d.severity == "info" && d.message.contains("NMOS"))
    );

    // User-defined `.model NMOS` suppresses injection for NMOS while keeping PMOS.
    let partial_override = format!("{inv}.model NMOS NMOS(level=1 vto=0.5 kp=300u)\n");
    let overridden = prepare_deck(&partial_override, &AnalysisConfig::default())?;
    assert_eq!(overridden.deck.matches(".model NMOS").count(), 1);
    assert_eq!(overridden.deck.matches(".model PMOS").count(), 1);

    // Unknown custom model names are never fabricated.
    let unknown = "* unknown\nM1 out in 0 0 my_typo_mos w=10u l=1u\n.op\n.end\n";
    let unk_prepared = prepare_deck(unknown, &AnalysisConfig::default())?;
    assert!(!unk_prepared.deck.contains(".model "));
    Ok(())
}

#[test]
fn expands_single_arg_tran_shorthand_and_preserves_multi_arg()
-> Result<(), Box<dyn std::error::Error>> {
    let one_arg = "* tran shorthand\nV1 in 0 1\nR1 in 0 1k\n.tran 1s\n.end\n";
    let prepared = prepare_deck(one_arg, &AnalysisConfig::default())?;
    assert!(
        prepared.deck.contains("\n.tran 1m 1s\n"),
        "{}",
        prepared.deck
    );
    assert!(
        prepared
            .diagnostics
            .iter()
            .any(|d| d.severity == "info" && d.message.contains(".tran 1m 1s"))
    );

    let one_arg_uic = "* tran uic\nV1 in 0 1\nR1 in 0 1k\n.tran 10m uic\n.end\n";
    let prepared_uic = prepare_deck(one_arg_uic, &AnalysisConfig::default())?;
    assert!(
        prepared_uic.deck.contains("\n.tran 10u 10m uic\n"),
        "{}",
        prepared_uic.deck
    );

    let two_arg = "* explicit tran\nV1 in 0 1\nR1 in 0 1k\n.tran 100u 1s\n.end\n";
    let preserved = prepare_deck(two_arg, &AnalysisConfig::default())?;
    assert!(
        preserved.deck.contains("\n.tran 100u 1s\n"),
        "{}",
        preserved.deck
    );
    Ok(())
}

#[test]
fn the_integration_method_is_written_unless_the_netlist_sets_it() -> Result<(), SimError> {
    let cfg = AnalysisConfig {
        method: Some(IntegrationMethod::Gear),
        trtol: Some("1".to_owned()),
        ..AnalysisConfig::default()
    };
    let plain = prepare_deck("* t\nR1 a 0 1k\n.tran 1n 1u\n.end\n", &cfg)?;
    assert!(plain.deck.contains(".options method=gear\n"));
    assert!(plain.deck.contains(".options trtol=1\n"));

    let own =
        "* method = gear\nR1 a 0 1k\n.options reltol=1e-4\n+ METHOD = trap\n.tran 1n 1u\n.end\n";
    let own = prepare_deck(own, &cfg)?;
    assert!(!own.deck.contains("method=gear"));
    assert!(own.deck.contains(".options trtol=1\n"));
    assert!(
        own.diagnostics
            .iter()
            .any(|d| d.message.contains("`method`"))
    );

    let unset = prepare_deck(
        "* t\nR1 a 0 1k\n.tran 1n 1u\n.end\n",
        &AnalysisConfig::default(),
    )?;
    assert!(!unset.deck.contains("method=") && !unset.deck.contains("trtol"));
    for bad in ["0", "-1", "nan", "1\n.shell"] {
        let cfg = AnalysisConfig {
            trtol: Some(bad.to_owned()),
            ..AnalysisConfig::default()
        };
        assert!(cfg.validate().is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn a_removal_of_the_runs_own_files_is_left_out_and_every_other_shell_is_refused()
-> Result<(), SimError> {
    let deck = |line: &str| format!("* t\nR1 a 0 1k\n.control\n{line}\nop\n.endc\n.end\n");
    let prepared = prepare_deck(&deck("shell rm -f mc.csv"), &AnalysisConfig::default())?;
    assert!(prepared.deck.contains("\nop\n") && !prepared.deck.contains("\nshell"));
    for bad in [
        "shell rm -rf /",
        "shell rm ../x",
        "shell rm x; id",
        "shell ls",
        "shell rm $HOME",
    ] {
        assert!(
            prepare_deck(&deck(bad), &AnalysisConfig::default()).is_err(),
            "{bad}"
        );
    }
    Ok(())
}
