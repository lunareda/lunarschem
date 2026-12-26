// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_ui_egui::shell::tools::*;
#[allow(unused_imports)]
use lunarschem_ui_egui::*;

#[test]
fn every_quick_bar_tool_is_in_a_menu_and_ids_are_unique() {
    for id in DEFAULT_QUICK_BAR {
        let found = tool(id);
        assert!(
            found.is_some_and(Tool::quick),
            "{id} is not a quick bar tool"
        );
    }
    for (index, entry) in TOOLS.iter().enumerate() {
        assert!(
            TOOLS
                .iter()
                .skip(index + 1)
                .all(|other| other.id != entry.id),
            "{} is listed twice",
            entry.id
        );
        let schematic = entry.docs != Docs::Symbol;
        assert!(
            menu_tools(entry.menu, schematic)
                .iter()
                .any(|t| t.id == entry.id)
        );
    }
}
