// SPDX-License-Identifier: GPL-3.0-or-later
//! The saved panel layout in the headless app: what is drawn after a save and a
//! restore, and what a restore must leave alone (ADR 0014).

mod dock_support;

use dock_support::Harness;
use egui::{Pos2, Rect, Vec2};
use lunarschem_ui_egui::{LunarSchemUi, PanelId, PanelPlacement, SavedLayout, builtin_samples};
use serde_json::{Value, json};

use PanelId::{Assistant, Browser, Erc, FindReplace, Inspector, Netlist, Waveforms};
use PanelPlacement::{DockBottom, DockLeft, DockRight, Floating, FullTab};

const LARGE: (f32, f32) = (1440.0, 900.0);

/// A workspace with the RC low-pass sample open, as a user would have it.
fn sheet() -> Result<LunarSchemUi, String> {
    let mut app = LunarSchemUi::new();
    let sample = builtin_samples()
        .iter()
        .find(|s| s.id == "rc_lowpass")
        .ok_or("no rc_lowpass sample")?;
    app.open_sample(sample);
    Ok(app)
}

/// A window of `width` x `height` showing `app`, after the usual settling frames.
fn start(app: LunarSchemUi, width: f32, height: f32) -> Harness {
    let mut h = Harness {
        ctx: egui::Context::default(),
        app,
        size: Vec2::new(width, height),
    };
    // The recorded numbers are those of the 13 pt font.
    h.app.set_ui_font_size(13.0);
    h.idle(20);
    h
}

/// Restore `saved` into a new app showing the sample, in a window of this size.
fn restored(saved: &SavedLayout, ai: bool, width: f32, height: f32) -> Result<Harness, String> {
    let mut app = sheet()?;
    app.set_show_ai_features(ai);
    app.apply_saved_layout(saved);
    Ok(start(app, width, height))
}

fn stored(app: &LunarSchemUi) -> Result<Value, String> {
    serde_json::to_value(app.saved_layout()).map_err(|e| e.to_string())
}

/// The stored entry of one panel, by its stored key.
fn entry<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value["panels"]
        .as_array()?
        .iter()
        .find(|entry| entry["panel"] == key)
}

/// A flag of one stored panel entry.
fn flag(value: &Value, key: &str, field: &str) -> Option<bool> {
    entry(value, key)?[field].as_bool()
}

fn card(h: &Harness, id: PanelId) -> Result<Rect, String> {
    h.rect(id).ok_or_else(|| format!("{id:?} is not drawn"))
}

/// Every main panel with the rectangle it is drawn in, if any.
fn drawn(h: &Harness) -> Vec<(PanelId, Option<Rect>)> {
    PanelId::ALL
        .into_iter()
        .map(|id| (id, h.rect(id)))
        .collect()
}

/// Whether two rectangles are within a pixel of each other at every corner.
fn close(a: Rect, b: Rect) -> bool {
    (a.min - b.min).abs().max_elem() <= 1.0 && (a.max - b.max).abs().max_elem() <= 1.0
}

fn same(a: Option<Rect>, b: Option<Rect>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => close(a, b),
        _ => false,
    }
}

fn camera(h: &Harness) -> (f64, f64, f64) {
    let camera = &h.app.camera;
    (camera.offset.x, camera.offset.y, camera.zoom)
}

/// The same offset and zoom, to within rounding.
fn same_camera(a: (f64, f64, f64), b: (f64, f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6 && (a.2 - b.2).abs() < 1e-9
}

#[test]
fn a_changed_layout_is_drawn_the_same_after_a_save_and_a_restore() -> Result<(), String> {
    let mut h = start(sheet()?, LARGE.0, LARGE.1);
    h.open(Netlist, DockRight);
    h.open(Erc, DockBottom);
    h.open(Waveforms, Floating);
    h.open(FindReplace, Floating);

    // Move the floating Find and widen the right dock by dragging its edge.
    let title = h.control("find.title")?;
    h.drag(title.center(), title.center() + Vec2::new(-180.0, 120.0));
    let dock = card(&h, Netlist)?;
    h.drag(
        Pos2::new(dock.left() + 1.0, dock.center().y),
        Pos2::new(dock.left() - 60.0, dock.center().y),
    );
    h.idle(10);
    let widened = card(&h, Netlist)?;
    assert!(
        widened.width() > dock.width() + 40.0,
        "{dock:?} {widened:?}"
    );
    for id in [Netlist, Erc, Waveforms, FindReplace] {
        card(&h, id)?;
    }

    let saved = h.app.saved_layout();
    let before = drawn(&h);
    let back = restored(&saved, false, LARGE.0, LARGE.1)?;
    for ((id, a), (_, b)) in before.into_iter().zip(drawn(&back)) {
        assert!(same(a, b), "{id:?}: {a:?} restored as {b:?}");
    }
    let again = serde_json::to_value(&saved).map_err(|e| e.to_string())?;
    assert_eq!(
        stored(&back.app)?,
        again,
        "saving again gives the same layout"
    );
    Ok(())
}

#[test]
fn a_card_collapsed_by_a_dock_is_saved_as_the_user_left_it() -> Result<(), String> {
    for (card, side, key) in [
        (Browser, DockLeft, "browser"),
        (Inspector, DockRight, "inspector"),
    ] {
        let mut h = start(sheet()?, LARGE.0, LARGE.1);
        // The Assistant docked on that side collapses the card.
        h.open(Assistant, side);
        assert!(
            h.app.panels.get(card).collapsed,
            "{card:?}: the dock collapses it"
        );
        let value = stored(&h.app)?;
        assert_eq!(flag(&value, key, "collapsed"), Some(false), "{card:?}");

        // Restored with the Assistant: the dock collapses the card again, and
        // closing the Assistant gives it back.
        let mut back = restored(&h.app.saved_layout(), true, LARGE.0, LARGE.1)?;
        assert!(back.app.panels.assistant.open, "{card:?}");
        back.app.close_panel(Assistant);
        back.idle(5);
        assert!(
            !back.app.panels.get(card).collapsed,
            "{card:?}: the dock is gone"
        );
    }

    // A narrow window folds both cards, but that is saved as expanded.
    let narrow = start(sheet()?, 640.0, 740.0);
    assert!(narrow.app.panels.get(Browser).collapsed);
    assert!(narrow.app.panels.get(Inspector).collapsed);
    let value = stored(&narrow.app)?;
    assert_eq!(flag(&value, "browser", "collapsed"), Some(false));
    assert_eq!(flag(&value, "inspector", "collapsed"), Some(false));

    // A card the user collapsed stays collapsed across a restore, and closing
    // the dock beside it does not expand it.
    let mut h = start(sheet()?, LARGE.0, LARGE.1);
    h.click("inspector.toggle")?;
    h.open(Assistant, DockRight);
    let value = stored(&h.app)?;
    assert_eq!(flag(&value, "inspector", "collapsed"), Some(true));
    assert_eq!(flag(&value, "browser", "collapsed"), Some(false));
    let mut back = restored(&h.app.saved_layout(), true, LARGE.0, LARGE.1)?;
    assert!(back.app.panels.get(Inspector).collapsed);
    back.app.close_panel(Assistant);
    back.idle(5);
    assert!(
        back.app.panels.get(Inspector).collapsed,
        "closing the dock does not expand the user's choice"
    );
    Ok(())
}

#[test]
fn with_ai_features_off_a_saved_assistant_is_not_shown() -> Result<(), String> {
    let mut h = start(sheet()?, LARGE.0, LARGE.1);
    h.open(Assistant, Floating);
    assert!(h.rect(Assistant).is_some(), "the Assistant is open here");
    let saved = h.app.saved_layout();

    let off = restored(&saved, false, LARGE.0, LARGE.1)?;
    assert!(!off.app.show_ai_features);
    assert!(!off.app.panels.assistant.open, "closed by the restore");
    assert!(off.rect(Assistant).is_none(), "nothing is drawn");
    assert!(off.app.last_layout.assistant_panel_rect.is_none());
    assert!(
        !off.app
            .pending_platform_requests()
            .iter()
            .any(|r| format!("{r:?}").contains("AssistantSecretLoad")),
        "no key is read"
    );
    Ok(())
}

#[test]
fn reset_restores_the_default_rects_and_keeps_pinned_copies_and_document_tabs() -> Result<(), String>
{
    // What a fresh app shows, and what Waveforms looks like docked at the bottom.
    let fresh = start(sheet()?, LARGE.0, LARGE.1);
    let defaults = drawn(&fresh);
    let mut fresh_wave = start(sheet()?, LARGE.0, LARGE.1);
    fresh_wave.open(Waveforms, DockBottom);
    let wave_default = card(&fresh_wave, Waveforms)?;

    let mut h = start(sheet()?, LARGE.0, LARGE.1);
    h.open(Erc, DockRight);
    let dock = card(&h, Erc)?;
    h.drag(
        Pos2::new(dock.left() + 1.0, dock.center().y),
        Pos2::new(dock.left() - 80.0, dock.center().y),
    );
    h.open(Waveforms, DockBottom);
    // A document's own tab for the netlist. Headless hosts have no OS windows,
    // so a Window preference would be drawn floating and make no document window.
    h.open(Netlist, FullTab);
    h.app.panels.show_documents();
    h.idle(5);
    let pin = h.app.pin_panel(Erc)?;
    let pinned_before = h.app.pinned_panels().len();
    assert_eq!(h.app.document_placement(Netlist), Some(FullTab));

    // As an agent asks for it: the app takes the request on its next frame.
    h.app
        .session
        .execute("ui.layout.reset", &Value::Null)
        .map_err(|e| e.to_string())?;
    h.idle(20);

    let shown: Vec<PanelId> = drawn(&h)
        .into_iter()
        .filter_map(|(id, rect)| rect.map(|_| id))
        .collect();
    assert_eq!(shown, [Browser, Inspector], "only the side cards are drawn");
    for ((id, a), (_, b)) in drawn(&h).into_iter().zip(defaults) {
        assert!(same(a, b), "{id:?}: {a:?} after reset, {b:?} by default");
    }
    assert_eq!(
        h.app.pinned_panels().len(),
        pinned_before,
        "the pinned copy stays"
    );
    assert!(h.app.pinned_panels().iter().any(|p| p.key() == pin));
    assert_eq!(
        h.app.document_placement(Netlist),
        Some(FullTab),
        "the document's tab stays"
    );

    // A dock opened now starts at its default size, as in a fresh app.
    h.open(Waveforms, DockBottom);
    h.idle(10);
    assert!(
        same(h.rect(Waveforms), Some(wave_default)),
        "{:?} after reset, {wave_default:?} by default",
        h.rect(Waveforms)
    );
    Ok(())
}

#[test]
fn a_saved_floating_position_is_clamped_when_drawn_and_kept_in_the_store() -> Result<(), String> {
    let saved: SavedLayout = serde_json::from_value(json!({
        "version": 1,
        "panels": [{
            "panel": "netlist_preview", "open": true, "placement": "float",
            "pos": [1800, 1000], "size": [400, 300]
        }]
    }))
    .map_err(|e| e.to_string())?;

    // Smaller than the saved place: drawn inside the canvas, the store unchanged.
    let mut small = restored(&saved, false, 1000.0, 700.0)?;
    small.idle(10);
    let canvas = small.canvas()?;
    let rect = card(&small, Netlist)?;
    assert!(
        rect.left() >= canvas.left() - 1.0 && rect.right() <= canvas.right() + 1.0,
        "{rect:?} in {canvas:?}"
    );
    assert!(
        rect.top() >= canvas.top() - 1.0 && rect.bottom() <= canvas.bottom() + 1.0,
        "{rect:?} in {canvas:?}"
    );
    let value = stored(&small.app)?;
    let pos = entry(&value, "netlist_preview").and_then(|e| e["pos"].as_array().cloned());
    assert_eq!(
        pos,
        Some(vec![json!(1800.0), json!(1000.0)]),
        "store changed"
    );

    // Larger: drawn at the saved place.
    let large = restored(&saved, false, 2400.0, 1400.0)?;
    let at = card(&large, Netlist)?.min;
    assert!(
        (at - Pos2::new(1800.0, 1000.0)).abs().max_elem() <= 1.0,
        "{at:?}"
    );
    Ok(())
}

#[test]
fn restoring_starts_no_request_and_takes_no_focus() -> Result<(), String> {
    let saved: SavedLayout = serde_json::from_value(json!({
        "version": 1,
        "panels": [
            { "panel": "sim.drawer", "open": true, "placement": "float" },
            { "panel": "script_console", "open": true, "placement": "float" },
            { "panel": "waveform", "open": true, "placement": "right" },
            { "panel": "ai.panel", "open": true, "placement": "float" },
            { "panel": "netlist_preview", "open": true, "placement": "float" }
        ]
    }))
    .map_err(|e| e.to_string())?;

    let mut app = sheet()?;
    app.set_show_ai_features(true);
    // Whatever the sample and the setup asked for is not what restoring does.
    app.drain_platform_requests();
    app.apply_saved_layout(&saved);
    let h = start(app, LARGE.0, LARGE.1);
    assert!(
        h.app.pending_platform_requests().is_empty(),
        "{:?}",
        h.app.pending_platform_requests()
    );
    assert!(
        h.ctx.memory(|m| m.focused()).is_none(),
        "a widget took focus"
    );
    assert!(
        !h.app
            .pending_platform_requests()
            .iter()
            .any(|r| format!("{r:?}").contains("Simulation"))
    );
    Ok(())
}

#[test]
fn the_first_automatic_fit_uses_the_restored_layout() -> Result<(), String> {
    let saved: SavedLayout = serde_json::from_value(json!({
        "version": 1,
        "panels": [{ "panel": "netlist_preview", "open": true, "placement": "right" }]
    }))
    .map_err(|e| e.to_string())?;

    // A restore: once the frames have settled, the automatic fit has the camera
    // that an explicit fit_to_view() gives on the same app.
    let mut auto = restored(&saved, false, LARGE.0, LARGE.1)?;
    let automatic = camera(&auto);
    auto.app.fit_to_view();
    auto.idle(3);
    let explicit = camera(&auto);
    assert!(
        same_camera(automatic, explicit),
        "automatic fit {automatic:?} differs from fit_to_view() {explicit:?}"
    );

    // And the layout matters to the fit at all.
    let mut plain = start(sheet()?, LARGE.0, LARGE.1);
    plain.app.fit_to_view();
    plain.idle(3);
    assert_ne!(
        camera(&plain),
        explicit,
        "the docked Netlist should change the fit"
    );
    Ok(())
}

#[test]
fn an_inspector_opened_beside_a_right_dock_stays_open_after_a_restore() -> Result<(), String> {
    let mut h = start(sheet()?, LARGE.0, LARGE.1);
    h.open(Netlist, DockRight);
    assert!(h.app.panels.inspector.collapsed, "the dock folds it first");
    h.click("inspector.toggle")?;
    assert!(!h.app.panels.inspector.collapsed);

    let saved = h.app.saved_layout();
    let back = restored(&saved, false, LARGE.0, LARGE.1)?;
    assert_eq!(back.app.panels.placement(Netlist), DockRight);
    assert!(
        !back.app.panels.inspector.collapsed,
        "the user's toggle wins"
    );
    Ok(())
}
