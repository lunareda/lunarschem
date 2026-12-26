// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_core::Point;

use lunarschem_ui_egui::app::tabs::*;
#[allow(unused_imports)]
use lunarschem_ui_egui::*;

#[test]
fn infers_export_format_and_netlist_filenames() {
    assert_eq!(infer_export_format("amp.sch"), "xschem");
    assert_eq!(infer_export_format("/tmp/RES.SYM"), "xschem");
    assert_eq!(infer_export_format("amp.lsch"), "native");
    assert_eq!(infer_export_format("res.lsym"), "native");
    assert_eq!(
        suggested_netlist_name(Some("dir/rc_lowpass.lsch"), NetlistExportFormat::Spice),
        "rc_lowpass.cir"
    );
    assert_eq!(
        suggested_netlist_name(Some("dir/rc_lowpass.lsch"), NetlistExportFormat::Verilog),
        "rc_lowpass.v"
    );
    assert_eq!(
        suggested_netlist_name(Some("dir/rc_lowpass.lsch"), NetlistExportFormat::Vhdl),
        "rc_lowpass.vhdl"
    );
    assert_eq!(
        suggested_netlist_name(None, NetlistExportFormat::Spice),
        "design.cir"
    );
    assert_eq!(file_name_from_path("/a/b/top.sch"), "top.sch");
    assert_eq!(current_native_name("tb_amp.fsch"), "tb_amp.lsch");
    assert_eq!(current_native_name("amp.sch"), "amp.sch");
}

#[test]
fn tabs_preserve_independent_sessions_cameras_and_dirty_state() {
    let mut ui = LunarSchemUi::new();
    let tab1_id = ui.active_tab_id();
    assert_eq!(ui.tab_count(), 1);
    assert!(!ui.is_active_dirty());

    ui.camera.pan_by_screen(Point::new(42.0, -18.0));
    let tab1_offset = ui.camera.offset;
    ui.set_active_source_path(Some("/tmp/sample.lsch".to_owned()));

    let tab2_id = ui.open_new_tab();
    assert_ne!(tab1_id, tab2_id);
    assert_eq!(ui.tab_count(), 2);
    assert_eq!(ui.active_tab_index(), 1);
    assert!(!ui.is_active_dirty());

    // Edit tab 2 -> dirty becomes true; tab 1 stays clean.
    ui.commit_wire(
        Point::new(0.0, 0.0),
        Point::new(40.0, 0.0),
        lunarschem_ui_egui::app::types::WireElbowMode::HorizontalFirst,
    );
    assert!(ui.is_active_dirty());
    let summaries = ui.tab_summaries();
    assert_eq!(summaries.len(), 2);
    assert!(!summaries[0].dirty);
    assert!(summaries[1].dirty);

    // Save As intent when source_path is None; SaveFile once saved with path.
    ui.request_save();
    assert!(matches!(
        ui.drain_platform_requests().as_slice(),
        [PlatformRequest::SaveFileAsDialog { tab_id, .. }] if *tab_id == tab2_id
    ));
    assert!(ui.mark_tab_saved(tab2_id, Some("/tmp/new_design.sch".to_owned())));
    assert!(!ui.is_active_dirty());
    assert_eq!(ui.session.document_name.as_deref(), Some("new_design.sch"));

    // Switch back to tab 1 -> camera and source_path restored verbatim.
    assert!(ui.switch_tab(0));
    assert_eq!(ui.active_tab_id(), tab1_id);
    assert!((ui.camera.offset.x - tab1_offset.x).abs() < 1e-6);
    assert_eq!(ui.source_path.as_deref(), Some("/tmp/sample.lsch"));

    // Request Save on tab 1 emits direct SaveFile with native format.
    ui.request_save();
    let reqs = ui.drain_platform_requests();
    assert!(matches!(
        reqs.as_slice(),
        [PlatformRequest::SaveFile { tab_id, path, format, text, .. }]
            if *tab_id == tab1_id
                && path == "/tmp/sample.lsch"
                && format == "native"
                && text.contains("lunarschem_sch")
    ));

    // Closing active tab switches cleanly to remaining tab; closing last tab resets to blank.
    assert!(ui.close_tab(0));
    assert_eq!(ui.tab_count(), 1);
    assert_eq!(ui.active_tab_id(), tab2_id);
    assert!(ui.close_tab(0));
    assert_eq!(ui.tab_count(), 1);
    assert_eq!(ui.session.document_name.as_deref(), Some("Untitled.lsch"));
}
