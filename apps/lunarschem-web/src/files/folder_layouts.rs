// SPDX-License-Identifier: GPL-3.0-or-later
//! Which files of the opened folders a Magic or DEF layout needs. There is no installed PDK in a
//! browser, so its cells are looked for in every folder of the workspace.

use std::collections::HashMap;

/// A file of an opened folder: the folder's name, and the path in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderFile {
    pub folder: String,
    pub rel_path: String,
}

impl FolderFile {
    #[must_use]
    pub fn new(folder: impl Into<String>, rel_path: impl Into<String>) -> Self {
        Self {
            folder: folder.into(),
            rel_path: rel_path.into(),
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        self.rel_path.rsplit('/').next().unwrap_or(&self.rel_path)
    }

    /// `chip/layout` for `layout/top.mag` in the folder `chip`.
    fn dir(&self) -> String {
        match self.rel_path.rsplit_once('/') {
            Some((dir, _)) => format!("{}/{dir}", self.folder),
            None => self.folder.clone(),
        }
    }
}

/// The LEF files for the DEF file `def`: those beside it under their own names, then all others,
/// numbered, since two folders may use the same name.
#[must_use]
pub fn lefs_for(def: &FolderFile, all: &[FolderFile]) -> Vec<(String, FolderFile)> {
    let is_lef = |file: &&FolderFile| {
        let name = file.name().to_ascii_lowercase();
        name.ends_with(".lef") || name.ends_with(".tlef")
    };
    let dir = def.dir();
    let (beside, others): (Vec<_>, Vec<_>) =
        all.iter().filter(is_lef).partition(|f| f.dir() == dir);
    let beside = beside.into_iter().map(|f| (f.name().to_owned(), f.clone()));
    let others = others.into_iter().enumerate();
    beside
        .chain(others.map(|(n, f)| (format!("{n}-{}", f.name()), f.clone())))
        .collect()
}

/// The Magic files of the opened folders, by cell.
pub struct MagicCells<'a> {
    by_cell: HashMap<&'a str, Vec<&'a FolderFile>>,
    top_dir: String,
    top_folder: &'a str,
}

impl<'a> MagicCells<'a> {
    #[must_use]
    pub fn new(top: &'a FolderFile, all: &'a [FolderFile]) -> Self {
        let mut by_cell: HashMap<&str, Vec<&FolderFile>> = HashMap::new();
        for file in all {
            if let Some(cell) = file.name().strip_suffix(".mag") {
                by_cell.entry(cell).or_default().push(file);
            }
        }
        Self {
            by_cell,
            top_dir: top.dir(),
            top_folder: &top.folder,
        }
    }

    /// The file of `cell`; `hint` is the folder that the layout placing it names. Such a folder is
    /// often one of another computer or of the PDK, so its last two parts are enough.
    #[must_use]
    pub fn find(&self, cell: &str, hint: Option<&str>) -> Option<&'a FolderFile> {
        let hint = hint.map(|h| {
            let parts: Vec<&str> = h.split('/').filter(|p| !p.is_empty()).collect();
            parts
                .get(parts.len().saturating_sub(2)..)
                .unwrap_or_default()
                .join("/")
        });
        let rank = |file: &&&FolderFile| {
            let dir = file.dir();
            if hint
                .as_ref()
                .is_some_and(|h| !h.is_empty() && dir.ends_with(h.as_str()))
            {
                0
            } else if dir == self.top_dir {
                1
            } else if dir.ends_with("maglef") {
                // Only the outside of a cell.
                4
            } else if file.folder == self.top_folder {
                2
            } else {
                3
            }
        };
        self.by_cell.get(cell)?.iter().min_by_key(rank).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_finds_its_cells_in_the_opened_folders() {
        let all = [
            FolderFile::new("chip", "layout/top.mag"),
            FolderFile::new("chip", "layout/top.lef"),
            FolderFile::new("chip", "old/amp.mag"),
            FolderFile::new("chip", "layout/amp.mag"),
            FolderFile::new("sky130_fd_sc_hd", "maglef/inv_1.mag"),
            FolderFile::new("sky130_fd_sc_hd", "mag/inv_1.mag"),
            FolderFile::new("sky130_fd_sc_hd", "lef/cells.lef"),
        ];
        let cells = MagicCells::new(&all[0], &all);
        assert_eq!(cells.find("amp", None), Some(&all[3]));
        assert_eq!(cells.find("inv_1", None), Some(&all[5]));
        let named = Some("$PDKPATH/libs.ref/sky130_fd_sc_hd/maglef");
        assert_eq!(cells.find("inv_1", named), Some(&all[4]));
        assert_eq!(cells.find("missing", None), None);

        let def = FolderFile::new("chip", "layout/top.def");
        let names: Vec<String> = lefs_for(&def, &all).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["top.lef", "0-cells.lef"]);
    }
}
