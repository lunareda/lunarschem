// SPDX-License-Identifier: GPL-3.0-or-later
use egui::{Event, Modifiers, PointerButton, RawInput};

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    Lua,
    Tcl,
    Python,
}

fn row(ctx: &egui::Context, current: Lang, events: Vec<Event>) -> SegmentedResponse<Lang> {
    let mut out = None;
    let _ = ctx.run(
        RawInput {
            events,
            ..RawInput::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                out = Some(
                    Segmented::new(Some(current))
                        .option(Lang::Lua, "Lua")
                        .option(Lang::Tcl, "Tcl")
                        .segment(Segment::new(Lang::Python, "Python").badge(2))
                        .show(ui, &UiTheme::default()),
                );
            });
        },
    );
    out.unwrap_or(SegmentedResponse {
        picked: None,
        options: Vec::new(),
    })
}

#[test]
fn a_click_picks_and_the_arrows_move_the_choice() -> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let first = row(&ctx, Lang::Lua, Vec::new());
    let tcl = first
        .response(&Lang::Tcl)
        .ok_or("no Tcl option")?
        .rect
        .center();
    let press = |pressed| Event::PointerButton {
        pos: tcl,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    row(&ctx, Lang::Lua, vec![Event::PointerMoved(tcl), press(true)]);
    let clicked = row(&ctx, Lang::Lua, vec![press(false)]);
    assert_eq!(clicked.changed_from(&Lang::Lua), Some(&Lang::Tcl));

    // Focus the Tcl option, then Right moves to Python.
    clicked
        .response(&Lang::Tcl)
        .ok_or("no Tcl option")?
        .request_focus();
    row(&ctx, Lang::Tcl, Vec::new());
    let key = Event::Key {
        key: Key::ArrowRight,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let moved = row(&ctx, Lang::Tcl, vec![key]);
    assert_eq!(moved.picked, Some(Lang::Python));
    Ok(())
}
