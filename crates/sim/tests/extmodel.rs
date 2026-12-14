// SPDX-License-Identifier: GPL-3.0-or-later
//! External model import: read, convert, build the test circuit, and (where
//! ngspice is installed) run it and judge the result.
use ferroschem_sim::extmodel::testbench::{TESTBENCH_TIMEOUT_MS, build_testbench, judge};
use ferroschem_sim::extmodel::{
    ArchiveLimits, PartKind, apply_conversions, inspect_model_text, read_zip,
};
use ferroschem_sim::{NativeNgspiceBackend, SimBackend, SimRequest, parse_raw_bytes};

type R = Result<(), Box<dyn std::error::Error>>;

const OPAMP: &str = include_str!("fixtures/extmodel/vendor_opamp.lib");
const DISCRETES: &str = include_str!("fixtures/extmodel/diode_bjt.mod");
const REG_REF: &str = include_str!("fixtures/extmodel/regulator_ref.lib");
const BUNDLE: &[u8] = include_bytes!("fixtures/extmodel/bundle.zip");

/// Convert `text`, then build and (with ngspice present) run every entry's test circuit.
/// Returns the part kinds seen, in file order.
fn check_file(name: &str, text: &str) -> Result<Vec<PartKind>, Box<dyn std::error::Error>> {
    let converted = apply_conversions(text, &[], false)?;
    let summary = inspect_model_text(name, &converted.text)?;
    assert!(summary.is_safe(), "{name}: {:?}", summary.issues);
    let backend = NativeNgspiceBackend::default();
    let have_ngspice = backend.probe_version().is_ok();
    let mut kinds = Vec::new();
    for entry in &summary.entries {
        kinds.push(entry.part_kind);
        let bench = build_testbench(entry, &converted.text, None)?;
        if !have_ngspice {
            continue;
        }
        let out = backend.run(&SimRequest {
            deck: bench.deck.clone(),
            timeout_ms: TESTBENCH_TIMEOUT_MS,
            working_dir: None,
            extra_files: Vec::new(),
            spiceinit: None,
            cosim: Default::default(),
        })?;
        let data = parse_raw_bytes(&out.raw_bytes).ok();
        let verdict = judge(&bench, data.as_ref(), &out.log);
        assert!(
            verdict.passed,
            "{name} {}: {verdict:#?}\n{}",
            entry.name, bench.deck
        );
    }
    Ok(kinds)
}

#[test]
fn vendor_style_opamp_converts_and_follows_its_input() -> R {
    assert_eq!(check_file("vendor_opamp.lib", OPAMP)?, [PartKind::OpAmp]);
    Ok(())
}

#[test]
fn discrete_models_convert_and_pass_their_sweeps() -> R {
    assert_eq!(
        check_file("diode_bjt.mod", DISCRETES)?,
        [PartKind::Diode, PartKind::Npn, PartKind::Pnp]
    );
    Ok(())
}

#[test]
fn regulator_reference_and_power_mosfet_pass() -> R {
    assert_eq!(
        check_file("regulator_ref.lib", REG_REF)?,
        [PartKind::Regulator, PartKind::Reference, PartKind::Nmos]
    );
    Ok(())
}

#[test]
fn zipped_bundle_gives_back_its_model_files() -> R {
    let contents = read_zip(BUNDLE, ArchiveLimits::default())?;
    let model = contents
        .files
        .iter()
        .find(|f| f.path == "models/diode_bjt.mod")
        .ok_or("model missing")?;
    assert_eq!(model.text, DISCRETES);
    assert!(contents.skipped.iter().any(|(p, _)| p == "datasheet.pdf"));
    Ok(())
}
