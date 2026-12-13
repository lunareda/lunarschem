// SPDX-License-Identifier: GPL-3.0-or-later
use egui::{Event, Key, Modifiers, RawInput};

use ferroschem_ui_egui::components::form::*;
#[allow(unused_imports)]
use ferroschem_ui_egui::*;

#[test]
fn a_draft_commits_on_enter_only_when_it_changed() {
    let ctx = egui::Context::default();
    let value = "10k";
    let mut draft = value.to_owned();
    let frame = |draft: &mut String, events: Vec<Event>, focus: bool| {
        let mut commit = false;
        let _ = ctx.run(
            RawInput {
                events,
                ..RawInput::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let out = DraftField::new(draft, value).show(ui, &UiTheme::default());
                    if focus {
                        out.response.request_focus();
                    }
                    commit = out.commit;
                });
            },
        );
        commit
    };
    let enter = || Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    frame(&mut draft, Vec::new(), true);
    assert!(!frame(&mut draft, vec![enter()], false), "unchanged");
    frame(&mut draft, Vec::new(), true);
    frame(&mut draft, vec![Event::Text("0".into())], false);
    assert_eq!(draft, "10k0");
    assert!(frame(&mut draft, vec![enter()], false));
}
