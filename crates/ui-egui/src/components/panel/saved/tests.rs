// SPDX-License-Identifier: GPL-3.0-or-later
//! Unit tests of the saved panel layout (ADR 0014): round trips, and stored
//! layouts that are damaged, foreign or hostile.

use egui::{Pos2, Vec2};
use serde_json::{Value, json};

use super::SavedLayout;
use crate::components::panel::spec::spec;
use crate::components::panel::state::{DockSide, PanelId, PanelLayout, PanelPlacement};

use PanelId::{Browser, Erc, FindReplace, Inspector, Netlist, SimSetup, Waveforms};
use PanelPlacement::{DockBottom, DockLeft, DockRight, Floating, FullTab, Window};

/// A stored layout of version 1 with these panel entries.
fn stored(panels: Value) -> Value {
    json!({ "version": 1, "panels": panels })
}

/// The layout that a restored `saved` gives, over the defaults.
fn restore(saved: &SavedLayout) -> PanelLayout {
    let mut layout = PanelLayout::default();
    layout.apply_saved(saved);
    layout
}

/// The layout that a stored value gives, over the defaults.
fn applied(value: &Value) -> PanelLayout {
    restore(&SavedLayout::from_value(value))
}

#[test]
fn every_panel_and_allowed_placement_survives_a_json_round_trip() -> Result<(), String> {
    for id in PanelId::ALL {
        for placement in spec(id).allowed.iter().copied() {
            if matches!(placement, Window | FullTab) {
                continue;
            }
            let mut layout = PanelLayout::default();
            layout.open(id);
            layout.set_placement(id, placement);
            if placement == Floating {
                layout.set_collapsed(id, true);
                let state = layout.get_mut(id);
                state.floating_pos = Some(Pos2::new(120.0, 240.0));
                state.floating_size = Some(Vec2::new(400.0, 300.0));
            }
            let before = *layout.get(id);

            let text = serde_json::to_string(&layout.to_saved()).map_err(|e| e.to_string())?;
            let saved: SavedLayout = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let after = *restore(&saved).get(id);

            let case = format!("{id:?} {placement:?}");
            assert_eq!(after.open, before.open, "{case}: open");
            assert_eq!(after.placement, placement, "{case}: placement");
            assert_eq!(after.floating_pos, before.floating_pos, "{case}: position");
            assert_eq!(after.floating_size, before.floating_size, "{case}: size");
            assert_eq!(after.collapsed, placement == Floating, "{case}: collapsed");
        }
    }
    Ok(())
}

#[test]
fn collapsed_is_kept_only_for_a_floating_panel() -> Result<(), String> {
    // The Sim Setup allows every dock, the left one included.
    for placement in [DockLeft, DockRight, DockBottom] {
        let mut layout = PanelLayout::default();
        layout.open(SimSetup);
        layout.set_placement(SimSetup, placement);
        assert_eq!(layout.get(SimSetup).placement, placement, "{placement:?}");
        // Set directly: the layout would not allow a docked card to collapse.
        layout.get_mut(SimSetup).collapsed = true;
        let saved = layout.to_saved();
        let entry = saved.panel(SimSetup).ok_or("no entry for the sim setup")?;
        assert_eq!(entry.collapsed, Some(false), "{placement:?}");
        assert!(!restore(&saved).get(SimSetup).collapsed, "{placement:?}");
    }
    Ok(())
}

#[test]
fn a_panel_in_a_window_or_full_tab_is_saved_closed_at_its_last_place() -> Result<(), String> {
    for last in [DockBottom, Floating] {
        for away in [Window, FullTab] {
            let mut layout = PanelLayout::default();
            layout.open(Netlist);
            layout.set_placement(Netlist, last);
            layout.get_mut(Netlist).floating_pos = Some(Pos2::new(300.0, 200.0));
            layout.set_placement(Netlist, away);

            let saved = layout.to_saved();
            let case = format!("{away:?} after {last:?}");
            let entry = saved.panel(Netlist).ok_or("no entry for the netlist")?;
            assert_eq!(entry.open, Some(false), "{case}: stored open");
            assert_eq!(entry.placement, Some(last), "{case}: stored placement");

            let restored = restore(&saved);
            assert!(!restored.get(Netlist).open, "{case}: open after restore");
            assert_eq!(restored.get(Netlist).placement, last, "{case}");
            assert_eq!(
                restored.get(Netlist).floating_pos,
                layout.get(Netlist).floating_pos,
                "{case}: position"
            );
        }
    }
    Ok(())
}

#[test]
fn input_that_is_not_an_object_gives_the_defaults() {
    for value in [Value::Null, json!([]), json!("x"), json!(7)] {
        assert_eq!(
            SavedLayout::from_value(&value),
            SavedLayout::default(),
            "{value}"
        );
    }
}

#[test]
fn only_version_one_is_read() -> Result<(), String> {
    let panels = json!([{ "panel": "netlist_preview", "open": true, "placement": "right" }]);
    for version in [None, Some(json!(0)), Some(json!(2)), Some(json!("1"))] {
        let mut value = json!({ "panels": panels.clone() });
        if let Some(version) = version {
            value["version"] = version;
        }
        assert_eq!(
            SavedLayout::from_value(&value),
            SavedLayout::default(),
            "{value}"
        );
    }
    let read = applied(&stored(panels));
    assert!(read.get(Netlist).open, "version 1 is read");
    assert_eq!(read.get(Netlist).placement, DockRight);
    Ok(())
}

#[test]
fn damaged_positions_and_sizes_are_dropped_and_the_rest_of_the_entry_is_kept() {
    for pos in [
        json!([1e300, 0]),
        json!([100001, 0]),
        json!(["a", 0]),
        json!([1]),
        json!([1, 2, 3]),
    ] {
        let value = stored(json!([
            { "panel": "netlist_preview", "placement": "right", "pos": pos.clone() }
        ]));
        let layout = applied(&value);
        assert_eq!(layout.get(Netlist).floating_pos, None, "{pos}");
        assert_eq!(layout.get(Netlist).placement, DockRight, "{pos}");
    }
    let edge = stored(json!([{ "panel": "netlist_preview", "pos": [-100000, 100000] }]));
    assert_eq!(
        applied(&edge).get(Netlist).floating_pos,
        Some(Pos2::new(-100000.0, 100000.0))
    );
    // Sizes are damaged the same way: a bad one is dropped, a limit is kept.
    let value = stored(json!([{ "panel": "netlist_preview", "size": [39, 300] }]));
    assert_eq!(applied(&value).get(Netlist).floating_size, None);
    let value = stored(json!([{ "panel": "netlist_preview", "size": [40, 20000] }]));
    assert_eq!(
        applied(&value).get(Netlist).floating_size,
        Some(Vec2::new(40.0, 20000.0))
    );
    let mut value = stored(json!([]));
    value["dock_size"] = json!({ "left": "300" });
    let left = SavedLayout::from_value(&value)
        .dock_size
        .get(DockSide::Left);
    assert_eq!(left, None);
    value["dock_size"] = json!({ "left": 40 });
    let left = SavedLayout::from_value(&value)
        .dock_size
        .get(DockSide::Left);
    assert_eq!(left, Some(40.0));
}

#[test]
fn damaged_floating_sizes_are_dropped_and_the_limits_are_kept() {
    let bad = [
        json!([39, 300]),
        json!([300, 20001]),
        json!([-5, 300]),
        json!([null, 300]),
        json!(["300", 300]),
        json!(39),
        json!(null),
        json!("300"),
    ];
    for size in bad {
        let value = stored(json!([{ "panel": "netlist_preview", "size": size.clone() }]));
        assert_eq!(applied(&value).get(Netlist).floating_size, None, "{size}");
    }
    for (x, y) in [(40, 20000), (20000, 40)] {
        let value = stored(json!([{ "panel": "netlist_preview", "size": [x, y] }]));
        assert_eq!(
            applied(&value).get(Netlist).floating_size,
            Some(Vec2::new(x as f32, y as f32))
        );
    }
}

#[test]
fn damaged_dock_sizes_are_dropped_and_the_limits_are_kept() {
    let sides = [
        ("left", DockSide::Left),
        ("right", DockSide::Right),
        ("bottom", DockSide::Bottom),
    ];
    for (name, dock) in sides {
        for size in [
            json!(39),
            json!(20001),
            json!(-5),
            json!(null),
            json!("300"),
        ] {
            let mut value = stored(json!([]));
            value["dock_size"] = json!({ name: size.clone() });
            let saved = SavedLayout::from_value(&value);
            assert_eq!(saved.dock_size.get(dock), None, "{name} {size}");
        }
        for size in [json!(40), json!(20000)] {
            let mut value = stored(json!([]));
            value["dock_size"] = json!({ name: size.clone() });
            let saved = SavedLayout::from_value(&value);
            let kept = size.as_f64().map(|n| n as f32);
            assert_eq!(saved.dock_size.get(dock), kept, "{name} {size}");
        }
    }
}

#[test]
fn an_unknown_or_disallowed_placement_gives_the_default() -> Result<(), String> {
    // Each case names a placement the panel cannot take, one that a stored layout never keeps,
    // or one that does not exist.
    let cases = [
        (Netlist, "sideways"),
        (Netlist, "window"),
        (Netlist, "tab"),
        (Browser, "bottom"),
        (Browser, "tab"),
        (Inspector, "bottom"),
        (FindReplace, "tab"),
    ];
    for (id, slug) in cases {
        let value = stored(json!([{ "panel": spec(id).id_prefix, "placement": slug }]));
        let layout = applied(&value);
        assert_eq!(
            layout.get(id).placement,
            spec(id).default_placement,
            "{id:?} {slug}"
        );
    }
    // The same layout still reads what is allowed.
    let value = stored(json!([
        { "panel": "browser", "placement": "left" },
        { "panel": "find", "placement": "bottom" }
    ]));
    let layout = applied(&value);
    assert_eq!(layout.get(Browser).placement, DockLeft);
    assert_eq!(layout.get(FindReplace).placement, DockBottom);
    Ok(())
}

#[test]
fn a_fixed_panel_is_always_open_and_a_closable_one_keeps_its_stored_state() {
    let value = stored(json!([
        { "panel": "browser", "open": false },
        { "panel": "inspector", "open": false },
        { "panel": "netlist_preview", "open": false },
        { "panel": "erc", "open": true, "placement": "right" }
    ]));
    let layout = applied(&value);
    assert!(layout.get(Browser).open, "the Browser stays");
    assert!(layout.get(Inspector).open, "the Inspector stays");
    assert!(!layout.get(Netlist).open, "a closed netlist stays closed");
    assert!(layout.get(Erc).open);
}

#[test]
fn an_unknown_panel_is_ignored_and_the_others_are_read() {
    let value = stored(json!([
        { "panel": "no_such_panel", "placement": "right", "open": true },
        { "placement": "right" },
        { "panel": "erc", "placement": "right", "open": true },
        // A repeated entry is ignored: the first one counts.
        { "panel": "erc", "placement": "left" }
    ]));
    let layout = applied(&value);
    assert_eq!(layout.get(Erc).placement, DockRight);
    assert!(layout.get(Erc).open);
}

#[test]
fn entries_past_sixty_four_are_not_read() -> Result<(), String> {
    let unknown = |count: usize| -> Vec<Value> {
        (0..count)
            .map(|i| json!({ "panel": format!("unknown_{i}") }))
            .collect()
    };
    let valid = json!({ "panel": "erc", "placement": "right", "open": true });

    let mut past_cap = unknown(64);
    past_cap.push(valid.clone());
    let saved = SavedLayout::from_value(&stored(Value::Array(past_cap)));
    assert!(saved.panel(Erc).is_none(), "the 65th entry is past the cap");

    let mut within_cap = unknown(63);
    within_cap.push(valid);
    let layout = applied(&stored(Value::Array(within_cap)));
    assert_eq!(
        layout.get(Erc).placement,
        DockRight,
        "the 64th entry is read"
    );
    assert!(layout.get(Erc).open);
    Ok(())
}

#[test]
fn an_active_tab_naming_a_closed_or_elsewhere_panel_is_harmless() {
    // The Sim Setup is docked on the left. The left dock names a closed panel
    // and the right dock names the Sim Setup, which is not on that side.
    let value = json!({
        "version": 1,
        "panels": [{ "panel": "sim.drawer", "open": true, "placement": "left" }],
        "active": { "left": "waveform", "right": "sim.drawer" }
    });
    let layout = applied(&value);
    assert!(!layout.get(Waveforms).open, "the closed panel stays closed");
    assert_eq!(layout.active(DockSide::Left, true), Some(SimSetup));
    assert_eq!(layout.active(DockSide::Right, true), None);
    assert!(layout.is_shown(SimSetup, true));
}
