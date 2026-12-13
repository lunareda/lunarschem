// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn entry(id: &str, category: &str) -> PaletteEntry {
    PaletteEntry {
        id: id.to_owned(),
        label: id.to_owned(),
        category: category.to_owned(),
        enabled: true,
        reason: None,
    }
}

#[test]
fn recent_commands_lead_an_empty_search_and_the_rest_are_grouped() {
    let entries = || {
        vec![
            entry("sim.run", "simulation"),
            entry("edit.undo", "edit"),
            entry("net.list", "query"),
            entry("edit.redo", "edit"),
        ]
    };
    let mut recent = Vec::new();
    for id in ["edit.redo", "sim.run", "edit.redo"] {
        remember_recent(&mut recent, id);
    }
    assert_eq!(recent, ["edit.redo", "sim.run"]);

    let order = |show| -> Vec<(String, String)> {
        order_entries(entries(), &recent, show)
            .into_iter()
            .map(|(e, section)| (e.id, section))
            .collect()
    };
    let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    };
    assert_eq!(
        order(true),
        pairs(&[
            ("edit.redo", "Recent"),
            ("sim.run", "Recent"),
            ("edit.undo", "Edit"),
            ("net.list", "Query"),
        ])
    );
    assert_eq!(
        order(false),
        pairs(&[
            ("edit.undo", "Edit"),
            ("edit.redo", "Edit"),
            ("net.list", "Query"),
            ("sim.run", "Simulation"),
        ])
    );
}
