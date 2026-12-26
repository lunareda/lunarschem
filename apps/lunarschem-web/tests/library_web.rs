// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_web::library_web` through the public API.

use lunarschem_engine::LibraryKind;
use lunarschem_ui_egui::LunarSchemUi;
use lunarschem_web::file_io::WebPickedFile;
use lunarschem_web::library_web::WebLibraryHost;
use serde_json::json;

#[test]
fn ingests_web_pdk_bundle_searches_inspects_and_removes() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut host = WebLibraryHost::new();

    let files = vec![
        WebPickedFile::from_bytes(
            "sky130_fd_pr/nfet_01v8.sym",
            b"v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=nmos\ntemplate=\"name=M1 model=sky130_fd_pr__nfet_01v8 L=0.15 W=1\"}\nV {}\nS {}\nE {}\nB 5 -2.5 -2.5 2.5 2.5 {name=D dir=inout}\n".to_vec(),
            None,
        ),
        WebPickedFile::from_bytes(
            "models/sky130.lib.spice",
            b".lib tt\n.endl tt\n".to_vec(),
            None,
        ),
        WebPickedFile::from_bytes("README.txt", b"ignored".to_vec(), None),
    ];

    let summary = host.ingest_library_files(&mut ui, "sky130A".to_owned(), files)?;
    assert_eq!(summary.kind, LibraryKind::Pdk);
    assert_eq!(summary.symbol_count, 1);
    assert_eq!(summary.model_count, 1);
    assert_eq!(summary.skipped_count, 1);

    let search = ui
        .session
        .execute("lib.search", &json!({ "query": "nfet_01v8" }))
        .map_err(|e| e.to_string())?;
    assert_eq!(
        search["items"][0]["id"].as_str(),
        Some("sky130_fd_pr/nfet_01v8.sym")
    );

    let inspected = ui
        .session
        .execute(
            "lib.inspect",
            &json!({ "id": "sky130_fd_pr/nfet_01v8.sym" }),
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(inspected["pin_count"].as_u64(), Some(1));

    assert!(host.remove_bundle(&mut ui, "sky130A"));
    assert_eq!(host.bundle_count(), 0);
    assert!(
        ui.session
            .execute(
                "lib.inspect",
                &json!({ "id": "sky130_fd_pr/nfet_01v8.sym" })
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn bundle_registers_subcircuit_schematics_scripts_and_xschemrc() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut host = WebLibraryHost::new();

    let sub_sym = b"v {xschem version=3.4.8 file_version=1.2}\nK {type=subcircuit\nformat=\"@name @pinlist @symname\"\ntemplate=\"name=X1\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=A dir=in}\n";
    let sub_sch = b"v {xschem version=3.4.8 file_version=1.2}\nC {devices/ipin.sym} -20 0 0 0 {name=pA lab=A}\nC {devices/res.sym} 0 0 0 0 {name=R1 value=1k m=1}\nN -20 0 0 0 {lab=A}\n";
    let xschemrc = b"set SKYWATER_MODELS /pdk/sky130A/libs.tech/ngspice\n";
    let gen_tcl = b"puts \"v {xschem version=3.4.8 file_version=1.2}\\nK {type=resistor\\nformat=\\\"@name @pinlist @value\\\"\\ntemplate=\\\"name=R1 value=1k\\\"}\"\n";

    let summary = host.ingest_library_files(
        &mut ui,
        "sky130A".to_owned(),
        vec![
            WebPickedFile::from_bytes("sub/block.sym", sub_sym.to_vec(), None),
            WebPickedFile::from_bytes("sub/block.sch", sub_sch.to_vec(), None),
            WebPickedFile::from_bytes("xschemrc", xschemrc.to_vec(), None),
            WebPickedFile::from_bytes("generators/gen.tcl", gen_tcl.to_vec(), None),
        ],
    )?;
    assert_eq!(summary.symbol_count, 1);
    assert_eq!(summary.schematic_count, 1);
    assert_eq!(summary.script_count, 2);

    let top = "v {xschem version=3.4.8 file_version=1.2}\nC {sub/block.sym} 0 0 0 0 {name=X1}\nC {devices/code.sym} 40 0 0 0 {name=LIB value=\"tcleval(.lib $::SKYWATER_MODELS/sky130.lib.spice tt)\"}\n";
    ui.load_document_text("top.sch", top)?;
    let net = ui
        .session
        .execute("netlist.spice", &json!({}))
        .map_err(|e| e.to_string())?;
    let spice = net["spice"].as_str().ok_or("missing spice")?;
    assert!(spice.contains(".subckt block A"), "got:\n{spice}");
    assert!(
        spice.contains(".lib /pdk/sky130A/libs.tech/ngspice/sky130.lib.spice tt"),
        "got:\n{spice}"
    );
    let desc = ui
        .session
        .execute("hier.descend", &json!({ "instance": "X1" }))
        .map_err(|e| e.to_string())?;
    assert_eq!(desc["depth"], json!(1));
    Ok(())
}

/// The simulator finds an imported PDK in the folder of the run, not at the root of a disk.
#[test]
fn an_imported_pdk_is_found_in_the_folder_of_the_run() -> Result<(), String> {
    let mut ui = LunarSchemUi::new();
    let mut host = WebLibraryHost::new();
    host.ingest_library_files(
        &mut ui,
        "sky130-core".to_owned(),
        vec![
            WebPickedFile::from_bytes(
                "sky130A/libs.tech/xschem/xschemrc",
                b"set SKYWATER_MODELS ${PDK_ROOT}/${PDK}/libs.tech/combined\n".to_vec(),
                None,
            ),
            WebPickedFile::from_bytes(
                "sky130A/libs.tech/combined/sky130.lib.spice",
                b"* models\n".to_vec(),
                None,
            ),
        ],
    )?;
    let top = "v {xschem version=3.4.8 file_version=1.2}\nC {devices/code.sym} 0 0 0 0 {name=LIB value=\"tcleval(.lib $::SKYWATER_MODELS/sky130.lib.spice tt)\"}\n";
    ui.load_document_text("top.sch", top)?;
    let net = ui
        .session
        .execute("netlist.spice", &json!({}))
        .map_err(|e| e.to_string())?;
    let spice = net["spice"].as_str().ok_or("missing spice")?;
    let mounted = &host.model_files_snapshot()[0].0;
    assert!(
        spice.contains(&format!(".lib {mounted} tt")),
        "{mounted} is not read by:\n{spice}"
    );
    Ok(())
}
