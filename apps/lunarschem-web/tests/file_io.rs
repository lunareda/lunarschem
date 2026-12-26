// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_web::file_io` through the public API.

use lunarschem_core::Document;
use lunarschem_ui_egui::{AppView, LunarSchemUi, NetlistExportFormat};
use lunarschem_web::bridge::{WebHosts, handle_web_platform_requests};
use lunarschem_web::file_io::{
    MAX_WEB_FILE_BYTES, WebFileAction, WebFileEvent, WebFileIoHost, WebOpenSource, WebPickedFile,
    validate_picked_utf8,
};
use serde_json::json;
use std::sync::{Arc, Mutex};

const SAMPLE_SYM: &str = "\
v {xschem version=3.4.8 file_version=1.2}
G {}
K {type=resistor
format=\"@name @pinlist @value\"
template=\"name=R1 value=1k\"}
V {}
S {}
E {}
L 4 0 -20 0 20 {}
B 5 -2.5 -22.5 2.5 -17.5 {name=P dir=inout}
B 5 -2.5 17.5 2.5 22.5 {name=M dir=inout}
";

const SAMPLE_SCH: &str = "\
v {xschem version=3.4.8 file_version=1.2}
G {}
K {}
V {}
S {}
E {}
N 0 -60 0 -20 {lab=VIN}
N 0 20 0 60 {lab=GND}
C {res.sym} 0 0 0 0 {name=R1 value=10k}
";

#[test]
fn validates_utf8_and_size_caps_without_panicking() {
    let ok = WebPickedFile::from_bytes("a.sch", b"v {}\n".to_vec(), None);
    assert!(validate_picked_utf8(&ok).is_ok());

    let bad_utf8 = WebPickedFile::from_bytes("bad.sch", vec![0xff, 0xfe], None);
    assert!(validate_picked_utf8(&bad_utf8).is_err());

    let too_large = WebPickedFile {
        name: "huge.sch".to_owned(),
        bytes: Vec::new(),
        handle_id: None,
        declared_size_bytes: Some((MAX_WEB_FILE_BYTES as u64) + 1),
    };
    assert!(validate_picked_utf8(&too_large).is_err());
}

#[test]
fn open_multi_file_batch_loads_schematic_and_registers_companion_symbols() -> Result<(), String> {
    let file_host = WebFileIoHost::with_dispatcher(|action, channel| {
        if matches!(action, WebFileAction::OpenDialog) {
            channel.push_event(WebFileEvent::Opened {
                source: WebOpenSource::FilePicker,
                files: vec![
                    WebPickedFile::from_bytes("amp.sch", SAMPLE_SCH.as_bytes().to_vec(), Some(7)),
                    WebPickedFile::from_bytes("res.sym", SAMPLE_SYM.as_bytes().to_vec(), None),
                ],
            });
        }
    });
    let mut hosts = WebHosts {
        file: file_host,
        ..WebHosts::new()
    };

    let mut ui = LunarSchemUi::new();
    let initial_tabs = ui.tab_count();
    ui.request_open_file();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(hosts.file.pump_events(&mut ui), 1);

    assert_eq!(ui.tab_count(), initial_tabs + 1);
    assert_eq!(ui.session.document_name.as_deref(), Some("amp.sch"));
    assert!(hosts.file.has_file_handle(ui.active_tab_id()));
    assert_eq!(hosts.file.cached_symbol_count(), 1);
    assert!(ui.session.library.contains_symbol("res.sym"));
    assert_eq!(ui.last_error(), None);
    assert!(!ui.is_active_dirty());

    // Verify companion symbol resolved properly for SPICE netlisting.
    let spice = ui
        .session
        .execute("netlist.spice", &json!({}))
        .map_err(|e| e.to_string())?;
    assert!(
        spice
            .get("spice")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.contains("R1 VIN GND 10k"))
    );
    Ok(())
}

#[test]
fn drag_drop_symbol_onto_active_schematic_registers_into_library() {
    let mut file_host = WebFileIoHost::new();
    let mut ui = LunarSchemUi::new();
    let _ = ui.open_document_in_new_tab("board.sch", SAMPLE_SCH, Some("board.sch".to_owned()));
    ui.view = AppView::Workspace;
    assert!(!ui.session.library.contains_symbol("res.sym"));

    file_host.ingest_dropped_files(
        &mut ui,
        vec![WebPickedFile::from_bytes(
            "res.sym",
            SAMPLE_SYM.as_bytes().to_vec(),
            None,
        )],
    );
    assert_eq!(ui.session.document_name.as_deref(), Some("board.sch"));
    assert!(ui.session.library.contains_symbol("res.sym"));
    assert_eq!(ui.last_error(), None);
}

#[test]
fn save_as_binds_handle_and_subsequent_save_writes_in_place() -> Result<(), String> {
    let observed: Arc<Mutex<Vec<WebFileAction>>> = Arc::new(Mutex::new(Vec::new()));
    let observed_clone = Arc::clone(&observed);

    let file_host = WebFileIoHost::with_dispatcher(move |action, channel| {
        if let Ok(mut log) = observed_clone.lock() {
            log.push(action.clone());
        }
        match action {
            WebFileAction::SaveAsDialog {
                tab_id,
                save_id,
                native_text,
                xschem_text,
                ..
            } => {
                assert!(native_text.contains("(lunarschem_sch"));
                assert!(xschem_text.contains("xschem"));
                channel.push_event(WebFileEvent::Saved {
                    tab_id,
                    save_id,
                    saved_name: "edited.sch".to_owned(),
                    handle_id: Some(42),
                });
            }
            WebFileAction::SaveHandle {
                tab_id,
                save_id,
                handle_id,
                fallback_name,
                ..
            } => {
                assert_eq!(handle_id, 42);
                channel.push_event(WebFileEvent::Saved {
                    tab_id,
                    save_id,
                    saved_name: fallback_name,
                    handle_id: Some(handle_id),
                });
            }
            _ => {}
        }
    });
    let mut hosts = WebHosts {
        file: file_host,
        ..WebHosts::new()
    };

    let mut ui = LunarSchemUi::new();
    ui.open_new_tab();
    ui.session
        .execute(
            "sch.wire.add",
            &json!({ "a": [0.0, 0.0], "b": [40.0, 0.0], "lab": "N1" }),
        )
        .map_err(|e| e.to_string())?;
    assert!(ui.is_active_dirty());

    // First Save on an untitled tab triggers SaveAsDialog and binds handle 42.
    ui.request_save();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert!(!ui.is_active_dirty());
    assert_eq!(ui.session.document_name.as_deref(), Some("edited.sch"));
    assert!(hosts.file.has_file_handle(ui.active_tab_id()));

    // Edit again -> subsequent Save uses SaveHandle(42) directly without SaveAsDialog.
    ui.session
        .execute(
            "sch.wire.add",
            &json!({ "a": [40.0, 0.0], "b": [80.0, 0.0], "lab": "N2" }),
        )
        .map_err(|e| e.to_string())?;
    assert!(ui.is_active_dirty());

    ui.request_save();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert!(!ui.is_active_dirty());

    let log = observed.lock().map_err(|e| e.to_string())?;
    assert_eq!(log.len(), 2);
    assert!(matches!(log[0], WebFileAction::SaveAsDialog { .. }));
    assert!(matches!(
        log[1],
        WebFileAction::SaveHandle { handle_id: 42, .. }
    ));
    Ok(())
}

#[test]
fn save_then_close_closes_for_a_written_file_but_not_for_a_download() -> Result<(), String> {
    for handle_id in [Some(5), None] {
        let file_host = WebFileIoHost::with_dispatcher(move |action, channel| {
            if let WebFileAction::SaveAsDialog {
                tab_id, save_id, ..
            } = action
            {
                channel.push_event(WebFileEvent::Saved {
                    tab_id,
                    save_id,
                    saved_name: "kept.lsch".to_owned(),
                    handle_id,
                });
            }
        });
        let mut hosts = WebHosts {
            file: file_host,
            ..WebHosts::new()
        };
        let mut ui = LunarSchemUi::new();
        ui.open_new_tab();
        ui.session
            .execute("sch.wire.add", &json!({ "a": [0, 0], "b": [40, 0] }))
            .map_err(|e| e.to_string())?;
        assert!(!ui.request_close_tab(1));
        // Enter answers the question with Save.
        let ctx = egui::Context::default();
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [Vec::new(), vec![enter]] {
            let input = egui::RawInput {
                events,
                ..egui::RawInput::default()
            };
            let _ = ctx.run(input, |ctx| ui.ui(ctx));
        }
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(hosts.file.pump_events(&mut ui), 1);
        let notices = ui.toasts.texts().collect::<Vec<_>>();
        if handle_id.is_some() {
            assert_eq!(ui.tab_count(), 1);
            assert!(notices.is_empty(), "{notices:?}");
        } else {
            assert_eq!(ui.tab_count(), 2);
            assert!(!ui.is_active_dirty());
            assert_eq!(
                notices,
                ["Downloaded kept.lsch. Check the file, then close the tab."]
            );
            // Saved, so closing now asks nothing.
            assert!(ui.request_close_tab(1));
        }
    }
    Ok(())
}

#[test]
fn save_as_that_is_cancelled_or_fails_leaves_the_tab_changed() -> Result<(), String> {
    for failure in [None, Some("disk full")] {
        let file_host = WebFileIoHost::with_dispatcher(move |action, channel| {
            if let WebFileAction::SaveAsDialog {
                tab_id, save_id, ..
            } = action
            {
                channel.push_event(match failure {
                    None => WebFileEvent::SaveCancelled { tab_id, save_id },
                    Some(message) => WebFileEvent::SaveFailed {
                        tab_id,
                        save_id,
                        message: message.to_owned(),
                    },
                });
            }
        });
        let mut hosts = WebHosts {
            file: file_host,
            ..WebHosts::new()
        };
        let mut ui = LunarSchemUi::new();
        ui.session
            .execute("sch.wire.add", &json!({ "a": [0, 0], "b": [40, 0] }))
            .map_err(|e| e.to_string())?;
        ui.request_save();
        handle_web_platform_requests(&mut ui, &mut hosts);
        assert_eq!(hosts.file.pump_events(&mut ui), 1);
        assert!(ui.is_active_dirty());
        assert_eq!(ui.last_error(), failure);
    }
    Ok(())
}

#[test]
fn save_as_writes_the_edited_subcircuit_sheets_only_once_its_dialog_is_confirmed()
-> Result<(), String> {
    // Save As used to download the edited child sheets before its dialog was
    // answered, so a cancelled Save As still wrote them.
    for confirm in [false, true] {
        let downloads: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&downloads);
        let file_host = WebFileIoHost::with_dispatcher(move |action, channel| match action {
            WebFileAction::SaveAsDialog {
                tab_id, save_id, ..
            } => channel.push_event(if confirm {
                WebFileEvent::Saved {
                    tab_id,
                    save_id,
                    saved_name: "top.sch".to_owned(),
                    handle_id: Some(7),
                }
            } else {
                WebFileEvent::SaveCancelled { tab_id, save_id }
            }),
            WebFileAction::SaveHandle {
                tab_id, save_id, ..
            } => channel.push_event(WebFileEvent::SaveFailed {
                tab_id,
                save_id,
                message: "the disk is full".to_owned(),
            }),
            WebFileAction::DownloadBytes { filename, .. } => {
                if let Ok(mut names) = log.lock() {
                    names.push(filename);
                }
            }
            _ => {}
        });
        let mut hosts = WebHosts {
            file: file_host,
            ..WebHosts::new()
        };
        let mut ui = LunarSchemUi::new();
        let top = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
        ui.open_document("top.sch", top, None)?;
        ui.register_schematic_text(
            "subcell.sch",
            "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=SUB}\n",
        )?;
        ui.descend_hierarchy("x1")?;
        ui.session
            .execute("sch.wire.add", &json!({ "a": [0, 200], "b": [40, 200] }))
            .map_err(|e| e.to_string())?;
        // Save As is refused below the top sheet; the child keeps its edits.
        ui.ascend_hierarchy()?;

        ui.request_save_as();
        handle_web_platform_requests(&mut ui, &mut hosts);
        let written_before = downloads.lock().map(|d| d.clone()).unwrap_or_default();
        assert!(
            written_before.is_empty(),
            "nothing is written while the dialog is open: {written_before:?}"
        );
        assert_eq!(hosts.file.pump_events(&mut ui), 1);
        let written = downloads.lock().map(|d| d.clone()).unwrap_or_default();
        if confirm {
            assert_eq!(written, vec!["subcell.sch".to_owned()], "confirmed");
            // So does a save into the file it has now, whose sheets come after it as well.
            ui.descend_hierarchy("x1")?;
            ui.session
                .execute("sch.wire.add", &json!({ "a": [0, 300], "b": [40, 300] }))
                .map_err(|e| e.to_string())?;
            ui.ascend_hierarchy()?;
            ui.request_save();
            handle_web_platform_requests(&mut ui, &mut hosts);
            let names = || downloads.lock().map(|d| d.clone()).unwrap_or_default();
            assert_eq!(names().len(), 1, "the design is not written yet");
            assert_eq!(hosts.file.pump_events(&mut ui), 1);
            assert_eq!(names(), ["subcell.sch"], "it could not be written");
            assert!(ui.is_active_dirty());
        } else {
            assert!(written.is_empty(), "cancelled: {written:?}");
            assert!(ui.is_active_dirty());
        }
    }
    Ok(())
}

#[test]
fn export_netlist_opens_preview_and_dispatches_download() {
    let exported: Arc<Mutex<Vec<(NetlistExportFormat, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let exported_clone = Arc::clone(&exported);

    let file_host = WebFileIoHost::with_dispatcher(move |action, channel| {
        if let WebFileAction::ExportNetlist {
            format,
            suggested_name,
            content,
        } = action
        {
            assert!(content.contains("R1"));
            if let Ok(mut list) = exported_clone.lock() {
                list.push((format, suggested_name.clone()));
            }
            channel.push_event(WebFileEvent::ExportedNetlist {
                format,
                saved_name: suggested_name,
            });
        }
    });
    let mut hosts = WebHosts {
        file: file_host,
        ..WebHosts::new()
    };

    let mut ui = LunarSchemUi::new();
    ui.request_export_netlist(NetlistExportFormat::Spice);
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert!(ui.panels.netlist.open);
    assert!(
        ui.netlist_preview
            .text
            .as_deref()
            .is_some_and(|s| s.contains("R1"))
    );
    assert_eq!(exported.lock().map(|v| v.len()).ok(), Some(1));
}

#[test]
fn cancelled_picker_produces_no_error_toast() {
    let file_host = WebFileIoHost::with_dispatcher(|_, channel| {
        channel.push_event(WebFileEvent::Cancelled);
    });
    let mut hosts = WebHosts {
        file: file_host,
        ..WebHosts::new()
    };
    let mut ui = LunarSchemUi::new();
    ui.request_open_file();
    handle_web_platform_requests(&mut ui, &mut hosts);
    assert_eq!(hosts.file.pump_events(&mut ui), 1);
    assert_eq!(ui.last_error(), None);
}

#[test]
fn invalid_batch_leaves_existing_tabs_untouched_and_reports_error() {
    let mut file_host = WebFileIoHost::new();
    let mut ui = LunarSchemUi::new();
    let initial_tabs = ui.tab_count();
    let initial_doc = ui.session.document_name.clone();

    file_host.ingest_dropped_files(
        &mut ui,
        vec![
            WebPickedFile::from_bytes("good.sch", SAMPLE_SCH.as_bytes().to_vec(), None),
            WebPickedFile::from_bytes("corrupt.sch", vec![0xff, 0xfe, 0xfd], None),
        ],
    );

    assert_eq!(ui.tab_count(), initial_tabs);
    assert_eq!(ui.session.document_name, initial_doc);
    assert!(
        ui.last_error()
            .is_some_and(|msg| msg.contains("corrupt.sch"))
    );
}

#[test]
fn opening_single_symbol_via_picker_opens_symbol_tab_and_caches_for_future_schematics() {
    let mut file_host = WebFileIoHost::new();
    let mut ui = LunarSchemUi::new();

    file_host.channel().push_event(WebFileEvent::Opened {
        source: WebOpenSource::FilePicker,
        files: vec![WebPickedFile::from_bytes(
            "res.sym",
            SAMPLE_SYM.as_bytes().to_vec(),
            Some(9),
        )],
    });
    assert_eq!(file_host.pump_events(&mut ui), 1);
    assert!(matches!(ui.session.document, Document::Symbol(_)));
    assert_eq!(ui.session.document_name.as_deref(), Some("res.sym"));
    assert_eq!(file_host.cached_symbol_count(), 1);
    let sym_tab_id = ui.active_tab_id();
    assert!(file_host.has_file_handle(sym_tab_id));

    // Opening a schematic later automatically resolves the previously cached `res.sym`.
    file_host.ingest_dropped_files(
        &mut ui,
        vec![WebPickedFile::from_bytes(
            "later.sch",
            SAMPLE_SCH.as_bytes().to_vec(),
            None,
        )],
    );
    assert_eq!(ui.session.document_name.as_deref(), Some("later.sch"));
    assert!(ui.session.library.contains_symbol("res.sym"));

    // Closing the symbol tab prunes its cached JS file handle.
    let sym_index = ui
        .tab_summaries()
        .iter()
        .find(|t| t.id == sym_tab_id)
        .map(|t| t.index);
    if let Some(idx) = sym_index {
        assert!(ui.close_tab(idx));
    }
    file_host.prune_closed_tabs(&ui);
    assert!(!file_host.has_file_handle(sym_tab_id));
}

#[test]
fn batch_drop_registers_companion_subcircuit_schematics_for_hierarchy() {
    let sub_sym = "v {xschem version=3.4.8 file_version=1.2}\nK {type=subcircuit\nformat=\"@name @pinlist @symname\"\ntemplate=\"name=X1\"}\nB 5 -2.5 -2.5 2.5 2.5 {name=A dir=inout}\n";
    let sub_sch = "v {xschem version=3.4.8 file_version=1.2}\nC {devices/iopin.sym} -20 0 0 0 {name=pA lab=A}\nC {devices/res.sym} 0 0 0 0 {name=R1 value=1k m=1}\nN -20 0 0 0 {lab=A}\n";
    let top_sch = "v {xschem version=3.4.8 file_version=1.2}\nC {sub_cell.sym} 0 0 0 0 {name=X1}\n";

    let mut file_host = WebFileIoHost::new();
    let mut ui = LunarSchemUi::new();
    file_host.ingest_dropped_files(
        &mut ui,
        vec![
            WebPickedFile::from_bytes("sub_cell.sym", sub_sym.as_bytes().to_vec(), None),
            WebPickedFile::from_bytes("sub_cell.sch", sub_sch.as_bytes().to_vec(), None),
            WebPickedFile::from_bytes("top.sch", top_sch.as_bytes().to_vec(), None),
            WebPickedFile::from_bytes("pwm.v", b"module pwm; endmodule\n".to_vec(), None),
        ],
    );
    assert_eq!(ui.session.document_name.as_deref(), Some("top.sch"));
    assert_eq!(ui.digital.files.len(), 1, "Verilog is not a schematic");
    assert!(ui.session.library.contains_symbol("sub_cell.sym"));
    assert!(ui.session.library.contains_schematic("sub_cell.sch"));
    assert!(ui.descend_hierarchy("X1").is_ok());
    assert_eq!(ui.session.document_name.as_deref(), Some("sub_cell.sch"));
}
