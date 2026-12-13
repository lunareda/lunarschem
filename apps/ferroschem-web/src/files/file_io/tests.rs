// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `file_io` that use its private items.

use super::*;
use serde_json::json;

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
fn a_second_file_of_an_open_name_is_reported_not_shown_as_the_first() -> Result<(), String> {
    for source in [WebOpenSource::FilePicker, WebOpenSource::DragDrop] {
        let mut file_host = WebFileIoHost::new();
        let mut ui = FerroSchemUi::new();
        let pick = |text: &str| {
            vec![WebPickedFile::from_bytes(
                "amp.sch",
                text.as_bytes().to_vec(),
                None,
            )]
        };
        file_host.apply_opened_batch(&mut ui, source, pick(SAMPLE_SCH));
        let amp = ui.active_tab_id();
        ui.session
            .execute(
                "sch.wire.add",
                &json!({ "a": [0, 100], "b": [40, 100], "route": "direct" }),
            )
            .map_err(|e| e.to_string())?;
        let edited = ui.export_tab_text(amp, "xschem")?;
        assert!(ui.switch_tab(0));
        let tabs = ui.tab_count();

        // The same file again, despite the unsaved edit: just switch.
        file_host.apply_opened_batch(&mut ui, source, pick(SAMPLE_SCH));
        assert_eq!((ui.tab_count(), ui.active_tab_id()), (tabs, amp));
        assert_eq!(ui.last_error(), None, "{source:?}");

        assert!(ui.switch_tab(0));
        let other = "v {xschem version=3.4.8}\nN 0 0 90 0 {lab=OTHER}\n";
        file_host.apply_opened_batch(&mut ui, source, pick(other));
        assert_eq!((ui.tab_count(), ui.active_tab_id()), (tabs, amp));
        assert_eq!(ui.export_tab_text(amp, "xschem")?, edited);
        assert!(ui.is_active_dirty());
        assert_eq!(
            ui.last_error(),
            Some("`amp.sch` is already open. Close that tab to open another file with this name."),
            "{source:?}"
        );
    }
    Ok(())
}
