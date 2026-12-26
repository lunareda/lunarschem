// SPDX-License-Identifier: GPL-3.0-or-later
use ferroschem_sim::corners::*;
#[allow(unused_imports)]
use ferroschem_sim::*;

#[test]
fn default_pvt_corners_provides_tt_ff_ss_preset_and_validates()
-> Result<(), Box<dyn std::error::Error>> {
    let pvt = default_pvt_corners();
    assert_eq!(pvt.len(), 3);
    assert_eq!(pvt[0].name, "tt");
    assert_eq!(pvt[0].temp_c, Some(27.0));
    assert_eq!(pvt[0].lib_section.as_deref(), Some("tt"));
    assert!(pvt[0].enabled);

    assert_eq!(pvt[1].name, "ff");
    assert_eq!(pvt[1].temp_c, Some(-40.0));
    assert_eq!(pvt[1].lib_section.as_deref(), Some("ff"));
    assert!(pvt[1].enabled);

    assert_eq!(pvt[2].name, "ss");
    assert_eq!(pvt[2].temp_c, Some(125.0));
    assert_eq!(pvt[2].lib_section.as_deref(), Some("ss"));
    assert!(pvt[2].enabled);

    validate_corners(&pvt)?;
    Ok(())
}

#[test]
fn apply_corner_to_deck_rewrites_lib_temp_param_and_extra_directives()
-> Result<(), Box<dyn std::error::Error>> {
    let base_deck = "\
* Corner Sweep Deck
.lib \"/pdk/sky/libs.tech/ngspice/sky.lib.spice\" tt
.lib /pdk/other/corner_models.lib nom
.TEMP 25
V1 vdd 0 DC 1.8
R1 vdd out 1k
.tran 1n 50n
.end
";
    let mut ff = CornerSpec::new("ff");
    ff.temp_c = Some(-40.0);
    ff.lib_section = Some("ff".to_owned());
    ff.params.insert("vdd_val".to_owned(), "1.98".to_owned());
    ff.params.insert("r_scale".to_owned(), "0.85".to_owned());
    ff.extra_directives
        .push(".option abstol=1e-12 reltol=1e-4".to_owned());

    let rewritten = apply_corner_to_deck(base_deck, &ff)?;
    assert!(
        rewritten.contains(".lib \"/pdk/sky/libs.tech/ngspice/sky.lib.spice\" ff"),
        "expected quoted .lib rewritten, got:\n{rewritten}"
    );
    assert!(
        rewritten.contains(".lib /pdk/other/corner_models.lib ff"),
        "expected unquoted .lib rewritten, got:\n{rewritten}"
    );
    assert!(!rewritten.contains(".TEMP 25"));
    assert!(rewritten.contains(".temp -40"));
    assert!(rewritten.contains(".param r_scale=0.85 vdd_val=1.98"));
    assert!(rewritten.contains(".option abstol=1e-12 reltol=1e-4"));

    // Cards must appear before `.end`.
    let temp_pos = rewritten.find(".temp -40").ok_or("missing .temp")?;
    let end_pos = rewritten.find(".end").ok_or("missing .end")?;
    assert!(temp_pos < end_pos);

    // Also verifies injection before `.control` when `.temp` was absent.
    let ctrl_deck = "* Ctrl\nV1 a 0 1\n.control\nop\n.endc\n.end\n";
    let mut ss = CornerSpec::new("ss");
    ss.temp_c = Some(125.0);
    let rewritten_ctrl = apply_corner_to_deck(ctrl_deck, &ss)?;
    let ss_temp = rewritten_ctrl
        .find(".temp 125")
        .ok_or("missing .temp 125")?;
    let ctrl_pos = rewritten_ctrl.find(".control").ok_or("missing .control")?;
    assert!(ss_temp < ctrl_pos);
    Ok(())
}

#[test]
fn validate_corners_and_apply_reject_unsafe_directives_and_invalid_fields() {
    // Unsafe `.control` / `shell` in extra_directives
    let mut unsafe_shell = CornerSpec::new("bad_shell");
    unsafe_shell
        .extra_directives
        .push(".control\nshell whoami\n.endc".to_owned());
    assert!(matches!(
        validate_corners(&[unsafe_shell.clone()]),
        Err(SimError::UnsafeDeck(_))
    ));
    assert!(matches!(
        apply_corner_to_deck("* ok\n.op\n.end\n", &unsafe_shell),
        Err(SimError::UnsafeDeck(_))
    ));

    // Backtick command injection inside `.control`
    let mut unsafe_backtick = CornerSpec::new("bad_tick");
    unsafe_backtick
        .extra_directives
        .push(".control\necho `id`\n.endc".to_owned());
    assert!(matches!(
        validate_corners(&[unsafe_backtick]),
        Err(SimError::UnsafeDeck(_))
    ));

    // Bang shell escape inside `.control`
    let mut unsafe_bang = CornerSpec::new("bad_bang");
    unsafe_bang
        .extra_directives
        .push(".control\n!rm -rf /tmp/x\n.endc".to_owned());
    assert!(matches!(
        validate_corners(&[unsafe_bang]),
        Err(SimError::UnsafeDeck(_))
    ));

    // Unsafe lib_section or parameter value
    let mut bad_sec = CornerSpec::new("bad_sec");
    bad_sec.lib_section = Some("tt;shell id".to_owned());
    assert!(matches!(
        validate_corners(&[bad_sec]),
        Err(SimError::InvalidConfig(_))
    ));

    let mut bad_param = CornerSpec::new("bad_param");
    bad_param
        .params
        .insert("vdd".to_owned(), "1.8`id`".to_owned());
    assert!(matches!(
        validate_corners(&[bad_param]),
        Err(SimError::InvalidConfig(_))
    ));

    // Out-of-range temperature
    let mut bad_temp = CornerSpec::new("bad_temp");
    bad_temp.temp_c = Some(-300.0);
    assert!(matches!(
        validate_corners(&[bad_temp]),
        Err(SimError::InvalidConfig(_))
    ));

    // Empty corner name
    let empty_name = CornerSpec::new("   ");
    assert!(matches!(
        validate_corners(&[empty_name]),
        Err(SimError::InvalidConfig(_))
    ));

    // Too many corners (> MAX_CORNERS)
    let too_many: Vec<CornerSpec> = (0..=MAX_CORNERS)
        .map(|i| CornerSpec::new(format!("c{i}")))
        .collect();
    assert!(matches!(
        validate_corners(&too_many),
        Err(SimError::LimitExceeded(_))
    ));
}

#[test]
fn corner_switch_leaves_imported_board_models_alone() -> Result<(), Box<dyn std::error::Error>> {
    let deck = "* t\n.lib \"pdk.lib\" tt\n* ferroschem board model begin\n.lib \"vendor.lib\" typ\n* ferroschem board model end\n.end\n";
    let corner = CornerSpec {
        lib_section: Some("ss".into()),
        ..default_pvt_corners()[2].clone()
    };
    let out = apply_corner_to_deck(deck, &corner)?;
    assert!(out.contains(".lib \"pdk.lib\" ss"), "{out}");
    assert!(out.contains(".lib \"vendor.lib\" typ"), "{out}");
    Ok(())
}

/// A corner named `ff` with no model section ran the typical models under the name `ff`
/// (found driving a SKY130 corner sweep from the CLI); such a set is refused, and named
/// sections still give one deck per corner.
#[test]
fn corners_that_would_run_the_same_deck_are_refused() -> Result<(), Box<dyn std::error::Error>> {
    let deck = "* tb\n.lib /pdk/sky130.lib.spice tt\n.dc V1 0 1.8 0.01\n.end\n";
    let named = [
        CornerSpec::new("tt"),
        CornerSpec::new("ff"),
        CornerSpec::new("ss"),
    ];
    let err = corner_decks(deck, &named)
        .err()
        .ok_or("corners without sections must be refused")?;
    assert!(err.to_string().contains("`tt` and `ff`"), "{err}");

    let decks = corner_decks(deck, &default_pvt_corners())?;
    assert_eq!(decks.len(), 3);
    assert!(
        decks
            .get(1)
            .is_some_and(|d| d.contains("sky130.lib.spice ff"))
    );
    Ok(())
}

#[test]
fn runs_side_by_side_answer_in_the_order_asked() {
    let items: Vec<u64> = (0..24).collect();
    let answers = run_each(&items, |n| {
        std::thread::sleep(std::time::Duration::from_millis((24 - n) % 5));
        // A batch inside a batch works through its own items.
        run_each(&[*n, *n], |m| m * 2).iter().sum::<u64>()
    });
    assert_eq!(answers, items.iter().map(|n| n * 4).collect::<Vec<_>>());
}

#[test]
fn a_run_loads_only_the_definitions_the_circuit_reaches() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("ferroschem-trim-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("pdk.lib"),
        ".lib tt\n.param k=1\n.include dev.spice\n.endl tt\n.lib ss\n.param k=2\n.endl\n",
    )?;
    std::fs::write(
        dir.join("dev.spice"),
        ".model core.0 nmos level=1\n.model core.1 nmos\n+ level=1\n.subckt nfet d g s b\nm1 d g s b core\n.ends\n\
         .subckt rf_nfet d g s b\nm1 d g s b other\n.ends\n.model other nmos level=1\n",
    )?;
    let deck = "* t\n.lib \"pdk.lib\" tt\nx1 a b c d nfet w=1\n.end\n";
    let out = ferroschem_sim::trim::trim_deck(deck, &dir, &[]).unwrap_or_default();
    for kept in [".param k=1", "core.0", "+ level=1", ".subckt nfet"] {
        assert!(out.contains(kept), "{kept} is missing:\n{out}");
    }
    for gone in ["rf_nfet", ".model other", "k=2", ".lib", ".include"] {
        assert!(!out.contains(gone), "{gone} stayed:\n{out}");
    }
    assert!(ferroschem_sim::trim::trim_deck("* t\n.lib pdk.lib ff\n.end\n", &dir, &[]).is_none());
    std::fs::remove_dir_all(dir)
}

#[test]
fn a_multiplier_of_one_is_left_off_where_ngspice_would_trip_on_it() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("ferroschem-cap-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("caps.spice"),
        ".subckt moscap a b\nc1 a b c='1p*v(a,b)'\n.ends\n.subckt plain a b\nc1 a b 1p\n.ends\n.subckt diode a b l=1\n.param area={l*l}\nr1 a b {area}\n.ends\n",
    )?;
    let deck = "* t\n.include caps.spice\nx1 a 0 moscap m=1\nx2 a 0 plain m=1\nx3 a 0 moscap m=2\nx4 a 0 diode l=2 m=1\n.end\n";
    let out = ferroschem_sim::trim::trim_deck(deck, &dir, &[]).unwrap_or_default();
    for want in [
        "x1 a 0 moscap\n",
        "x2 a 0 plain m=1\n",
        "x3 a 0 moscap m=2\n",
        "x4 a 0 diode l=2\n",
    ] {
        assert!(out.contains(want), "{want} is missing:\n{out}");
    }
    std::fs::remove_dir_all(dir)
}

#[test]
fn a_missing_save_file_is_written_from_the_transistors_of_the_circuit() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("ferroschem-save-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("models"))?;
    std::fs::write(
        dir.join("models/dev.lib"),
        ".lib tt\n.subckt nfet d g s b\nnfet d g s b nmos_psp\n.ends\n.subckt res a b\nnres a b rmod\n.ends\n.endl\n",
    )?;
    let init = "setcs sourcepath = ( $sourcepath $PDK_ROOT/$PDK )\n";
    let root = dir.to_string_lossy().into_owned();
    let search = ferroschem_sim::saves::source_dirs(init, |name| {
        Some(if name == "PDK" {
            "models".to_owned()
        } else {
            root.clone()
        })
    });
    let deck = "* t\n.lib dev.lib tt\n.include tb.save\n.subckt cell d\nxm2 d d 0 0 nfet w=1\n.ends\n\
                xm1 a b 0 0 nfet w=1\nx1 a cell\nxr a 0 res\n.end\n";
    let out =
        ferroschem_sim::saves::supply_save_file(deck, &dir, &dir, &search).unwrap_or_default();
    assert!(
        out.contains("devices.save") && !out.contains("tb.save"),
        "{out}"
    );
    let saves = std::fs::read_to_string(dir.join("devices.save"))?;
    for want in [
        ".save all\n",
        ".save @n.xm1.nfet[gm]\n",
        ".save @n.x1.xm2.nfet[vth]\n",
    ] {
        assert!(saves.contains(want), "{want} is missing:\n{saves}");
    }
    assert!(!saves.contains("nres"), "{saves}");
    // A file that is there is left alone.
    std::fs::write(dir.join("tb.save"), "")?;
    assert!(ferroschem_sim::saves::supply_save_file(deck, &dir, &dir, &search).is_none());
    std::fs::remove_dir_all(dir)
}
