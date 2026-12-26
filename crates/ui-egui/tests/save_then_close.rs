// SPDX-License-Identifier: GPL-3.0-or-later
//! Slice 2b2: "Save" in the unsaved-changes question saves that document and
//! closes its tab only once the host reports the file written. Answers are
//! matched by document and save id, so they can arrive late, out of order, or
//! for a document that has gone.

mod dock_support;

use dock_support::Harness;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use lunarschem_core::Point;
use lunarschem_ui_egui::{PanelId, PlatformRequest, WireElbowMode, builtin_samples};
use serde_json::json;

const NONE: Modifiers = Modifiers::NONE;

/// A second tab with an unsaved wire, and the question about closing it open.
fn ask_to_close() -> Result<Harness, String> {
    let mut h = Harness::new();
    h.app.open_new_tab();
    h.idle(3);
    wire_at(&mut h, 200.0);
    h.idle(3);
    assert!(!h.app.request_close_tab(1));
    h.idle(5);
    h.control("modal.close_tab.save")?;
    Ok(h)
}

fn asking(h: &Harness) -> bool {
    h.app.pending_tab_close.is_some()
}

fn saves(h: &mut Harness) -> usize {
    h.app
        .drain_platform_requests()
        .iter()
        .filter(|r| {
            matches!(
                r,
                PlatformRequest::SaveFileAsDialog { .. } | PlatformRequest::SaveFile { .. }
            )
        })
        .count()
}

/// The single save the host was asked for.
fn save_request(h: &mut Harness) -> Result<(u64, u64), String> {
    let requests = h.app.drain_platform_requests();
    match requests.as_slice() {
        [
            PlatformRequest::SaveFileAsDialog {
                save_id, tab_id, ..
            }
            | PlatformRequest::SaveFile {
                save_id, tab_id, ..
            },
        ] => Ok((*tab_id, *save_id)),
        other => Err(format!("expected one save, got {other:?}")),
    }
}

/// Answer the question with Save by clicking its button.
fn press_save(h: &mut Harness) -> Result<(u64, u64), String> {
    h.app.drain_platform_requests();
    h.click("modal.close_tab.save")?;
    save_request(h)
}

/// The host wrote `save` to `kept.lsch`.
fn saved_as(h: &mut Harness, (tab, save): (u64, u64)) -> bool {
    h.app
        .finish_save(tab, save, Some("/designs/kept.lsch".to_owned()))
}

/// Index of tab `id` in the tab strip.
fn index_of(h: &Harness, id: u64) -> Result<usize, String> {
    h.app
        .tab_summaries()
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| format!("tab {id} is gone"))
}

fn is_open(h: &Harness, id: u64) -> bool {
    h.app.tab_summaries().iter().any(|t| t.id == id)
}

/// Whether tab `id` reads as changed; `None` once it has closed.
fn dirty(h: &Harness, id: u64) -> Option<bool> {
    h.app
        .tab_summaries()
        .iter()
        .find(|t| t.id == id)
        .map(|t| t.dirty)
}

/// Draw a wire at height `y` on the shown tab, so that it is changed.
fn wire_at(h: &mut Harness, y: f64) {
    h.app.commit_wire(
        Point::new(0.0, y),
        Point::new(40.0, y),
        WireElbowMode::HorizontalFirst,
    );
}

/// Ask about tab `id`, shown or not, and answer with Save.
fn save_and_close(h: &mut Harness, id: u64) -> Result<(u64, u64), String> {
    let index = index_of(h, id)?;
    if h.app.request_close_tab(index) {
        return Err(format!("tab {id} closed without a question"));
    }
    h.idle(5);
    press_save(h)
}

/// Add a pin to the shown symbol, through the command engine.
fn add_pin(h: &mut Harness, name: &str, x: f64) -> Result<(), String> {
    h.app
        .session
        .execute(
            "sym.pin.add",
            &json!({ "name": name, "dir": "out", "pos": [x, 0.0] }),
        )
        .map_err(|e| e.to_string())?;
    h.idle(3);
    Ok(())
}

fn press(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: NONE,
    }
}

fn enter_key() -> Event {
    Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: NONE,
    }
}

#[test]
fn two_documents_saving_at_once_each_close_only_their_own_tab() -> Result<(), String> {
    for a_answered_first in [true, false] {
        let mut h = Harness::new();
        let plain = h.app.active_tab_id();
        let a = h.app.open_new_tab();
        wire_at(&mut h, 200.0);
        let b = h.app.open_new_tab();
        wire_at(&mut h, 200.0);
        h.idle(3);
        let save_a = save_and_close(&mut h, a)?;
        let save_b = save_and_close(&mut h, b)?;
        assert_eq!((save_a.0, save_b.0), (a, b));
        assert_eq!(h.app.tab_count(), 3, "nothing closes before an answer");

        let (first, second) = if a_answered_first {
            (save_a, save_b)
        } else {
            (save_b, save_a)
        };
        let shown = h.app.active_tab_id();
        assert!(saved_as(&mut h, first));
        assert!(!is_open(&h, first.0));
        assert_eq!(dirty(&h, second.0), Some(true));
        if first.0 != shown {
            assert_eq!(
                h.app.active_tab_id(),
                shown,
                "a background close changed the view"
            );
        }
        assert!(saved_as(&mut h, second));
        assert!(!is_open(&h, second.0));
        assert_eq!(h.app.tab_count(), 1);
        assert_eq!(h.app.active_tab_id(), plain);
        assert_eq!(dirty(&h, plain), Some(false));
    }
    Ok(())
}

#[test]
fn an_answer_with_an_unknown_or_another_documents_save_id_changes_nothing() -> Result<(), String> {
    let mut h = ask_to_close()?;
    let (tab, save) = press_save(&mut h)?;
    let other = h.app.open_new_tab();
    h.idle(3);
    assert!(!h.app.finish_save(tab, save + 1_000, None));
    assert!(!h.app.finish_save(tab + 1_000, save, None));
    assert!(!h.app.finish_save(other, save, None));
    h.app.abandon_save(tab, save + 1_000);
    h.app.abandon_save(tab + 1_000, save);
    assert_eq!(h.app.tab_count(), 3);
    assert_eq!(dirty(&h, tab), Some(true));
    assert_eq!(dirty(&h, other), Some(false));
    assert_eq!(h.app.last_error(), None);
    // The real answer still applies after all of that.
    assert!(saved_as(&mut h, (tab, save)));
    assert!(!is_open(&h, tab));
    assert_eq!(h.app.tab_count(), 2);
    Ok(())
}

#[test]
fn a_second_save_to_close_replaces_the_first_whatever_the_answer_order() -> Result<(), String> {
    for newest_first in [false, true] {
        let mut h = ask_to_close()?;
        let first = press_save(&mut h)?;
        // Asked again before the first answer came back.
        assert!(!h.app.request_close_tab(index_of(&h, first.0)?));
        h.idle(5);
        let second = press_save(&mut h)?;
        assert_eq!(second.0, first.0);
        assert_ne!(second.1, first.1);
        if newest_first {
            assert!(saved_as(&mut h, second));
            assert_eq!(h.app.tab_count(), 1, "{newest_first}");
            assert!(!saved_as(&mut h, first));
        } else {
            assert!(!saved_as(&mut h, first));
            assert_eq!(h.app.tab_count(), 2, "{newest_first}");
            assert_eq!(dirty(&h, first.0), Some(true));
            assert!(saved_as(&mut h, second));
            assert_eq!(h.app.tab_count(), 1, "{newest_first}");
        }
    }
    Ok(())
}

#[test]
fn a_save_that_closes_the_only_tab_leaves_a_clean_blank_one() -> Result<(), String> {
    let mut h = Harness::new();
    let only = h.app.active_tab_id();
    wire_at(&mut h, 200.0);
    let save = save_and_close(&mut h, only)?;
    assert!(saved_as(&mut h, save));
    assert_eq!(h.app.tab_count(), 1);
    assert_ne!(h.app.active_tab_id(), only);
    assert_eq!(dirty(&h, h.app.active_tab_id()), Some(false));
    assert_eq!(h.app.source_path, None);
    assert!(!saved_as(&mut h, save));
    Ok(())
}

#[test]
fn a_document_closed_before_its_answer_is_not_confused_with_a_later_tab() -> Result<(), String> {
    let mut h = Harness::new();
    let plain = h.app.active_tab_id();
    let a = h.app.open_new_tab();
    wire_at(&mut h, 200.0);
    h.idle(3);
    let save = save_and_close(&mut h, a)?;
    assert!(h.app.close_tab(index_of(&h, a)?));
    let c = h.app.open_new_tab();
    wire_at(&mut h, 200.0);
    assert_ne!(c, a);
    assert!(!saved_as(&mut h, save));
    assert_eq!(h.app.tab_count(), 2);
    assert_eq!(dirty(&h, c), Some(true));
    assert_eq!(dirty(&h, plain), Some(false));
    assert_eq!(h.app.source_path, None);
    Ok(())
}

#[test]
fn a_failed_save_then_a_new_question_needs_its_own_answer() -> Result<(), String> {
    for old_failure_arrives_late in [false, true] {
        let mut h = ask_to_close()?;
        let failed = press_save(&mut h)?;
        if !old_failure_arrives_late {
            h.app.abandon_save(failed.0, failed.1);
        }
        let retry = save_and_close(&mut h, failed.0)?;
        if old_failure_arrives_late {
            // Must not cancel the newer question.
            h.app.abandon_save(failed.0, failed.1);
        }
        assert!(!saved_as(&mut h, failed), "{old_failure_arrives_late}");
        assert_eq!(h.app.tab_count(), 2, "{old_failure_arrives_late}");
        assert!(saved_as(&mut h, retry), "{old_failure_arrives_late}");
        assert_eq!(h.app.tab_count(), 1, "{old_failure_arrives_late}");
    }
    Ok(())
}

#[test]
fn saving_and_closing_a_document_takes_only_its_own_pinned_panels() -> Result<(), String> {
    let mut h = Harness::new();
    let first = h.app.active_tab_id();
    wire_at(&mut h, 200.0);
    let first_panel = h.app.pin_panel(PanelId::Netlist)?;
    h.idle(3);
    h.app.open_new_tab();
    h.idle(3);
    let other_panel = h.app.pin_panel(PanelId::Erc)?;
    h.idle(3);
    let save = save_and_close(&mut h, first)?;
    let keys =
        |h: &Harness| -> Vec<u64> { h.app.pinned_panels().iter().map(|p| p.key()).collect() };
    assert!(keys(&h).contains(&first_panel), "gone before the answer");
    assert!(saved_as(&mut h, save));
    assert_eq!(keys(&h), [other_panel]);
    assert_eq!(h.app.tab_count(), 1);
    Ok(())
}

#[test]
fn a_symbol_asks_for_an_lsym_name_and_a_symbol_file_keeps_its_xschem_format() -> Result<(), String>
{
    let mut h = Harness::new();
    let untitled = h.app.open_new_symbol_tab();
    h.idle(3);
    add_pin(&mut h, "OUT", 60.0)?;
    assert!(!h.app.request_close_tab(index_of(&h, untitled)?));
    h.idle(5);
    h.app.drain_platform_requests();
    h.click("modal.close_tab.save")?;
    let requests = h.app.drain_platform_requests();
    let [
        PlatformRequest::SaveFileAsDialog {
            save_id,
            tab_id,
            suggested_name,
            is_symbol,
            ..
        },
    ] = requests.as_slice()
    else {
        return Err(format!("expected one Save As, got {requests:?}"));
    };
    assert_eq!(suggested_name, "Untitled.lsym");
    assert!(*is_symbol);
    assert!(saved_as(&mut h, (*tab_id, *save_id)));
    assert!(!is_open(&h, untitled));

    // A symbol that already has an xschem `.sym` path is written as xschem.
    let sym = h.app.open_new_symbol_tab();
    h.app
        .set_active_source_path(Some("/libs/res.sym".to_owned()));
    add_pin(&mut h, "IN", -60.0)?;
    assert!(!h.app.request_close_tab(index_of(&h, sym)?));
    h.idle(5);
    h.app.drain_platform_requests();
    h.click("modal.close_tab.save")?;
    let requests = h.app.drain_platform_requests();
    let [
        PlatformRequest::SaveFile {
            save_id,
            tab_id,
            path,
            format,
            ..
        },
    ] = requests.as_slice()
    else {
        return Err(format!("expected one save, got {requests:?}"));
    };
    assert_eq!(
        (path.as_str(), format.as_str()),
        ("/libs/res.sym", "xschem")
    );
    assert!(saved_as(&mut h, (*tab_id, *save_id)));
    assert!(!is_open(&h, sym));
    Ok(())
}

#[test]
fn a_background_document_edited_after_its_save_stays_open_and_changed() -> Result<(), String> {
    let mut h = Harness::new();
    let first = h.app.active_tab_id();
    wire_at(&mut h, 200.0);
    let shown = h.app.open_new_tab();
    h.idle(3);
    let save = save_and_close(&mut h, first)?;
    // Edit it while it is shown again, then let the answer arrive in the background.
    assert!(h.app.switch_tab(index_of(&h, first)?));
    wire_at(&mut h, 300.0);
    assert!(h.app.switch_tab(index_of(&h, shown)?));
    assert!(saved_as(&mut h, save));
    assert_eq!(h.app.tab_count(), 2);
    assert_eq!(dirty(&h, first), Some(true));
    assert_eq!(h.app.active_tab_id(), shown);
    Ok(())
}

#[test]
fn enter_and_a_click_on_save_in_one_frame_save_once() -> Result<(), String> {
    let mut h = ask_to_close()?;
    h.app.drain_platform_requests();
    let pos = h.control("modal.close_tab.save")?.center();
    h.frame(vec![
        Event::PointerMoved(pos),
        press(pos, true),
        press(pos, false),
        enter_key(),
    ]);
    h.idle(2);
    assert!(!asking(&h));
    assert_eq!(saves(&mut h), 1);
    Ok(())
}

#[test]
fn the_question_fits_small_and_large_windows_at_one_font_each() -> Result<(), String> {
    // A small window at the largest font, and a normal window at the default.
    for (width, height, size) in [(640.0, 740.0, 20.0), (1440.0, 900.0, 13.0)] {
        let mut h = Harness::new();
        h.size = egui::Vec2::new(width, height);
        h.app.set_ui_font_size(size);
        h.idle(3);
        h.app.open_new_tab();
        wire_at(&mut h, 200.0);
        h.idle(3);
        assert!(!h.app.request_close_tab(1));
        h.idle(5);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, h.size);
        let save = h.control("modal.close_tab.save")?;
        let cancel = h.control("modal.close_tab.cancel")?;
        let discard = h.control("modal.close_tab.discard")?;
        for rect in [save, cancel, discard] {
            assert!(
                screen.contains_rect(rect),
                "{rect:?} is outside {width}x{height} at {size} pt"
            );
        }
        // Left to right: Save, Cancel, Discard, and no two overlap.
        assert!(
            save.left() < cancel.left() && cancel.left() < discard.left(),
            "{width}x{height} at {size} pt"
        );
        assert!(
            !save.intersects(cancel) && !cancel.intersects(discard),
            "{width}x{height} at {size} pt"
        );
        h.click("modal.close_tab.save")?;
        assert_eq!(saves(&mut h), 1, "{width}x{height} at {size} pt");
    }
    Ok(())
}

#[test]
fn a_built_in_sample_has_no_file_so_save_means_save_as() -> Result<(), String> {
    let mut h = Harness::new();
    let sample = builtin_samples().first().ok_or("no built-in samples")?;
    h.app.open_sample(sample);
    h.idle(5);
    let tab = h.app.active_tab_id();
    assert_eq!(h.app.source_path, None);
    wire_at(&mut h, 300.0);
    h.idle(3);
    assert!(!h.app.request_close_tab(index_of(&h, tab)?));
    h.idle(5);
    h.app.drain_platform_requests();
    h.click("modal.close_tab.save")?;
    let requests = h.app.drain_platform_requests();
    let [
        PlatformRequest::SaveFileAsDialog {
            save_id, tab_id, ..
        },
    ] = requests.as_slice()
    else {
        return Err(format!("expected one Save As, got {requests:?}"));
    };
    assert_eq!(*tab_id, tab);
    assert!(saved_as(&mut h, (*tab_id, *save_id)));
    assert!(!is_open(&h, tab));
    Ok(())
}
