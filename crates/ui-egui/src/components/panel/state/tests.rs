// SPDX-License-Identifier: GPL-3.0-or-later
//! Unit tests of the panel layout.

use super::*;

use PanelId::{Assistant, Netlist, ScriptConsole, SimSetup, Waveforms};
use PanelPlacement::{DockBottom, DockLeft, DockRight, Floating, FullTab, Window};

#[derive(Debug, Clone, Copy)]
enum Op {
    Open(PanelId),
    Close(PanelId),
    Move(PanelId, PanelPlacement),
    Documents,
}

fn check(layout: &PanelLayout, step: &str) {
    for (side, stored) in [
        (DockSide::Left, layout.active_left),
        (DockSide::Right, layout.active_right),
        (DockSide::Bottom, layout.active_bottom),
    ] {
        if let Some(id) = stored {
            let state = layout.get(id);
            assert!(
                state.open && state.placement == side.placement(),
                "{step}: {id:?} active on {side:?}"
            );
        }
        assert_eq!(
            stored.is_some(),
            layout.docked(side, true).next().is_some(),
            "{step}: {side:?}"
        );
    }
    if let Some(id) = layout.active_tab {
        let state = layout.get(id);
        assert!(state.open && state.placement == FullTab, "{step}: {id:?}");
    }
}

#[test]
fn invariants_hold_over_open_close_move_and_activate_sequences() {
    use Op::{Close, Documents, Move, Open};
    let sequences: [&[Op]; 8] = [
        &[
            Move(Assistant, DockLeft),
            Open(Assistant),
            Move(SimSetup, DockLeft),
            Open(SimSetup),
            Move(SimSetup, DockRight),
            Move(SimSetup, DockLeft),
            Close(SimSetup),
            Move(Assistant, FullTab),
            Move(Assistant, DockLeft),
            Close(Assistant),
        ],
        &[
            Move(Netlist, Window),
            Open(Netlist),
            Open(Waveforms),
            Move(Waveforms, Window),
            Move(Waveforms, DockRight),
            Move(Netlist, DockRight),
            Move(Netlist, Window),
            Close(Netlist),
        ],
        &[
            Move(ScriptConsole, DockBottom),
            Open(ScriptConsole),
            Move(Netlist, FullTab),
            Open(Netlist),
            Move(ScriptConsole, Window),
            Documents,
            Move(Netlist, Window),
            Open(Netlist),
            Move(Netlist, Floating),
        ],
        &[Open(Waveforms), Open(Netlist), Close(Waveforms)],
        &[
            Move(ScriptConsole, DockRight),
            Move(Netlist, DockRight),
            Open(ScriptConsole),
            Open(Netlist),
            Open(Waveforms),
            Open(Netlist),
            Close(Netlist),
            Close(ScriptConsole),
            Close(Waveforms),
        ],
        &[
            Open(Waveforms),
            Open(Netlist),
            Move(Netlist, DockBottom),
            Move(Waveforms, DockBottom),
            Move(Netlist, FullTab),
            Move(Waveforms, FullTab),
            Documents,
            Open(Netlist),
            Close(Netlist),
            Move(Waveforms, Floating),
        ],
        &[
            Move(Netlist, FullTab),
            Open(Netlist),
            Move(Netlist, DockRight),
        ],
        &[
            Close(ScriptConsole),
            Documents,
            Move(ScriptConsole, DockBottom),
        ],
    ];
    for (n, sequence) in sequences
        .iter()
        .enumerate()
        .flat_map(|item| [(item, false), (item, true)])
        .map(|((n, s), windows)| ((n, windows), s))
    {
        let mut layout = PanelLayout::default();
        layout.set_os_windows(n.1);
        for (i, op) in sequence.iter().enumerate() {
            match *op {
                Open(id) => layout.open(id),
                Close(id) => layout.close(id),
                Move(id, placement) => layout.set_placement(id, placement),
                Documents => layout.show_documents(),
            }
            check(&layout, &format!("sequence {n:?} step {i} {op:?}"));
        }
    }
}

#[test]
fn closing_the_active_dock_panel_activates_its_neighbour() {
    let mut layout = PanelLayout::default();
    layout.set_placement(ScriptConsole, DockRight);
    layout.open(ScriptConsole);
    layout.open(Waveforms);
    assert_eq!(layout.active(DockSide::Right, true), Some(Waveforms));
    assert!(!layout.is_shown(ScriptConsole, true));
    layout.close(Waveforms);
    assert_eq!(layout.active(DockSide::Right, true), Some(ScriptConsole));
    layout.close(ScriptConsole);
    assert_eq!(layout.active(DockSide::Right, true), None);
}

#[test]
fn the_front_floating_panel_is_the_one_used_last() {
    let main = |id| Some(FloatingId::Main(id));
    let front = |layout: &PanelLayout, sch| layout.front_floating(sch, |_| false);
    let mut layout = PanelLayout::default();
    layout.open(ScriptConsole);
    layout.open(Netlist);
    assert_eq!(front(&layout, true), main(Netlist));
    layout.touch(ScriptConsole);
    assert_eq!(front(&layout, true), main(ScriptConsole));
    layout.set_collapsed(ScriptConsole, true);
    assert_eq!(front(&layout, true), main(Netlist));
    assert_eq!(front(&layout, false), None);
    layout.raise(FloatingId::Pinned(3));
    assert_eq!(
        layout.front_floating(false, |key| key == 3),
        Some(FloatingId::Pinned(3))
    );
    layout.forget_pinned(3);
    assert_eq!(layout.front_floating(false, |_| true), None);
}

#[test]
fn opening_in_the_background_keeps_the_current_tab() {
    let mut layout = PanelLayout::default();
    layout.set_placement(Netlist, FullTab);
    layout.open(Netlist);
    layout.open_in_background(Waveforms);
    assert_eq!(layout.active_tab(true), Some(Netlist));
    assert_eq!(layout.waveforms.placement, DockRight);
    assert_eq!(layout.active(DockSide::Right, true), None);
    check(&layout, "background");
    layout.show_documents();
    assert_eq!(layout.active(DockSide::Right, true), Some(Waveforms));
}

#[test]
fn hidden_netlist_gives_up_its_dock_without_closing() {
    let mut layout = PanelLayout::default();
    layout.set_placement(Netlist, DockBottom);
    layout.open(Netlist);
    assert_eq!(layout.active(DockSide::Bottom, false), None);
    assert!(layout.netlist.open);
    assert_eq!(layout.active(DockSide::Bottom, true), Some(Netlist));
}

#[test]
fn only_the_side_panels_sim_setup_and_the_assistant_dock_left() {
    for id in PanelId::ALL {
        let mut layout = PanelLayout::default();
        let before = layout.get(id).placement;
        layout.set_placement(id, DockLeft);
        let after = layout.get(id).placement;
        if matches!(
            id,
            PanelId::Browser | PanelId::Inspector | SimSetup | Assistant | PanelId::History
        ) {
            assert_eq!(after, DockLeft, "{id:?}");
        } else {
            assert_eq!(after, before, "{id:?}");
        }
    }
}

#[test]
fn the_left_and_right_docks_keep_their_own_panels_and_sizes() {
    let mut layout = PanelLayout::default();
    layout.set_placement(Assistant, DockLeft);
    layout.open(Assistant);
    layout.set_placement(SimSetup, DockLeft);
    layout.open(SimSetup);
    layout.set_placement(Netlist, DockRight);
    layout.open(Netlist);
    // Tabs follow the panel order, not the order the panels were opened in.
    assert_eq!(
        layout.docked(DockSide::Left, true).collect::<Vec<_>>(),
        [SimSetup, Assistant]
    );
    assert_eq!(layout.active(DockSide::Left, true), Some(SimSetup));
    assert_eq!(layout.active(DockSide::Right, true), Some(Netlist));
    layout.close(SimSetup);
    assert_eq!(layout.active(DockSide::Left, true), Some(Assistant));
    assert_eq!(layout.active(DockSide::Right, true), Some(Netlist));
    layout.close(Assistant);
    assert_eq!(layout.active(DockSide::Left, true), None);
    assert_eq!(layout.active(DockSide::Right, true), Some(Netlist));
    layout.set_dock_size(DockSide::Left, 333.0);
    assert_eq!(layout.dock_size(DockSide::Left), Some(333.0));
    assert_eq!(layout.dock_size(DockSide::Right), None);
    // Sizes that are not finite or not plausible are not stored.
    layout.set_dock_size(DockSide::Left, f32::NAN);
    layout.set_dock_size(DockSide::Left, -40.0);
    assert_eq!(layout.dock_size(DockSide::Left), Some(333.0));
}
