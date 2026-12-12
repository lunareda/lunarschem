// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless tests for keyboard shortcuts: a key press means the same whether
//! its modifiers are still held when the frame runs or were let go within it.

mod dock_support;

use dock_support::{Harness, RAW};
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect};
use ferroschem_ui_egui::{ActiveTool, PanelId};

type Setup = fn(&mut Harness) -> Result<(), String>;

struct Case {
    key: Key,
    modifiers: Modifiers,
    setup: Setup,
}

const NONE: Modifiers = Modifiers::NONE;
const CMD: Modifiers = Modifiers::COMMAND;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CMD_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::COMMAND
};

fn plain(_: &mut Harness) -> Result<(), String> {
    Ok(())
}
fn selected(h: &mut Harness) -> Result<(), String> {
    h.app.select_all();
    Ok(())
}
fn zoomed(h: &mut Harness) -> Result<(), String> {
    // Let the fit that follows loading happen first.
    h.idle(10);
    h.app.camera.zoom *= 3.0;
    Ok(())
}
fn two_tabs(h: &mut Harness) -> Result<(), String> {
    h.app.open_new_tab();
    Ok(())
}
fn copied(h: &mut Harness) -> Result<(), String> {
    h.app.select_all();
    h.app.copy_selection(None)
}
fn edited(h: &mut Harness) -> Result<(), String> {
    h.app.select_all();
    h.app.delete_selection()
}
fn undone(h: &mut Harness) -> Result<(), String> {
    edited(h)?;
    h.app.undo()
}
fn wiring(h: &mut Harness) -> Result<(), String> {
    h.app.set_tool(ActiveTool::Wire);
    Ok(())
}
fn highlighted(h: &mut Harness) -> Result<(), String> {
    h.app.toggle_highlight_net("VIN");
    Ok(())
}
fn net_selected(h: &mut Harness) -> Result<(), String> {
    h.app.select_net(Some("VIN".to_owned()));
    Ok(())
}

fn case(key: Key, modifiers: Modifiers, setup: Setup) -> Case {
    Case {
        key,
        modifiers,
        setup,
    }
}

/// Every shortcut, with the state it needs to have a visible effect.
fn shortcuts() -> Vec<Case> {
    use Key::*;
    vec![
        case(N, CMD, plain),
        case(O, CMD, plain),
        case(S, CMD, plain),
        case(S, CMD_SHIFT, plain),
        case(W, CMD, two_tabs),
        case(C, CMD, selected),
        case(X, CMD, selected),
        case(V, CMD, copied),
        case(D, CMD, selected),
        case(F, CMD, plain),
        case(H, CMD, plain),
        case(Z, CMD, edited),
        case(Z, CMD_SHIFT, undone),
        case(Y, CMD, undone),
        case(A, CMD, plain),
        case(Num0, CMD, zoomed),
        case(Plus, CMD, plain),
        case(Equals, CMD, plain),
        case(Minus, CMD, plain),
        case(Backtick, Modifiers::CTRL, plain),
        case(W, SHIFT, plain),
        case(F, SHIFT, selected),
        case(K, SHIFT, highlighted),
        case(F, NONE, zoomed),
        case(G, NONE, plain),
        case(OpenBracket, NONE, plain),
        case(CloseBracket, NONE, plain),
        case(Plus, NONE, plain),
        case(Equals, NONE, plain),
        case(Minus, NONE, plain),
        case(S, NONE, plain),
        case(A, NONE, plain),
        case(B, NONE, plain),
        case(W, NONE, plain),
        case(I, NONE, plain),
        case(P, NONE, plain),
        case(L, NONE, plain),
        case(T, NONE, plain),
        case(M, NONE, selected),
        case(K, NONE, net_selected),
        case(F5, NONE, plain),
        case(Space, NONE, wiring),
        case(R, NONE, selected),
        case(X, NONE, selected),
        case(Y, NONE, selected),
        case(Backspace, NONE, selected),
        case(Delete, NONE, selected),
        case(Escape, NONE, wiring),
    ]
}

/// Everything a shortcut can change.
fn state(h: &mut Harness) -> String {
    let requests: Vec<String> = h
        .app
        .drain_platform_requests()
        .iter()
        .map(|r| format!("{r:?}").chars().take(24).collect())
        .collect();
    let app = &h.app;
    format!(
        "tabs={} pending={} find={} replace={} palette={} picker={} console={} waves={:?} \
         tool={:?} paste={} drag={} zoom={:.4} at={:.1},{:.1} grid={} spacing={} rev={} \
         selected={:?} highlighted={} elbow={:?} clip={} requests={requests:?}",
        app.tab_count(),
        app.pending_tab_close.is_some(),
        app.panels.get(PanelId::FindReplace).open,
        app.find_replace.replace_mode,
        app.command_palette_open,
        app.component_picker.open,
        app.panels.get(PanelId::ScriptConsole).open,
        app.waveform_mode(),
        app.active_tool,
        app.paste_tool.is_some(),
        app.drag_move.is_some(),
        app.camera.zoom,
        app.camera.offset.x,
        app.camera.offset.y,
        app.show_grid,
        app.grid_spacing,
        app.session.revision(),
        app.session.selection,
        app.session.highlighted_nets().len(),
        app.wire_draw.elbow,
        app.clipboard_snippet.is_some(),
    )
}

fn run(h: &mut Harness, modifiers: Modifiers, events: Vec<Event>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, h.size)),
        modifiers,
        events,
        ..RawInput::default()
    };
    let app = &mut h.app;
    let _ = h.ctx.run(input, |ctx| app.ui(ctx));
}

fn key_event(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

/// The state before and after the case's key, `held` or released within a frame.
fn press(case: &Case, modifiers: Modifiers, held: bool) -> Result<(String, String), String> {
    let mut h = Harness::new();
    h.app.deliver_raw_import("test.raw", RAW);
    h.app.close_panel(PanelId::Waveforms);
    (case.setup)(&mut h)?;
    h.idle(10);
    let before = state(&mut h);
    let down = key_event(case.key, true, modifiers);
    let up = key_event(case.key, false, modifiers);
    if held {
        run(&mut h, modifiers, vec![down]);
        run(&mut h, modifiers, vec![up]);
    } else {
        run(&mut h, Modifiers::NONE, vec![down, up]);
    }
    h.idle(10);
    Ok((before, state(&mut h)))
}

#[test]
fn a_shortcut_released_within_one_frame_does_what_a_held_one_does() -> Result<(), String> {
    let mut failures = Vec::new();
    for case in shortcuts() {
        let name = format!("{:?} {:?}", case.modifiers, case.key);
        let (before, held) = press(&case, case.modifiers, true)?;
        let (_, quick) = press(&case, case.modifiers, false)?;
        if held == before {
            failures.push(format!("{name}: no visible effect"));
        }
        if held != quick {
            failures.push(format!("{name}:\n  held  {held}\n  quick {quick}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

/// Keys that also mean something with Ctrl or Cmd are left out of those rows.
#[test]
fn a_plain_shortcut_ignores_a_press_with_ctrl_cmd_or_alt() -> Result<(), String> {
    let command_keys: Vec<Key> = shortcuts()
        .iter()
        .filter(|c| c.modifiers.command || c.modifiers.ctrl)
        .map(|c| c.key)
        .collect();
    // Brackets need AltGr or Option on some layouts, and Esc and the delete
    // keys act whatever is held.
    let lenient = [
        Key::OpenBracket,
        Key::CloseBracket,
        Key::Escape,
        Key::Delete,
        Key::Backspace,
    ];
    let mut failures = Vec::new();
    for case in shortcuts()
        .iter()
        .filter(|c| !c.modifiers.command && !c.modifiers.ctrl && !lenient.contains(&c.key))
    {
        let mut extras = vec![Modifiers::ALT];
        if !command_keys.contains(&case.key) {
            extras.extend([Modifiers::COMMAND, Modifiers::CTRL]);
        }
        for extra in extras {
            let modifiers = case.modifiers.plus(extra);
            let (before, after) = press(case, modifiers, false)?;
            if before != after {
                failures.push(format!("{modifiers:?} {:?} acted", case.key));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[test]
fn ctrl_counts_as_command() -> Result<(), String> {
    let case = case(Key::F, Modifiers::CTRL, plain);
    let (_, after) = press(&case, Modifiers::CTRL, false)?;
    assert!(after.contains("find=true"), "{after}");
    Ok(())
}

#[test]
fn clipboard_events_work_alone_and_do_not_double_with_their_keys() -> Result<(), String> {
    let cmd_key = |key| key_event(key, true, Modifiers::COMMAND);
    for with_key in [false, true] {
        let mut h = Harness::new();
        h.app.select_all();
        h.idle(3);
        let both = |key, event: Event| {
            if with_key {
                vec![cmd_key(key), event]
            } else {
                vec![event]
            }
        };

        run(&mut h, NONE, both(Key::C, Event::Copy));
        h.idle(2);
        let snippet = h.app.clipboard_snippet.clone().ok_or("nothing copied")?;

        let revision = h.app.session.revision();
        run(&mut h, NONE, both(Key::X, Event::Cut));
        h.idle(2);
        assert!(h.app.session.selection.is_empty(), "{with_key}: not cut");
        assert_eq!(h.app.session.revision(), revision + 1, "{with_key}");

        run(&mut h, NONE, both(Key::V, Event::Paste(snippet)));
        h.idle(2);
        assert_eq!(h.app.active_tool, ActiveTool::Paste, "{with_key}");
        assert!(h.app.last_command_error.is_none(), "{with_key}");
    }
    Ok(())
}

/// AltGr as Windows reports it.
const ALTGR: Modifiers = Modifiers {
    alt: true,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};
const CTRL_ALT: Modifiers = Modifiers {
    command: false,
    ..ALTGR
};

#[test]
fn brackets_step_the_grid_however_the_layout_types_them() -> Result<(), String> {
    let mut failures = Vec::new();
    for key in [Key::OpenBracket, Key::CloseBracket] {
        for (modifiers, steps) in [
            (Modifiers::NONE, true),
            (Modifiers::ALT, true),
            (ALTGR, true),
            (CTRL_ALT, true),
            (Modifiers::CTRL, false),
            (Modifiers::COMMAND, false),
            (Modifiers::MAC_CMD, false),
        ] {
            let (before, after) = press(&case(key, modifiers, plain), modifiers, false)?;
            if (before != after) != steps {
                failures.push(format!(
                    "{modifiers:?} {key:?}: stepped {}",
                    before != after
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[test]
fn ctrl_alt_is_not_a_command() -> Result<(), String> {
    for modifiers in [ALTGR, CTRL_ALT] {
        for key in [Key::S, Key::X, Key::W] {
            let (before, after) = press(&case(key, modifiers, two_tabs), modifiers, false)?;
            assert_eq!(before, after, "{modifiers:?} {key:?}");
            let (before, after) = press(&case(key, modifiers, selected), modifiers, false)?;
            assert_eq!(before, after, "{modifiers:?} {key:?}");
        }
    }
    Ok(())
}

#[test]
fn delete_and_escape_act_with_modifiers_held() -> Result<(), String> {
    let cases = [
        case(Key::Delete, Modifiers::COMMAND, selected),
        case(Key::Backspace, Modifiers::COMMAND, selected),
        case(Key::Delete, Modifiers::ALT, selected),
        case(Key::Escape, Modifiers::CTRL, wiring),
        case(Key::Escape, Modifiers::COMMAND, wiring),
        case(Key::Escape, Modifiers::ALT, wiring),
    ];
    for case in cases {
        let (before, after) = press(&case, case.modifiers, false)?;
        assert_ne!(before, after, "{:?} {:?}", case.modifiers, case.key);
    }
    Ok(())
}
