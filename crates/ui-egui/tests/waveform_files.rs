// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening a VCD or FST file in the app, as the browser does (the file's bytes) and as the
//! desktop does (its path), then drawing the waveform panel with the result.

use std::error::Error;

use egui::{Pos2, RawInput, Rect};
use ferroschem_ui_egui::{FerroSchemUi, PanelId, SimRunStatus};
use ferrosignal::PaneMode;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../engine/tests/fixtures/digital"
);
const VCD: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../engine/tests/fixtures/digital/counter.vcd"
));
const FST: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../engine/tests/fixtures/digital/counter.fst"
));

fn frames(ui: &mut FerroSchemUi, ctx: &egui::Context, count: usize) {
    for _ in 0..count {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(1280.0, 800.0))),
            ..RawInput::default()
        };
        let _ = ctx.run(input, |ctx| ui.ui(ctx));
    }
}

/// Text of the run status line, or an empty string.
fn status(ui: &FerroSchemUi) -> String {
    match &ui.sim_ui.status {
        SimRunStatus::Completed { summary, .. } => summary.clone(),
        other => format!("{other:?}"),
    }
}

/// The counter testbench's signals as the panel shows them: the analog ramp in a plot, the
/// logic signals in logic lanes.
fn shows_the_counter(ui: &FerroSchemUi) -> Result<(), String> {
    let exprs = |lanes: bool| -> Vec<String> {
        ui.waveform_ui
            .panes
            .iter()
            .filter(|p| matches!(p.mode, PaneMode::Lanes { .. }) == lanes)
            .flat_map(|p| p.traces.iter().map(|t| t.expr.clone()))
            .collect()
    };
    let analog = exprs(false);
    let logic = exprs(true);
    if !analog.iter().any(|e| e == "tb.ramp") {
        return Err(format!("no analog ramp: {analog:?}"));
    }
    for name in ["tb.clk", "tb.rst", "tb.count", "tb.dut.data"] {
        if !logic.iter().any(|e| e == name) {
            return Err(format!("no lane for {name}: {logic:?}"));
        }
    }
    Ok(())
}

#[test]
fn a_vcd_or_fst_file_opens_in_the_waveform_panel_from_bytes_or_a_path() -> Result<(), Box<dyn Error>>
{
    for (name, bytes) in [("counter.vcd", VCD), ("counter.fst", FST)] {
        for by_path in [false, true] {
            let mut ui = FerroSchemUi::new();
            let ctx = egui::Context::default();
            frames(&mut ui, &ctx, 2);
            let tab = ui.active_tab_id();
            if by_path {
                ui.deliver_wave_path_to(tab, &format!("{FIXTURES}/{name}"), false);
            } else {
                ui.deliver_raw_import_to(tab, name, bytes, false, None);
            }
            frames(&mut ui, &ctx, 3);

            let how = if by_path { "path" } else { "bytes" };
            assert_eq!(ui.last_error(), None, "{name} by {how}");
            assert!(
                status(&ui).starts_with(&format!("Loaded {name}")),
                "{name} by {how}: {}",
                status(&ui)
            );
            assert!(ui.panel_open_here(PanelId::Waveforms), "{name} by {how}");
            shows_the_counter(&ui).map_err(|e| format!("{name} by {how}: {e}"))?;
        }
    }
    Ok(())
}

#[test]
fn an_fst_file_overlays_a_vcd_run_and_a_cut_off_file_leaves_the_results_alone()
-> Result<(), Box<dyn Error>> {
    let mut ui = FerroSchemUi::new();
    let ctx = egui::Context::default();
    frames(&mut ui, &ctx, 2);
    let tab = ui.active_tab_id();
    ui.deliver_raw_import_to(tab, "counter.vcd", VCD, false, None);
    ui.deliver_raw_import_to(tab, "counter.fst", FST, true, None);
    frames(&mut ui, &ctx, 3);
    assert_eq!(ui.last_error(), None);
    assert!(
        status(&ui).starts_with("Overlaid counter.fst"),
        "{}",
        status(&ui)
    );
    let plots = ui.session.sim_dataset().map_or(0, |d| d.plots.len());
    assert_eq!(plots, 2);

    let cut = FST.get(..FST.len() / 2).ok_or("short fixture")?;
    ui.deliver_raw_import_to(tab, "cut.fst", cut, false, None);
    frames(&mut ui, &ctx, 2);
    let error = ui.last_error().unwrap_or_default().to_owned();
    assert!(
        error.contains("cut.fst"),
        "the error names the file: {error}"
    );
    assert_eq!(ui.session.sim_dataset().map_or(0, |d| d.plots.len()), 2);
    shows_the_counter(&ui)?;
    Ok(())
}

/// Each waveform file has a tab of its own, apart from the schematic's results.
#[test]
fn waveform_files_open_side_by_side_in_their_own_tabs() -> Result<(), Box<dyn Error>> {
    let mut ui = FerroSchemUi::new();
    let ctx = egui::Context::default();
    frames(&mut ui, &ctx, 2);
    ui.open_waveform_bytes("a.vcd", VCD);
    ui.open_waveform_bytes("b.fst", FST);
    frames(&mut ui, &ctx, 3);
    let names = |ui: &FerroSchemUi| -> Vec<String> {
        ui.file_tabs()
            .iter()
            .map(|tab| tab.name().to_owned())
            .collect()
    };
    assert_eq!(names(&ui), ["a.vcd", "b.fst"]);
    assert_eq!(ui.active_file_tab().map(|tab| tab.name()), Some("b.fst"));
    assert!(
        ui.last_layout.waveform_rect.is_some(),
        "the viewer is drawn"
    );
    assert!(ui.session.sim_dataset().is_none(), "not the schematic's");

    // An overlay asked for there goes there, not to the schematic.
    let first = ui.file_tabs().first().map(|tab| tab.id()).ok_or("no tab")?;
    ui.deliver_raw_import_to(first, "c.vcd", VCD, true, None);
    assert!(ui.session.sim_dataset().is_none());

    // The same file again keeps its tab; one that cannot be read leaves none.
    ui.open_waveform_bytes("a.vcd", VCD);
    assert_eq!(ui.active_file_tab().map(|tab| tab.name()), Some("a.vcd"));
    ui.open_waveform_bytes("broken.raw", b"nothing");
    assert_eq!(names(&ui), ["a.vcd", "b.fst"]);
    assert!(ui.last_error().is_some());

    // Esc goes back to the schematic and leaves the tabs open.
    let input = RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..RawInput::default()
    };
    ui.clear_error();
    let _ = ctx.run(input, |ctx| ui.ui(ctx));
    assert!(ui.active_file_tab().is_none());
    assert_eq!(names(&ui).len(), 2);
    Ok(())
}
