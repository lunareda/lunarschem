// SPDX-License-Identifier: GPL-3.0-or-later
use egui::{Event, Modifiers, PointerButton, RawInput, output::OutputEvent};

use super::*;

/// Click the button and return what it reports to assistive technology.
fn click_info(button: UiButton<'static>) -> Option<WidgetInfo> {
    let ctx = egui::Context::default();
    let frame = |events: Vec<Event>| {
        let input = RawInput {
            events,
            ..RawInput::default()
        };
        ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                button.show(ui, &UiTheme::default());
            });
        })
    };
    frame(Vec::new());
    frame(Vec::new());
    // Inside the first widget of the central panel.
    let pos = Pos2::new(14.0, 14.0);
    let press = |pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    frame(press(true));
    frame(press(false))
        .platform_output
        .events
        .into_iter()
        .find_map(|event| match event {
            OutputEvent::Clicked(info) => Some(info),
            _ => None,
        })
}

#[test]
fn buttons_report_their_name_and_state() -> Result<(), &'static str> {
    let labelled =
        click_info(UiButton::new().label("Copy").tooltip("Copy all")).ok_or("no click")?;
    assert_eq!(labelled.label.as_deref(), Some("Copy"));
    assert_eq!(labelled.selected, None);
    assert!(labelled.enabled);

    let toggle = click_info(
        UiButton::new()
            .icon(IconId::Close)
            .tooltip("Close")
            .selected(true),
    )
    .ok_or("no click")?;
    assert_eq!(toggle.label.as_deref(), Some("Close"));
    assert_eq!(toggle.selected, Some(true));
    Ok(())
}
