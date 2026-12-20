// SPDX-License-Identifier: GPL-3.0-or-later
use egui::{Event, Modifiers, PointerButton, RawInput};

use super::*;

/// Draw `W` and `L` rows (or nothing when `draw` is false) and return the response.
fn frame(
    ctx: &egui::Context,
    drafts: &mut [String; 2],
    draw: bool,
    events: Vec<Event>,
) -> Option<PropRowsResponse> {
    let mut out = None;
    let _ = ctx.run(
        RawInput {
            events,
            ..RawInput::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if !draw {
                    return;
                }
                let [w, l] = drafts;
                let mut rows = [
                    PropRow {
                        key: "W",
                        draft: w,
                        removable: true,
                    },
                    PropRow {
                        key: "L",
                        draft: l,
                        removable: true,
                    },
                ];
                out = Some(PropRows::new("test").show(ui, &UiTheme::default(), &mut rows, None));
            });
        },
    );
    out
}

fn control(resp: Option<&PropRowsResponse>, name: &str) -> Option<Pos2> {
    resp?
        .controls
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, r)| r.center())
}

/// Press and release at `pos`; returns the response of the release frame.
fn click(ctx: &egui::Context, drafts: &mut [String; 2], pos: Pos2) -> Option<PropRowsResponse> {
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(
        ctx,
        drafts,
        true,
        vec![Event::PointerMoved(pos), button(true)],
    );
    frame(ctx, drafts, true, vec![button(false)])
}

/// A slip on the remove button must not lose a property: the first press only
/// asks, Remove confirms, and the question goes away when the rows stop being
/// drawn (another object was selected).
#[test]
fn removing_a_property_takes_a_confirmation() -> Result<(), &'static str> {
    let ctx = egui::Context::default();
    let mut drafts = [String::from("1"), String::from("0.5")];
    let first = frame(&ctx, &mut drafts, true, Vec::new());
    let trash = control(first.as_ref(), "remove.L").ok_or("no remove button for L")?;

    let asked = click(&ctx, &mut drafts, trash);
    assert_eq!(asked.as_ref().and_then(|r| r.remove), None);
    let shown = frame(&ctx, &mut drafts, true, Vec::new());
    let confirm = control(shown.as_ref(), "remove_confirm.L").ok_or("no confirmation")?;

    let removed = click(&ctx, &mut drafts, confirm);
    assert_eq!(removed.as_ref().and_then(|r| r.remove), Some(1));

    // Arm again, then skip a frame without the rows: the question is gone.
    click(&ctx, &mut drafts, trash);
    frame(&ctx, &mut drafts, false, Vec::new());
    let back = frame(&ctx, &mut drafts, true, Vec::new());
    assert!(control(back.as_ref(), "remove_confirm.L").is_none());
    Ok(())
}
