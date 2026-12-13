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
