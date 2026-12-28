// SPDX-License-Identifier: GPL-3.0-or-later
//! The question for a path that stands in for a file dialog the system does not have.

mod dock_support;

use dock_support::Harness;
use egui::{Event, Key, Modifiers};
use lunarschem_ui_egui::PathQuestion;

fn press(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn save_as() -> PathQuestion {
    PathQuestion {
        title: "Save As".to_owned(),
        confirm: "Save".to_owned(),
        path: Some("/designs/Untitled.lsch".to_owned()),
        note: "This system offers no file dialog.".to_owned(),
        error: None,
    }
}

#[test]
fn a_typed_name_replaces_the_suggested_one_and_enter_agrees() {
    let mut h = Harness::new();
    h.app.ask_for_path(save_as());
    h.idle(3);
    assert!(h.app.path_question_open());
    assert_eq!(h.app.take_path_answer(), None, "not answered yet");
    h.frame(vec![Event::Text("amp".to_owned()), press(Key::Enter)]);
    h.idle(2);
    assert!(!h.app.path_question_open());
    let answer = h.app.take_path_answer();
    assert_eq!(answer, Some(Some("/designs/amp.lsch".to_owned())));
    assert_eq!(h.app.take_path_answer(), None, "an answer is given once");
}

#[test]
fn escape_and_the_button_cancel_it() -> Result<(), String> {
    let mut h = Harness::new();
    h.app.ask_for_path(save_as());
    h.idle(3);
    h.frame(vec![press(Key::Escape)]);
    assert_eq!(h.app.take_path_answer(), Some(None));

    h.app.ask_for_path(save_as());
    h.idle(3);
    h.click("modal.path.cancel")?;
    assert_eq!(h.app.take_path_answer(), Some(None));
    Ok(())
}

/// Whether to replace a file: only the button says yes, not the Enter that ended the path before.
#[test]
fn replacing_a_file_takes_a_click() -> Result<(), String> {
    let mut h = Harness::new();
    let replace = PathQuestion {
        path: None,
        confirm: "Replace".to_owned(),
        ..save_as()
    };
    h.app.ask_for_path(replace.clone());
    h.idle(3);
    h.frame(vec![press(Key::Enter)]);
    assert_eq!(h.app.take_path_answer(), Some(None));

    h.app.ask_for_path(replace);
    h.idle(3);
    h.click("modal.path.confirm")?;
    assert_eq!(h.app.take_path_answer(), Some(Some(String::new())));
    Ok(())
}
