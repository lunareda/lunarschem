// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_script::discover` through the public API.

use lunarschem_script::discover::{
    DEFAULT_DISCOVERY_MAX_DEPTH, DiscoveredProjectFiles, discover_project_files,
};
use lunarschem_script::host::MemoryVfs;

#[test]
fn finds_one_level_up_pdk_xschemrc_and_colocated_toml() {
    let mut vfs = MemoryVfs::new("/pdks/sky130A/libs.tech/xschem/sky130_tests");
    vfs.insert_file("/pdks/sky130A/libs.tech/xschem/xschemrc", "set PDK sky130A");
    vfs.insert_file(
        "/pdks/sky130A/libs.tech/xschem/lunarschem.toml",
        "[pdk]\nname = \"sky130A\"\n",
    );

    let found = discover_project_files(
        "/pdks/sky130A/libs.tech/xschem/sky130_tests",
        &vfs,
        DEFAULT_DISCOVERY_MAX_DEPTH,
    );
    assert_eq!(
        found.xschemrc.as_deref(),
        Some("/pdks/sky130A/libs.tech/xschem/xschemrc")
    );
    assert_eq!(
        found.lunarschem_toml.as_deref(),
        Some("/pdks/sky130A/libs.tech/xschem/lunarschem.toml")
    );

    // A project made by FerroSchem keeps its settings.
    let mut old = MemoryVfs::new("/old");
    old.insert_file("/old/ferroschem.toml", "[pdk]\nname = \"sky130A\"\n");
    let found = discover_project_files("/old", &old, DEFAULT_DISCOVERY_MAX_DEPTH);
    assert_eq!(
        found.lunarschem_toml.as_deref(),
        Some("/old/ferroschem.toml")
    );
}

#[test]
fn closer_toml_blocks_ancestor_xschemrc_and_stops_at_git_and_home() {
    let mut vfs = MemoryVfs::new("/home/dev");
    vfs.env.insert("HOME".into(), "/home/dev".into());
    vfs.insert_file("/home/dev/xschemrc", "set STRAY 1");
    vfs.insert_file("/home/dev/work/xschemrc", "set ANCESTOR 1");
    vfs.insert_file(
        "/home/dev/work/proj/lunarschem.toml",
        "[project]\nname = \"p\"\n",
    );

    // Closer lunarschem.toml does not mix in parent xschemrc.
    let found =
        discover_project_files("/home/dev/work/proj/sub", &vfs, DEFAULT_DISCOVERY_MAX_DEPTH);
    assert_eq!(
        found.lunarschem_toml.as_deref(),
        Some("/home/dev/work/proj/lunarschem.toml")
    );
    assert_eq!(found.xschemrc, None);

    // .git boundary blocks climbing out to parent xschemrc.
    vfs.dirs.insert("/home/dev/work/repo/.git".into());
    let repo_found =
        discover_project_files("/home/dev/work/repo/sub", &vfs, DEFAULT_DISCOVERY_MAX_DEPTH);
    assert_eq!(repo_found, DiscoveredProjectFiles::default());

    // $HOME boundary blocks picking up stray ~/xschemrc.
    let home_found = discover_project_files("/home/dev/scratch", &vfs, DEFAULT_DISCOVERY_MAX_DEPTH);
    assert_eq!(home_found, DiscoveredProjectFiles::default());
}

#[test]
fn resolves_relative_start_dir_against_vfs_cwd() {
    let mut vfs = MemoryVfs::new("/pdks/sky130A/libs.tech/xschem/sky130_tests");
    vfs.insert_file("/pdks/sky130A/libs.tech/xschem/xschemrc", "set PDK sky130A");
    vfs.env.insert("HOME".into(), "/home/dev".into());

    let from_dot = discover_project_files(".", &vfs, DEFAULT_DISCOVERY_MAX_DEPTH);
    assert_eq!(
        from_dot.xschemrc.as_deref(),
        Some("/pdks/sky130A/libs.tech/xschem/xschemrc")
    );

    vfs.cwd = "/pdks/sky130A/libs.tech/xschem".into();
    let from_sub = discover_project_files("sky130_tests", &vfs, DEFAULT_DISCOVERY_MAX_DEPTH);
    assert_eq!(
        from_sub.xschemrc.as_deref(),
        Some("/pdks/sky130A/libs.tech/xschem/xschemrc")
    );
}
