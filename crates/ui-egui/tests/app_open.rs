// SPDX-License-Identifier: GPL-3.0-or-later
//! `tab_holds_text` and the saved mark (slice 2d). The tab compares the text
//! with the document it was saved as, found by its entry id, not by a position
//! in the history.

use lunarschem_core::Point;

use lunarschem_ui_egui::app::LunarSchemUi;
use lunarschem_ui_egui::app::types::WireElbowMode;

const NAME: &str = "kept.lsch";
const PATH: &str = "/designs/kept.lsch";
const TEXT: &str = "(lunarschem_sch (version 1))\n";

/// One wire at height `y` on the shown sheet, as one history step.
fn draw(ui: &mut LunarSchemUi, y: f64) {
    ui.commit_wire(
        Point::new(0.0, y),
        Point::new(40.0, y),
        WireElbowMode::HorizontalFirst,
    );
}

/// A file opened in its own tab, and that tab's index.
fn opened() -> Result<(LunarSchemUi, usize), String> {
    let mut ui = LunarSchemUi::new();
    ui.open_document(NAME, TEXT, Some(PATH.to_owned()))?;
    let index = ui.find_open_path(PATH).ok_or("the file did not open")?;
    Ok((ui, index))
}

#[test]
fn after_an_edit_the_tab_holds_the_saved_text_and_not_the_edited_one() -> Result<(), String> {
    let (mut ui, index) = opened()?;
    assert!(ui.tab_holds_text(index, NAME, TEXT), "as opened");

    draw(&mut ui, 200.0);
    let tab = ui.active_tab_id();
    let edited = ui.export_tab_text(tab, "native")?;
    assert_ne!(edited, TEXT, "the edit changed the document");
    assert!(ui.tab_holds_text(index, NAME, TEXT), "the saved text still");
    assert!(
        !ui.tab_holds_text(index, NAME, &edited),
        "not the edited text"
    );
    Ok(())
}

#[test]
fn the_saved_text_is_still_found_after_the_cap_moved_its_position() -> Result<(), String> {
    let (mut ui, index) = opened()?;
    let tab = ui.active_tab_id();
    let mut y = 0.0;
    for _ in 0..20 {
        y += 20.0;
        draw(&mut ui, y);
    }
    assert!(ui.mark_tab_saved(tab, Some(PATH.to_owned())));
    let saved_text = ui.export_tab_text(tab, "native")?;

    // 120 more edits push the history past its cap. The oldest entries go and
    // the saved one moves to an earlier position, but it is still there.
    for _ in 0..120 {
        y += 20.0;
        draw(&mut ui, y);
    }
    assert_eq!(ui.session.history().len(), 128, "at the entry cap");
    assert_eq!(ui.session.history().cursor(), 127, "the newest is current");
    assert!(
        ui.tab_holds_text(index, NAME, &saved_text),
        "the saved text"
    );
    Ok(())
}

#[test]
fn once_the_saved_entry_is_gone_the_tab_compares_with_its_current_text() -> Result<(), String> {
    // The saved entry is evicted by the cap. The comparison then falls back to
    // the document shown (the behaviour before the entry ids), so the saved
    // text no longer matches.
    let (mut ui, index) = opened()?;
    let tab = ui.active_tab_id();
    draw(&mut ui, 20.0);
    assert!(ui.mark_tab_saved(tab, Some(PATH.to_owned())));
    let saved_text = ui.export_tab_text(tab, "native")?;

    let mut y = 40.0;
    for _ in 0..130 {
        draw(&mut ui, y);
        y += 20.0;
    }
    assert_eq!(ui.session.history().len(), 128);
    let current = ui.export_tab_text(tab, "native")?;
    assert_ne!(current, saved_text);
    assert!(
        !ui.tab_holds_text(index, NAME, &saved_text),
        "saved text evicted"
    );
    assert!(
        ui.tab_holds_text(index, NAME, &current),
        "fallback: the shown text"
    );
    Ok(())
}
