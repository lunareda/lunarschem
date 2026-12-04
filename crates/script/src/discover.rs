// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounded upward discovery for `xschemrc` and `ferroschem.toml`.

use crate::host::ScriptVfs;

/// Default maximum parent directory levels walked by [`discover_project_files`].
pub const DEFAULT_DISCOVERY_MAX_DEPTH: usize = 5;

/// Paths discovered at the nearest project/PDK root directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveredProjectFiles {
    pub xschemrc: Option<String>,
    pub ferroschem_toml: Option<String>,
}

/// Walk upward from `start_dir` (at most `max_depth` parents) to locate the nearest
/// `ferroschem.toml` and/or `xschemrc`.
///
/// Stops immediately at the first directory containing either file (so unrelated ancestor
/// projects are never mixed), at any `.git` repository boundary, or upon reaching `$HOME`.
#[must_use]
pub fn discover_project_files(
    start_dir: &str,
    vfs: &dyn ScriptVfs,
    max_depth: usize,
) -> DiscoveredProjectFiles {
    let mut dir = normalize_dir(start_dir);
    if dir.is_empty() {
        return DiscoveredProjectFiles::default();
    }
    let home = vfs.env_var("HOME").map(|h| normalize_dir(&h));

    for _ in 0..=max_depth {
        if home.as_deref() == Some(dir.as_str()) {
            break;
        }

        let toml_path = join_path(&dir, "ferroschem.toml");
        let rc_path = join_path(&dir, "xschemrc");
        let has_toml = vfs.is_file(&toml_path);
        let has_rc = vfs.is_file(&rc_path);
        if has_toml || has_rc {
            return DiscoveredProjectFiles {
                xschemrc: has_rc.then_some(rc_path),
                ferroschem_toml: has_toml.then_some(toml_path),
            };
        }

        let git_path = join_path(&dir, ".git");
        if vfs.exists(&git_path) {
            break;
        }

        let Some(parent) = parent_dir(&dir) else {
            break;
        };
        dir = parent;
    }

    DiscoveredProjectFiles::default()
}

fn normalize_dir(raw: &str) -> String {
    let norm = raw.trim().replace('\\', "/");
    if norm == "/" {
        norm
    } else {
        norm.trim_end_matches('/').to_owned()
    }
}

fn join_path(dir: &str, file: &str) -> String {
    if dir == "/" {
        format!("/{file}")
    } else {
        format!("{dir}/{file}")
    }
}

fn parent_dir(dir: &str) -> Option<String> {
    if dir == "/" {
        return None;
    }
    if let Some((parent, _)) = dir.rsplit_once('/') {
        if parent.is_empty() {
            if dir.starts_with('/') {
                Some("/".to_owned())
            } else {
                None
            }
        } else {
            Some(parent.to_owned())
        }
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::MemoryVfs;

    #[test]
    fn finds_one_level_up_pdk_xschemrc_and_colocated_toml() {
        let mut vfs = MemoryVfs::new("/pdks/sky130A/libs.tech/xschem/sky130_tests");
        vfs.insert_file("/pdks/sky130A/libs.tech/xschem/xschemrc", "set PDK sky130A");
        vfs.insert_file(
            "/pdks/sky130A/libs.tech/xschem/ferroschem.toml",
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
            found.ferroschem_toml.as_deref(),
            Some("/pdks/sky130A/libs.tech/xschem/ferroschem.toml")
        );
    }

    #[test]
    fn closer_toml_blocks_ancestor_xschemrc_and_stops_at_git_and_home() {
        let mut vfs = MemoryVfs::new("/home/dev");
        vfs.env.insert("HOME".into(), "/home/dev".into());
        vfs.insert_file("/home/dev/xschemrc", "set STRAY 1");
        vfs.insert_file("/home/dev/work/xschemrc", "set ANCESTOR 1");
        vfs.insert_file(
            "/home/dev/work/proj/ferroschem.toml",
            "[project]\nname = \"p\"\n",
        );

        // Closer ferroschem.toml does not mix in parent xschemrc.
        let found =
            discover_project_files("/home/dev/work/proj/sub", &vfs, DEFAULT_DISCOVERY_MAX_DEPTH);
        assert_eq!(
            found.ferroschem_toml.as_deref(),
            Some("/home/dev/work/proj/ferroschem.toml")
        );
        assert_eq!(found.xschemrc, None);

        // .git boundary blocks climbing out to parent xschemrc.
        vfs.dirs.insert("/home/dev/work/repo/.git".into());
        let repo_found =
            discover_project_files("/home/dev/work/repo/sub", &vfs, DEFAULT_DISCOVERY_MAX_DEPTH);
        assert_eq!(repo_found, DiscoveredProjectFiles::default());

        // $HOME boundary blocks picking up stray ~/xschemrc.
        let home_found =
            discover_project_files("/home/dev/scratch", &vfs, DEFAULT_DISCOVERY_MAX_DEPTH);
        assert_eq!(home_found, DiscoveredProjectFiles::default());
    }
}
