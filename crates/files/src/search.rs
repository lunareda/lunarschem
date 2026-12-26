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
    /// file name alone tried. A `.sym` name also finds a `.lsym` file and the
    /// other way round. A name that climbs out of its folder with `..` is
    /// refused.
    #[must_use]
    pub fn find(&self, reference: &str) -> Option<PathBuf> {
        self.find_unless_builtin(reference, |_| false)
    }

    /// [`Self::find`] for a symbol or sheet that may be a built-in part. When `is_builtin` says
    /// the built-in library has `reference` by its path, a file is only found by that path too:
    /// `devices/digital/not.sym` is not some PDK's `tests/not.sym`. A library folder that is
    /// itself the reference's folder (`.../devices` for `devices/res.sym`) holds it by path.
    #[must_use]
    pub fn find_unless_builtin(
        &self,
        reference: &str,
        is_builtin: impl Fn(&str) -> bool,
    ) -> Option<PathBuf> {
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
        if let Some(found) = first_file(clean) {
            return Some(found);
        }
        if !is_builtin(clean) {
            return first_file(base);
        }
        let folder = Path::new(clean).parent()?;
        let mut names = vec![base.to_owned()];
        names.extend(extension_variants(base));
        dirs.iter()
            .filter(|dir| dir.ends_with(folder))
            .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
            .find(|candidate| candidate.is_file())
    }
}

/// The other spellings of a symbol name: `.sym`, `.lsym` and the older `.fsym` stand for
/// each other, and a name without any of them may mean all.
fn extension_variants(path: &str) -> Vec<String> {
    const ENDINGS: [&str; 3] = [".sym", ".lsym", ".fsym"];
    let own = ENDINGS.iter().find(|e| path.ends_with(*e));
    let stem = own.and_then(|e| path.strip_suffix(e)).unwrap_or(path);
    ENDINGS
        .iter()
        .filter(|e| Some(*e) != own)
        .map(|e| format!("{stem}{e}"))
        .collect()
}
