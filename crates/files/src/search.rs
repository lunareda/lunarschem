// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding the symbol and sheet files a design names, in the order xschem uses.
//!
//! A sheet names a symbol by a path such as `nmos.sym` or `devices/res.sym`.
//! xschem looks for it in each folder of the library path in turn and takes the
//! first file it finds; only when no library folder has it does it take the one
//! beside the sheet. A name that starts with `./` always means the sheet's own
//! folder. So when a library and the sheet's folder both hold a `pad.sym`, the
//! library's wins. The command line and the desktop app both search through
//! [`AssetSearch`], so that they never disagree about which file a name means.

use std::path::{Component, Path, PathBuf};

/// Where to look for the files a sheet names: the library folders in order,
/// then the sheet's own folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetSearch {
    sheet_dir: Option<PathBuf>,
    library: Vec<PathBuf>,
}

impl AssetSearch {
    /// Search the `library` folders in their order, then `sheet_dir`.
    ///
    /// A PDK may keep the sheets of its cells apart from their symbols, in
    /// `<cells>/sch/xschem` beside `<cells>/sym/xschem`; such a sheet folder is
    /// searched after the library folders.
    #[must_use]
    pub fn new(sheet_dir: Option<&Path>, library: &[PathBuf]) -> Self {
        let mut dirs: Vec<PathBuf> = Vec::new();
        let mut add = |dir: PathBuf| {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        };
        for dir in library {
            add(dir.clone());
        }
        for dir in library {
            if let (Some(tool), Some(sym)) = (dir.file_name(), dir.parent())
                && sym.file_name().is_some_and(|name| name == "sym")
            {
                let sheets = sym.with_file_name("sch").join(tool);
                if sheets.is_dir() {
                    add(sheets);
                }
            }
        }
        // `tb.sch` without a folder is in the current one.
        let sheet_dir = sheet_dir.map(|dir| {
            if dir.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                dir.to_path_buf()
            }
        });
        Self {
            sheet_dir,
            library: dirs,
        }
    }

    /// The folder of the sheet, if there is one.
    #[must_use]
    pub fn sheet_dir(&self) -> Option<&Path> {
        self.sheet_dir.as_deref()
    }

    /// No folder to search at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sheet_dir.is_none() && self.library.is_empty()
    }

    /// Every folder searched for a plain name, first to last.
    #[must_use]
    pub fn dirs(&self) -> Vec<&Path> {
        self.ordered(false)
    }

    /// Folders in search order: the library then the sheet's folder, or, for a
    /// name that starts with `./`, the sheet's folder first. Each folder once.
    fn ordered(&self, sheet_first: bool) -> Vec<&Path> {
        let mut out: Vec<&Path> = Vec::new();
        if sheet_first && let Some(dir) = self.sheet_dir.as_deref() {
            out.push(dir);
        }
        for dir in &self.library {
            if !out.contains(&dir.as_path()) {
                out.push(dir);
            }
        }
        if let Some(dir) = self.sheet_dir.as_deref()
            && !out.contains(&dir)
        {
            out.push(dir);
        }
        out
    }

    /// The file `reference` means, or `None` if no folder holds it.
    ///
    /// The path as written is tried in every folder first, so that
    /// `mips_cpu/top.sch` never matches an unrelated `top.sch`; only then is the
    /// file name alone tried. A `.sym` name also finds a `.fsym` file and the
    /// other way round. A name that climbs out of its folder with `..` is
    /// refused.
    #[must_use]
    pub fn find(&self, reference: &str) -> Option<PathBuf> {
        let norm = reference.trim().replace('\\', "/");
        let local = norm.starts_with("./");
        let clean = norm.trim_start_matches("./");
        if clean.is_empty()
            || Path::new(clean)
                .components()
                .any(|c| matches!(c, Component::ParentDir))
        {
            return None;
        }
        let base = clean.rsplit('/').next().unwrap_or(clean);
        if base.is_empty() || base == "." {
            return None;
        }
        let dirs = self.ordered(local);
        let first_file = |name: &str| {
            let mut names = vec![name.to_owned()];
            names.extend(extension_variants(name));
            dirs.iter()
                .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
                .find(|candidate| candidate.is_file())
        };
        first_file(clean).or_else(|| first_file(base))
    }
}

/// The other spellings of a symbol name: `.sym` and `.fsym` stand for each
/// other, and a name without either may mean both.
fn extension_variants(path: &str) -> Vec<String> {
    if let Some(stem) = path.strip_suffix(".sym") {
        vec![format!("{stem}.fsym")]
    } else if let Some(stem) = path.strip_suffix(".fsym") {
        vec![format!("{stem}.sym")]
    } else {
        vec![format!("{path}.sym"), format!("{path}.fsym")]
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::AssetSearch;
    use std::fs;
    use std::path::Path;

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "v {xschem version=3.4.5 file_version=1.2}\n").unwrap();
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ferroschem-search-{name}-{}", std::process::id()));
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
}
