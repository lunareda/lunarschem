// SPDX-License-Identifier: GPL-3.0-or-later
//! The Import Model File steps, from a picked file to a part in every tab.

use super::*;
use ferroschem_core::SymbolResolver;
use ferroschem_sim::{NativeNgspiceBackend, SimBackend, SimRequest};

const OPAMP: &str = include_str!("../../../../sim/tests/fixtures/extmodel/vendor_opamp.lib");

#[test]
fn text_and_zip_become_the_right_parameter() -> Result<(), String> {
    let text = content_params("a.lib", b".model d1 d(is=1e-14)")?;
    assert!(text.contains_key("text"));
    let zip = content_params("b.zip", b"PK\x03\x04rest")?;
    assert!(zip.contains_key("archive_base64"));
    assert!(content_params("c.lib", &[0xff, 0xfe, 0x00]).is_err());
    assert_eq!(file_stem("dir/Vendor Parts.lib"), "Vendor Parts");
    Ok(())
}

/// Run the test circuit the dialog asked for, as a desktop host would.
fn run_requested_test(ui: &mut FerroSchemUi) -> Result<bool, String> {
    let backend = NativeNgspiceBackend::default();
    if backend.probe_version().is_err() {
        return Ok(false);
    }
    for request in ui.drain_platform_requests() {
        if let PlatformRequest::RunSimulation {
            run_id,
            tab_id,
            deck,
            timeout_ms,
            ..
        } = request
        {
            let out = backend
                .run(&SimRequest {
                    deck,
                    timeout_ms,
                    working_dir: None,
                    extra_files: Vec::new(),
                    spiceinit: None,
                    cosim: ferroschem_sim::CosimRun::default(),
                })
                .map_err(|e| e.to_string())?;
            ui.deliver_sim_result(
                run_id,
                tab_id,
                Ok(SimDelivery {
                    raw_bytes: out.raw_bytes,
                    log: out.log,
                    simulator_version: out.simulator_version,
                    duration_ms: None,
                    digital_vcd: None,
                }),
            );
        }
    }
    Ok(true)
}

#[test]
fn picked_opamp_is_tested_reviewed_and_reaches_every_tab() -> Result<(), String> {
    let mut ui = FerroSchemUi::new();
    let first = ui.tab_summaries().first().map(|t| t.id).ok_or("tab")?;
    // Imported while the second tab is shown.
    ui.open_new_tab();
    ui.deliver_model_file("vendor_opamp.lib", OPAMP.as_bytes().to_vec());
    let state = &ui.model_import;
    assert!(state.is_open());
    assert_eq!(state.entry_name(), Some("GENOPA"));
    assert!(state.entry_is_subckt());
    assert_eq!(state.roles.len(), 5);
    assert_eq!(state.library, "vendor_opamp");
    ui.model_import.approve_all = true;

    ui.start_model_test();
    assert!(matches!(ui.model_import.test, ModelTest::Running { .. }));
    if run_requested_test(&mut ui)? {
        let ModelTest::Done(verdict) = &ui.model_import.test else {
            return Err(format!("test did not finish: {:?}", ui.model_import.test));
        };
        assert_eq!(verdict["passed"], Value::Bool(true), "{verdict}");
    }

    ui.preview_model_import();
    let preview = ui.model_import.preview.clone().ok_or("no preview")?;
    assert_eq!(preview["applied"], Value::Bool(false));
    assert!(
        ui.session
            .library
            .resolve_symbol("downloaded/vendor_opamp/GENOPA.sym")
            .is_none()
    );

    ui.apply_model_import();
    assert!(!ui.model_import.is_open());
    assert!(
        ui.session
            .library
            .resolve_symbol("downloaded/vendor_opamp/GENOPA.sym")
            .is_some()
    );
    let stored = ui
        .drain_platform_requests()
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::StoreDownloadedModels { models } => Some(models),
            _ => None,
        })
        .ok_or("models were not handed to the host")?;
    assert_eq!(stored.len(), 1);

    // The tab that was open already, and a new one, have the part too.
    let index = ui
        .tab_summaries()
        .iter()
        .position(|t| t.id == first)
        .ok_or("tab")?;
    assert!(ui.switch_tab(index));
    assert!(
        ui.session
            .library
            .resolve_symbol("downloaded/vendor_opamp/GENOPA.sym")
            .is_some()
    );
    ui.open_new_tab();
    assert!(
        ui.session
            .library
            .resolve_symbol("downloaded/vendor_opamp/GENOPA.sym")
            .is_some()
    );

    // After a restart, the host gives the kept files back.
    let mut fresh = FerroSchemUi::new();
    fresh.restore_downloaded_models(stored);
    assert!(
        fresh
            .session
            .library
            .resolve_symbol("downloaded/vendor_opamp/GENOPA.sym")
            .is_some()
    );
    Ok(())
}

#[test]
fn unreadable_file_is_reported_and_no_dialog_opens() {
    let mut ui = FerroSchemUi::new();
    ui.deliver_model_file("photo.lib", vec![0xff, 0xd8, 0xff, 0x00]);
    assert!(!ui.model_import.is_open());
    assert!(ui.last_error().is_some_and(|e| e.contains("photo.lib")));
}

#[test]
fn test_without_ngspice_shows_how_to_install_it() -> Result<(), String> {
    let mut ui = FerroSchemUi::new();
    ui.deliver_model_file("vendor_opamp.lib", OPAMP.as_bytes().to_vec());
    ui.start_model_test();
    let missing = NativeNgspiceBackend::with_binary("/no-such-folder/ferroschem-test/ngspice");
    let deck = ui
        .drain_platform_requests()
        .into_iter()
        .find_map(|r| match r {
            PlatformRequest::RunSimulation { deck, .. } => Some(deck),
            _ => None,
        })
        .ok_or("no test run requested")?;
    let error = missing
        .run(&SimRequest {
            deck,
            timeout_ms: 5_000,
            working_dir: None,
            extra_files: Vec::new(),
            spiceinit: None,
            cosim: ferroschem_sim::CosimRun::default(),
        })
        .err()
        .ok_or("a missing ngspice ran")?;
    // The desktop host hands the error over as text, as here.
    ui.finish_model_test(Err(error.to_string()));
    assert!(matches!(ui.model_import.test, ModelTest::NgspiceMissing));
    Ok(())
}
