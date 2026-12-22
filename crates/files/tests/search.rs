// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_files::search` through the public API.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ferroschem_files::AssetSearch;
use std::fs;
use std::path::Path;

fn touch(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "v {xschem version=3.4.5 file_version=1.2}\n").unwrap();
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ferroschem-search-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// Two symbols with one name: the library's wins over the one beside the
/// sheet, as in xschem (the IHP pad gallery), and `./` means the sheet's.
#[test]
fn library_path_comes_before_the_sheets_folder() {
    let root = scratch("order");
    let sheet = root.join("design");
    let lib = root.join("lib");
    touch(&sheet.join("pad.sym"));
    touch(&lib.join("pad.sym"));
    touch(&sheet.join("only_here.sym"));
    let search = AssetSearch::new(Some(&sheet), std::slice::from_ref(&lib));

    assert_eq!(search.find("pad.sym"), Some(lib.join("pad.sym")));
    assert_eq!(search.find("./pad.sym"), Some(sheet.join("pad.sym")));
    assert_eq!(
        search.find("only_here.sym"),
        Some(sheet.join("only_here.sym"))
    );
    assert_eq!(search.find("../lib/pad.sym"), None);
    let _ = fs::remove_dir_all(&root);
}

/// A `.` in the library path puts the sheet's folder at that place.
#[test]
fn sheet_folder_listed_in_the_library_keeps_its_place() {
    let root = scratch("dot");
    let sheet = root.join("design");
    let lib = root.join("lib");
    touch(&sheet.join("pad.sym"));
    touch(&lib.join("pad.sym"));
    let search = AssetSearch::new(Some(&sheet), &[sheet.clone(), lib.clone()]);

    assert_eq!(search.find("pad.sym"), Some(sheet.join("pad.sym")));
    assert_eq!(search.dirs().len(), 2);
    let _ = fs::remove_dir_all(&root);
}

/// A PDK's `tests/not.sym` must not stand in for the built-in `devices/digital/not.sym`: with
/// SKY130 installed the PWM example lost its inverter to a transistor-level cell. A file of the
/// same path still wins, and a plain name is still found anywhere.
#[test]
fn a_built_in_path_is_not_answered_by_a_bare_file_name() {
    let root = scratch("builtin");
    let pdk = root.join("sky130_tests");
    let devices = root.join("xschem_library").join("devices");
    touch(&pdk.join("not.sym"));
    touch(&devices.join("res.sym"));
    let search = AssetSearch::new(None, &[pdk.clone(), devices.clone()]);
    let builtin = |_: &str| true;

    assert_eq!(
        search.find_unless_builtin("devices/digital/not.sym", builtin),
        None
    );
    assert_eq!(
        search.find_unless_builtin("devices/res.sym", builtin),
        Some(devices.join("res.sym"))
    );
    assert_eq!(search.find("not.sym"), Some(pdk.join("not.sym")));
    let _ = fs::remove_dir_all(&root);
}
