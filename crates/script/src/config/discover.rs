// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounded upward discovery for `xschemrc` and the workspace files (`lunarschem.toml`,
//! `lunarschem.yaml` and the local file beside them).

use crate::host::ScriptVfs;

/// Default maximum parent directory levels walked by [`discover_project_files`].
pub const DEFAULT_DISCOVERY_MAX_DEPTH: usize = 5;

/// Paths discovered at the nearest project/PDK root directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveredProjectFiles {
    pub xschemrc: Option<String>,
    pub lunarschem_toml: Option<String>,
    /// `lunarschem.yaml` (or `.yml`), the shared workspace file written in YAML.
    pub workspace_yaml: Option<String>,
    /// `lunarschem.local.toml` / `.yaml`, this machine's own settings.
    pub local: Option<String>,
}

/// Walk upward from `start_dir` (at most `max_depth` parents) to locate the nearest
/// `lunarschem.toml` and/or `xschemrc`.
///
/// Stops immediately at the first directory containing either file (so unrelated ancestor
/// projects are never mixed), at any `.git` repository boundary, or upon reaching `$HOME`.
#[must_use]
pub fn discover_project_files(
    start_dir: &str,
    vfs: &dyn ScriptVfs,
    max_depth: usize,
) -> DiscoveredProjectFiles {
    let mut dir = resolve_start_dir(start_dir, vfs);
    if dir.is_empty() {
        return DiscoveredProjectFiles::default();
    }
    let home = vfs
        .env_var("HOME")
        .map(|h| collapse_dot_segments(&normalize_dir(&h)));

    for _ in 0..=max_depth {
        if home.as_deref() == Some(dir.as_str()) {
            break;
        }

        let toml_path = ["lunarschem.toml", crate::config::workspace::OLD_FILE_NAME]
            .into_iter()
            .map(|n| join_path(&dir, n))
            .find(|p| vfs.is_file(p));
        let rc_path = join_path(&dir, "xschemrc");
        let has_rc = vfs.is_file(&rc_path);
        let yaml = ["lunarschem.yaml", "lunarschem.yml"]
            .into_iter()
            .map(|n| join_path(&dir, n))
            .find(|p| vfs.is_file(p));
        let local = crate::config::workspace::LOCAL_FILE_NAMES
            .into_iter()
            .map(|n| join_path(&dir, n))
            .find(|p| vfs.is_file(p));
        if toml_path.is_some() || has_rc || yaml.is_some() || local.is_some() {
            return DiscoveredProjectFiles {
                xschemrc: has_rc.then_some(rc_path),
                lunarschem_toml: toml_path,
                workspace_yaml: yaml,
                local,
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

/// The folder `raw` as a workspace names its root: with `/` on every system, and none at the end.
#[must_use]
pub fn normalize_dir(raw: &str) -> String {
    let norm = raw.trim().replace('\\', "/");
    if norm == "/" {
        norm
    } else {
        norm.trim_end_matches('/').to_owned()
    }
}

fn is_absolute_vfs_path(norm: &str) -> bool {
    norm.starts_with('/')
        || (norm.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && norm.as_bytes().get(1) == Some(&b':'))
}

fn resolve_start_dir(start_dir: &str, vfs: &dyn ScriptVfs) -> String {
    let norm = normalize_dir(start_dir);
    if norm.is_empty() {
        return String::new();
    }
    let combined = if is_absolute_vfs_path(&norm) {
        norm
    } else {
        let cwd = normalize_dir(&vfs.current_dir());
        if cwd.is_empty() || cwd == "." {
            norm
        } else if norm == "." {
            cwd
        } else {
            join_path(&cwd, &norm)
        }
    };
    collapse_dot_segments(&combined)
}

fn collapse_dot_segments(path: &str) -> String {
    let is_abs = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    let mut drive: Option<&str> = None;
    for (idx, seg) in path.split('/').enumerate() {
        if idx == 0
            && !is_abs
            && seg.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && seg.as_bytes().get(1) == Some(&b':')
            && seg.len() == 2
        {
            drive = Some(seg);
            continue;
        }
        match seg {
            "" | "." => {}
            ".." => {
                if let Some(&last) = parts.last()
                    && last != ".."
                {
                    parts.pop();
                } else if !is_abs && drive.is_none() {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    if let Some(d) = drive {
        if parts.is_empty() {
            format!("{d}/")
        } else {
            format!("{d}/{}", parts.join("/"))
        }
    } else if is_abs {
        if parts.is_empty() {
            "/".to_owned()
        } else {
            format!("/{}", parts.join("/"))
        }
    } else if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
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
