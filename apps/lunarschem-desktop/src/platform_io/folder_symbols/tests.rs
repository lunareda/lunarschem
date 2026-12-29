// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::time::Duration;

use serde_json::json;

use super::super::load_file_into_ui;
use super::super::workspace_files::{open_workspace, ops, refresh_workspace_files};
use super::*;

const SHEET: &str = "(lunarschem_sch\n  (version 1)\n)\n";

fn symbol(pin: &str) -> String {
    format!(
        "(lunarschem_sym\n  (version 1)\n  (prop \"type\" \"subcircuit\")\n  (pin \"{pin}\" (dir inout) (at 0 0) (size 5 5))\n)\n"
    )
}

/// A project with `designs/` on its library path and the symbols `designs/<name>`.
fn project(tag: &str, symbols: &[&str]) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("ls_folder_symbols_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let write = |name: &str, text: &str| -> Result<(), String> {
        let path = dir.join(name);
        let folder = path.parent().ok_or("no folder")?;
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        fs::write(path, text).map_err(|e| e.to_string())
    };
    write(
        "lunarschem.toml",
        "[workspace]\nschema = 1\n[libraries]\nsearch_paths = [\"designs\"]\n",
    )?;
    write("tb/tb.lsch", SHEET)?;
    for name in symbols {
        write(&format!("designs/{name}"), &symbol("p"))?;
    }
    lunarschem_files::real_path(&dir).map_err(|e| e.to_string())
}

fn listed(ui: &mut LunarSchemUi) -> Result<Vec<String>, String> {
    let list = json!({ "library": "project" });
    let list = ui.session.execute("lib.list", &list);
    let list = list.map_err(|e| e.to_string())?;
    let items = list["items"].as_array().cloned().unwrap_or_default();
    Ok(items
        .iter()
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .collect())
}

/// Updates the picker as the window does, until its list is there.
fn read(picker: &mut FolderSymbols, ui: &mut LunarSchemUi) -> Result<(), String> {
    let (wake, woken) = channel();
    let wake = move || {
        let _ = wake.send(());
    };
    if picker.update(ui, &[], wake) {
        return Ok(());
    }
    woken
        .recv_timeout(Duration::from_secs(60))
        .map_err(|e| format!("no list: {e}"))?;
    if picker.update(ui, &[], || {}) {
        Ok(())
    } else {
        Err("the list was not collected".to_owned())
    }
}

fn place(ui: &mut LunarSchemUi, symbol: &str) -> Result<(), String> {
    let part = json!({ "symbol": symbol, "pos": [0, 0], "name": "X1" });
    let placed = ui.session.execute("sch.instance.place", &part);
    placed.map(|_| ()).map_err(|e| e.to_string())
}

#[test]
fn the_picker_lists_the_projects_symbols_and_follows_a_rename() -> Result<(), String> {
    let dir = project("rename", &["amp.lsym", "blocks/bias.lsym", "broken.lsym"])?;
    fs::write(dir.join("designs/broken.lsym"), "(nothing").map_err(|e| e.to_string())?;
    let root = lunarschem_script::normalize_dir(&dir.to_string_lossy());
    let mut ui = LunarSchemUi::new();
    let mut picker = FolderSymbols::default();
    open_workspace(&mut ui, &dir, &[])?;
    load_file_into_ui(&mut ui, &dir.join("tb/tb.lsch"), &[], true)?;
    assert!(!picker.update(&mut ui, &[], || {}));
    assert!(picker.reading.is_none(), "nothing is read while closed");
    assert!(listed(&mut ui)?.is_empty());

    ui.open_component_picker();
    read(&mut picker, &mut ui)?;
    assert!(!picker.update(&mut ui, &[], || {}));
    assert!(picker.reading.is_none(), "read once");
    assert_eq!(listed(&mut ui)?, ["blocks/bias.lsym", "amp.lsym"]);

    // Opened and edited, the symbol is held by every tab under its old name.
    load_file_into_ui(&mut ui, &dir.join("designs/amp.lsym"), &[], true)?;
    let tb = ui.active_tab_index() - 1;
    assert!(ui.switch_tab(tb));
    ops::rename_workspace_entry(&mut ui, &root, "designs/amp.lsym", "designs/amp_rtl.lsym")?;
    read(&mut picker, &mut ui)?;
    assert_eq!(listed(&mut ui)?, ["blocks/bias.lsym", "amp_rtl.lsym"]);

    ops::rename_workspace_entry(&mut ui, &root, "designs/blocks", "designs/cells")?;
    read(&mut picker, &mut ui)?;
    assert_eq!(listed(&mut ui)?, ["cells/bias.lsym", "amp_rtl.lsym"]);

    // The picker offers a placed one under its new name, and the sheet keeps its part.
    place(&mut ui, "amp_rtl.lsym")?;
    super::super::PartsLoaded::default().load_new(&mut ui, &[]);
    ops::rename_workspace_entry(&mut ui, &root, "designs/amp_rtl.lsym", "designs/amp2.lsym")?;
    read(&mut picker, &mut ui)?;
    assert_eq!(listed(&mut ui)?, ["cells/bias.lsym", "amp2.lsym"]);
    let part = ui
        .session
        .execute("lib.inspect", &json!({ "id": "amp_rtl.lsym" }));
    assert!(part.is_ok(), "{part:?}");
    ops::delete_workspace_entry(&mut ui, &root, "designs/amp2.lsym", false)?;
    read(&mut picker, &mut ui)?;
    assert_eq!(listed(&mut ui)?, ["cells/bias.lsym"]);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_new_sheet_lists_them_and_a_file_without_a_workspace_its_neighbours() -> Result<(), String> {
    let dir = project("new_sheet", &["amp.lsym"])?;
    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    ui.open_new_tab();
    ui.open_component_picker();
    read(&mut FolderSymbols::default(), &mut ui)?;
    assert_eq!(listed(&mut ui)?, ["amp.lsym"]);
    place(&mut ui, "amp.lsym")?;

    let mut ui = LunarSchemUi::new();
    fs::write(dir.join("tb/load.lsym"), symbol("p")).map_err(|e| e.to_string())?;
    fs::remove_file(dir.join("lunarschem.toml")).map_err(|e| e.to_string())?;
    load_file_into_ui(&mut ui, &dir.join("tb/tb.lsch"), &[], true)?;
    ui.open_component_picker();
    read(&mut FolderSymbols::default(), &mut ui)?;
    assert_eq!(listed(&mut ui)?, ["load.lsym"]);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn of_two_files_with_one_name_the_one_a_sheet_would_load_is_listed() -> Result<(), String> {
    let dir = project("same_name", &["amp.lsym"])?;
    fs::write(dir.join("tb/amp.lsym"), symbol("other")).map_err(|e| e.to_string())?;
    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    load_file_into_ui(&mut ui, &dir.join("tb/tb.lsch"), &[], true)?;
    ui.open_component_picker();
    read(&mut FolderSymbols::default(), &mut ui)?;
    assert_eq!(listed(&mut ui)?, ["amp.lsym", "tb/amp.lsym"]);
    let info = ui
        .session
        .execute("lib.inspect", &json!({ "id": "amp.lsym" }));
    let info = info.map_err(|e| e.to_string())?;
    assert_eq!(info["pins"][0]["name"], "p");
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_large_project_is_read_beside_the_window_and_only_in_part() -> Result<(), String> {
    let names: Vec<String> = (0..600).map(|i| format!("cell_{i:03}.lsym")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let dir = project("large", &names)?;
    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    refresh_workspace_files(&mut ui, None);
    ui.open_component_picker();
    let window = std::thread::current().id();
    let (tell, told) = channel();
    let mut picker = FolderSymbols::default();
    picker.update(&mut ui, &[], move || {
        let _ = tell.send(std::thread::current().id());
    });
    let reader = told
        .recv_timeout(Duration::from_secs(60))
        .map_err(|e| e.to_string())?;
    assert_ne!(reader, window, "the window does not wait for the disk");
    picker.update(&mut ui, &[], || {});
    let list = json!({ "library": "project", "limit": 1000 });
    let list = ui.session.execute("lib.list", &list);
    assert_eq!(
        list.map_err(|e| e.to_string())?["total"],
        MAX_FOLDER_SYMBOLS
    );
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_list_for_another_tab_or_a_closed_picker_is_dropped() -> Result<(), String> {
    let dir = project("dropped", &["amp.lsym"])?;
    let mut ui = LunarSchemUi::new();
    open_workspace(&mut ui, &dir, &[])?;
    let mut picker = FolderSymbols::default();
    let late = |picker: &mut FolderSymbols| {
        // A read that is still running when the window goes on.
        let (send, receive) = channel();
        picker.reading = Some(receive);
        send
    };
    ui.open_component_picker();
    read(&mut picker, &mut ui)?;
    let send = late(&mut picker);
    ui.open_new_tab();
    ui.open_component_picker();
    read(&mut picker, &mut ui)?;
    assert!(send.send(Files::new()).is_err(), "nobody waits for it");
    assert_eq!(listed(&mut ui)?, ["amp.lsym"]);
    let send = late(&mut picker);
    ui.close_component_picker();
    assert!(!picker.update(&mut ui, &[], || {}));
    assert!(send.send(Files::new()).is_err());
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_name_means_a_file_or_a_file_in_a_folder() {
    let is = |old: &str, dir: bool, name: &str| names(Path::new(old), dir, Path::new(name));
    assert!(is("/p/designs/amp.lsym", false, "amp.lsym"));
    assert!(is("/p/designs/amp.lsym", false, "designs/amp.lsym"));
    assert!(!is("/p/designs/amp.lsym", false, "mp.lsym"));
    assert!(!is("/p/designs/amp.lsym", false, "other/amp.lsym"));
    assert!(is("/p/designs/blocks", true, "blocks/bias.lsym"));
    assert!(is("/p/designs/blocks", true, "blocks/deep/bias.lsym"));
    assert!(!is("/p/designs/blocks", true, "bias.lsym"));
    assert!(!is("/p/designs/blocks", true, "cells/bias.lsym"));
}
