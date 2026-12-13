// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn native_menus_list_the_toolbar_menus_and_run_their_commands() {
    let mut ui = FerroSchemUi::new();
    let menus = ui.native_menus();
    let titles: Vec<&str> = menus.iter().map(|m| m.title).collect();
    assert_eq!(
        titles,
        ["File", "Schematic", "View", "Edit", "Inspect", "Simulate"]
    );
    let grid_on = ui.show_grid;
    ui.run_native_command("view.grid");
    ui.run_native_commands(&Context::default());
    assert_eq!(ui.show_grid, !grid_on);
}
