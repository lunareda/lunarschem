// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn damaged_or_foreign_stored_choices_fall_back_to_defaults() {
    let defaults = ToolbarPrefs::default();
    assert_eq!(ToolbarPrefs::from_value(&json!("junk")), defaults);
    assert_eq!(
        ToolbarPrefs::from_value(&json!({"version": 99, "collapsed": true})),
        defaults
    );
    let odd = ToolbarPrefs::from_value(&json!({
        "version": 1,
        "quick_bar": ["no.such.tool", 7, "edit.copy"],
        "collapsed": "yes",
    }));
    assert_eq!(odd, defaults);
    let kept = ToolbarPrefs::from_value(&json!({
        "version": 1,
        "quick_bar": ["sim.run", "bogus", "tool.wire", "sim.run"],
        "quick_bar_shown": false,
    }));
    assert_eq!(kept.quick_bar, vec!["sim.run", "tool.wire"]);
    assert!(!kept.quick_bar_shown);
    assert_eq!(ToolbarPrefs::from_value(&kept.to_value()), kept);
}
