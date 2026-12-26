// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `settings::prefs_saver`.

use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use lunarschem_ui_egui::{LunarSchemUi, PanelId, PanelPlacement};
use std::env;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

fn scratch(name: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    env::temp_dir().join(format!("lunarschem_{name}_{}_{nanos}", std::process::id()))
}

fn frame(ctx: &egui::Context, ui: &mut LunarSchemUi, events: Vec<Event>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
        events,
        ..RawInput::default()
    };
    let _ = ctx.run(input, |ctx| ui.ui(ctx));
}

fn press(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

#[test]
fn waits_for_quiet_and_for_the_pointer_and_leaves_no_temporary_file() -> Result<(), String> {
    let dir = scratch("saver");
    let path = dir.join("prefs.json");
    let ctx = egui::Context::default();
    let mut ui = LunarSchemUi::new();
    frame(&ctx, &mut ui, Vec::new());
    let mut saver = PrefsSaver::new(DesktopPreferences::from_ui(&ui));
    let mut tick = |ui: &LunarSchemUi, now| {
        saver.tick(
            &path,
            DesktopPreferences::from_ui(ui),
            now,
            ui.pointer_held(),
        )
    };

    assert_eq!(tick(&ui, 0.0), None, "nothing changed");
    ui.set_panel_placement(PanelId::Netlist, PanelPlacement::DockRight);
    frame(&ctx, &mut ui, press(Pos2::new(600.0, 400.0), true));
    assert!(tick(&ui, 1.0).is_some());
    assert!(tick(&ui, 9.0).is_some(), "the pointer is still down");
    assert!(!path.exists());

    frame(&ctx, &mut ui, press(Pos2::new(600.0, 400.0), false));
    assert_eq!(tick(&ui, 9.1), None);
    let loaded = DesktopPreferences::load_from_path(&path).ok_or("not written")?;
    assert_eq!(loaded.layout, Some(ui.saved_layout()));
    let names: Vec<_> = fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(|entry| entry.ok().map(|e| e.file_name()))
        .collect();
    assert_eq!(names, ["prefs.json"]);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn exit_writes_at_once_and_a_failed_write_is_not_repeated() {
    let dir = scratch("saver_fail");
    let path = dir.join("prefs.json");
    let mut saver = PrefsSaver::new(DesktopPreferences::default());
    let changed = DesktopPreferences {
        scroll_zooms: false,
        ..DesktopPreferences::default()
    };
    saver.flush(&path, changed.clone());
    assert_eq!(
        DesktopPreferences::load_from_path(&path),
        Some(changed.clone())
    );

    // A directory in the way of the file makes the rename fail.
    let blocked = dir.join("blocked.json");
    assert!(fs::create_dir_all(blocked.join("inside")).is_ok());
    let other = DesktopPreferences::default();
    assert!(saver.tick(&blocked, other.clone(), 0.0, false).is_some());
    assert_eq!(saver.tick(&blocked, other.clone(), 1.0, false), None);
    assert_eq!(saver.tick(&blocked, other, 2.0, false), None);
    let leftovers = fs::read_dir(&dir).map_or(0, Iterator::count);
    assert_eq!(leftovers, 2, "the temporary file is removed");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_write_replaces_an_existing_file_and_leaves_no_temporary_file() -> Result<(), String> {
    let dir = scratch("saver_replace");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("prefs.json");
    fs::write(&path, b"{\"old\": true}").map_err(|e| e.to_string())?;

    let changed = DesktopPreferences {
        scroll_zooms: false,
        ..DesktopPreferences::default()
    };
    changed.save_to_path(&path)?;
    assert_eq!(DesktopPreferences::load_from_path(&path), Some(changed));
    let names: Vec<_> = fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(|entry| entry.ok().map(|e| e.file_name()))
        .collect();
    assert_eq!(names, ["prefs.json"]);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
