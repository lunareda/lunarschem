// SPDX-License-Identifier: GPL-3.0-or-later
use egui::{Event, Modifiers, RawInput};

use super::*;

fn press(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn arrows_skip_disabled_rows_and_enter_activates() {
    let ctx = egui::Context::default();
    let rows = [
        ListRow::new("Wire"),
        ListRow::new("Probe").enabled(false),
        ListRow::new("Zoom"),
    ];
    let run = |selected, events| {
        let mut out = ListResponse::default();
        let _ = ctx.run(
            RawInput {
                events,
                ..RawInput::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    out = SelectList::new(selected).keyboard(true).show(
                        ui,
                        &UiTheme::default(),
                        &rows,
                        |_, _| {},
                    );
                });
            },
        );
        out
    };
    assert_eq!(run(Some(0), vec![press(Key::ArrowDown)]).selected, Some(2));
    assert_eq!(run(Some(2), vec![press(Key::ArrowDown)]).selected, None);
    assert_eq!(run(Some(2), vec![press(Key::Enter)]).activated, Some(2));
    assert_eq!(run(None, vec![press(Key::Enter)]).activated, Some(0));
}
