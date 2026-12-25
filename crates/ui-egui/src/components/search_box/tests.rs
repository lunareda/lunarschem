// SPDX-License-Identifier: GPL-3.0-or-later
use egui::{Event, Modifiers, RawInput};

use super::*;

fn frame(ctx: &egui::Context, query: &mut String, focus: &mut bool, events: Vec<Event>) -> bool {
    let mut changed = false;
    let _ = ctx.run(
        RawInput {
            events,
            ..RawInput::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                changed = SearchBox::new(query)
                    .focus_pending(focus)
                    .show(ui, &UiTheme::default())
                    .changed;
            });
        },
    );
    changed
}

#[test]
fn esc_clears_the_text_and_keeps_the_focus() {
    let ctx = egui::Context::default();
    let mut query = String::new();
    let mut focus = true;
    frame(&ctx, &mut query, &mut focus, Vec::new());
    assert!(!focus, "the pending focus is taken");
    frame(
        &ctx,
        &mut query,
        &mut focus,
        vec![Event::Text("nmos".into())],
    );
    assert_eq!(query, "nmos");
    let esc = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    assert!(frame(&ctx, &mut query, &mut focus, vec![esc]));
    assert!(query.is_empty());
    frame(&ctx, &mut query, &mut focus, vec![Event::Text("r".into())]);
    assert_eq!(query, "r", "the field still has focus after Esc");
}

#[test]
fn a_new_search_replaces_the_last_one() {
    let ctx = egui::Context::default();
    let mut query = "pmos".to_owned();
    let mut focus = true;
    frame(&ctx, &mut query, &mut focus, Vec::new());
    frame(
        &ctx,
        &mut query,
        &mut focus,
        vec![Event::Text("ipin".into())],
    );
    assert_eq!(query, "ipin");
}
