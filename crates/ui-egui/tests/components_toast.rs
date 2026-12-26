// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_ui_egui::components::toast::*;
#[allow(unused_imports)]
use lunarschem_ui_egui::*;

#[test]
fn the_same_text_replaces_and_the_oldest_timed_one_makes_room() {
    let mut stack = ToastStack::default();
    stack.push(Severity::Error, "a");
    stack.push(Severity::Info, "b");
    stack.push(Severity::Error, "a");
    assert_eq!(stack.texts().collect::<Vec<_>>(), ["b", "a"]);
    for text in ["c", "d", "e"] {
        stack.push(Severity::Error, text);
    }
    assert_eq!(stack.texts().collect::<Vec<_>>(), ["a", "c", "d", "e"]);
    assert_eq!(stack.newest_error(), Some("e"));
    stack.clear_errors();
    assert_eq!(stack.texts().count(), 0);
}
