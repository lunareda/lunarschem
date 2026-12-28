// SPDX-License-Identifier: GPL-3.0-or-later
//! Restored tabs and the saved mark (slice 2d). A tab restored with `dirty: false`
//! reads unchanged and one restored with `dirty: true` reads changed, both when
//! shown and in the background.

use super::RestoredTabInput;
use crate::app::LunarSchemUi;

const TEXT: &str = "(lunarschem_sch (version 1))\n";

fn restored(title: &str, dirty: bool) -> RestoredTabInput {
    RestoredTabInput {
        title: title.to_owned(),
        source_path: Some(format!("/designs/{title}")),
        text: TEXT.to_owned(),
        dirty,
        unsaved_sheets: Vec::new(),
        sheets: Vec::new(),
        history: None,
    }
}

/// Title and `dirty` flag of every tab, in tab order.
fn flags(ui: &LunarSchemUi) -> Vec<(String, bool)> {
    ui.tab_summaries()
        .into_iter()
        .map(|tab| (tab.title, tab.dirty))
        .collect()
}

#[test]
fn restored_tabs_follow_their_dirty_flag_shown_or_in_the_background() {
    let mut ui = LunarSchemUi::new();
    let count = ui.replace_workspace_tabs(
        vec![restored("clean.lsch", false), restored("edited.lsch", true)],
        0,
        &[],
    );
    assert_eq!(count, 2);
    let expected = vec![
        ("clean.lsch".to_owned(), false),
        ("edited.lsch".to_owned(), true),
    ];
    assert_eq!(flags(&ui), expected, "as restored, the first tab shown");

    assert!(ui.switch_tab(1));
    assert_eq!(flags(&ui), expected, "after showing the edited tab");
    assert!(ui.is_active_dirty());
}
