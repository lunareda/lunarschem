// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless tests: what the Assistant panel must keep reachable, and what the
//! command palette must not offer while AI features are off.

mod dock_support;

use dock_support::Harness;
use egui::{Event, Modifiers, MouseWheelUnit, Pos2, Vec2};
use ferroschem_ui_egui::{PanelId, PanelPlacement};
use serde_json::json;

fn assistant(size: Vec2, placement: PanelPlacement) -> Result<Harness, String> {
    let mut h = Harness::new();
    h.size = size;
    h.open(PanelId::Assistant, placement);
    for n in 1..=3 {
        let y = 20.0 * f64::from(n);
        h.app
            .session
            .execute(
                "ai.proposal.stage",
                &json!({
                    "label": format!("Add wire {n}"),
                    "commands": [{
                        "id": "sch.wire.add",
                        "params": { "a": [100.0, y], "b": [140.0, y], "route": "direct" }
                    }]
                }),
            )
            .map_err(|e| e.to_string())?;
    }
    h.idle(3);
    h.click("ai.settings.toggle")?;
    h.idle(10);
    Ok(h)
}

/// Scroll the conversation until `name` is wholly between the panel header and
/// the composer.
fn scroll_to(h: &mut Harness, name: &str) -> Result<Pos2, String> {
    let mut seen = String::new();
    for _ in 0..60 {
        let panel = h.rect(PanelId::Assistant).ok_or("no panel")?;
        let composer = h.control("ai.composer.input")?;
        let rect = h.control(name)?;
        if rect.top() >= panel.top() && rect.bottom() <= composer.top() {
            return Ok(rect.center());
        }
        seen = format!("{rect:?} panel {panel:?} composer {composer:?}");
        let up = if rect.top() < panel.top() { 1.0 } else { -1.0 };
        let over = Pos2::new(panel.center().x, composer.top() - 20.0);
        h.frame(vec![
            Event::PointerMoved(over),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: Vec2::new(0.0, 30.0 * up),
                modifiers: Modifiers::NONE,
            },
        ]);
        h.idle(12);
    }
    Err(format!("{name} cannot be reached: {seen}"))
}

#[test]
fn proposals_can_be_decided_with_setup_open() -> Result<(), String> {
    for (size, placement) in [
        (Vec2::new(1280.0, 800.0), PanelPlacement::DockBottom),
        (Vec2::new(640.0, 560.0), PanelPlacement::Floating),
    ] {
        let case = format!("{size:?} {placement:?}");
        let mut h = assistant(size, placement)?;
        let panel = h.rect(PanelId::Assistant).ok_or("no panel")?;
        for name in ["ai.composer.input", "ai.composer.send"] {
            let rect = h.control(name)?;
            assert!(
                panel.contains_rect(rect.shrink(1.0)),
                "{case} {name}: {rect:?} outside {panel:?}"
            );
        }
        for (name, left) in [("ai.proposal.reject.1", 2), ("ai.proposal.approve.2", 1)] {
            let at = scroll_to(&mut h, name).map_err(|e| format!("{case}: {e}"))?;
            h.button(at, true);
            h.button(at, false);
            h.idle(10);
            assert_eq!(h.app.session.proposals().len(), left, "{case} {name}");
        }
    }
    Ok(())
}

#[test]
fn a_long_prompt_scrolls_inside_the_composer() -> Result<(), String> {
    for placement in [PanelPlacement::Floating, PanelPlacement::DockBottom] {
        let mut h = Harness::new();
        h.open(PanelId::Assistant, placement);
        let short = h.control("ai.composer.input")?.height();
        h.app.assistant.prompt_draft = "another line of the prompt\n".repeat(80);
        h.idle(5);
        let panel = h.rect(PanelId::Assistant).ok_or("no panel")?;
        let input = h.control("ai.composer.input")?;
        let send = h.control("ai.composer.send")?;
        assert!(input.height() > short, "{placement:?}: did not grow");
        assert!(input.height() <= 130.0, "{placement:?}: {input:?}");
        assert!(panel.contains_rect(send.shrink(1.0)), "{placement:?}");
        assert!(panel.contains_rect(input.shrink(1.0)), "{placement:?}");
        assert!(
            h.control("ai.review_before_apply").is_ok() || h.has("ai.review_before_apply"),
            "{placement:?}"
        );
    }
    Ok(())
}

#[test]
fn the_palette_offers_no_ai_commands_while_ai_features_are_off() -> Result<(), String> {
    let mut h = Harness::new();
    let listed = |h: &mut Harness| {
        h.app.command_palette_open = true;
        h.app.command_palette_query = "ai.".to_owned();
        h.idle(3);
        h.app
            .last_layout
            .registered_controls
            .iter()
            .filter(|c| c.starts_with("palette.item.ai."))
            .count()
    };
    assert_eq!(listed(&mut h), 0);

    let review = h.app.session.ai_review_before_apply();
    h.app.execute_palette_command("ai.config.set");
    let error = h.app.last_error().map(str::to_owned).ok_or("not refused")?;
    assert!(error.contains("AI features are off"), "{error}");
    assert_eq!(h.app.session.ai_review_before_apply(), review);

    h.app.set_show_ai_features(true);
    assert!(listed(&mut h) > 0);
    Ok(())
}
