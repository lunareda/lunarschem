// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding the layouts of the cells of a testbench.

use super::*;

/// `file` of `folder`, when it holds a layout of `cell`.
fn is_layout_of(file: &str, cell: &str) -> Option<usize> {
    let (stem, extension) = file.rsplit_once('.')?;
    let extension = extension.to_ascii_lowercase();
    let rank = EXTENSIONS.iter().position(|e| *e == extension)?;
    stem.eq_ignore_ascii_case(cell).then_some(rank)
}

/// `folder/name`, whichever way the folder is written.
fn inside(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches(['/', '\\']))
}

fn parent(path: &str) -> Option<&str> {
    let end = path.trim_end_matches(['/', '\\']).rfind(['/', '\\'])?;
    path.get(..end).filter(|folder| !folder.is_empty())
}

impl Session {
    /// Where the layout of `cell` may be, the nearest folder first.
    pub(super) fn layout_folders(&self, cell: &str, working_dir: Option<&str>) -> Vec<String> {
        let stem = |name: &str| ferroschem_netlist::symbol_cell_name(name).to_owned();
        let sheets = self.sheet_sources.iter();
        let sheet = sheets
            .filter(|(name, _)| stem(name).eq_ignore_ascii_case(cell))
            .find_map(|(_, path)| parent(path));
        let mut roots = self.workspace_folders();
        roots.extend(self.project_folder());
        if let Some(sheet) = sheet {
            // The workspace that the cell is in comes before the others.
            let sheet = sheet.replace('\\', "/");
            roots.sort_by_key(|root| !sheet.starts_with(&inside(root, "")));
        }
        let mut folders: Vec<String> = Vec::new();
        for root in &roots {
            let layouts = inside(root, "layout");
            folders.push(inside(&layouts, cell));
            folders.insert(folders.len() - 1, layouts);
        }
        for near in sheet.into_iter().chain(working_dir) {
            folders.push(near.to_owned());
            folders.push(inside(near, "layout"));
            folders.extend(parent(near).map(|above| inside(above, "layout")));
        }
        let mut seen = BTreeSet::new();
        folders.retain(|folder| seen.insert(folder.clone()));
        folders
    }

    /// The layout files of `cell`, the one to take first.
    pub(super) fn layout_files(
        &self,
        host: &dyn ToolHost,
        cell: &str,
        working_dir: Option<&str>,
    ) -> Vec<String> {
        let mut files: Vec<String> = Vec::new();
        for folder in self.layout_folders(cell, working_dir) {
            let names = host.list_dir(&folder);
            let mut here: Vec<(usize, &String)> = names
                .iter()
                .filter_map(|name| Some((is_layout_of(name, cell)?, name)))
                .collect();
            here.sort();
            for (_, name) in here {
                let path = inside(&folder, name);
                let path = host.resolve(&path).unwrap_or(path).replace('\\', "/");
                if !files.contains(&path) {
                    files.push(path);
                }
            }
        }
        files
    }

    /// The layout of `cell`: an open one, then a file, then an open one that has the cell inside.
    pub(super) fn layout_of(
        &self,
        cell: &str,
        asked: Option<&str>,
        working_dir: Option<&str>,
    ) -> Result<Option<LayoutCell>, EngineError> {
        let found = |l: &LoadedLayout, others: Vec<String>| LayoutCell {
            cell: cell.to_owned(),
            layout: l.path.clone().unwrap_or_else(|| l.layout().name.clone()),
            open: true,
            unsaved: l.is_modified(),
            others,
            within: Vec::new(),
            state: self.state_of(l),
        };
        let of_file = |path: &str, others: Vec<String>| LayoutCell {
            cell: cell.to_owned(),
            layout: path.to_owned(),
            open: false,
            unsaved: false,
            others,
            within: Vec::new(),
            state: LayoutState::File {
                path: path.to_owned(),
                stamp: self.tool_host.as_ref().and_then(|host| host.stamp(path)),
            },
        };
        let has_cell = |l: &&LoadedLayout| {
            let cells = &l.layout().cells;
            cells.iter().any(|c| c.name.eq_ignore_ascii_case(cell))
        };
        if let Some(asked) = asked {
            let open = self.open_layouts().find(|l| {
                l.path.as_deref() == Some(asked) || (l.path.is_none() && l.layout().name == asked)
            });
            if let Some(l) = open {
                return Ok(Some(found(l, Vec::new())));
            }
            let host = self.require_tool_host()?;
            let source = LayoutSource::find(host.as_ref(), asked)?;
            return Ok(Some(of_file(&source.path, Vec::new())));
        }
        let mut files = match &self.tool_host {
            Some(host) => self.layout_files(host.as_ref(), cell, working_dir),
            None => Vec::new(),
        };
        let own = self
            .open_layouts()
            .filter(has_cell)
            .find(|l| l.top.eq_ignore_ascii_case(cell));
        if let Some(l) = own {
            files.retain(|file| l.path.as_deref() != Some(file));
            return Ok(Some(found(l, files)));
        }
        if files.is_empty() {
            return Ok(self
                .open_layouts()
                .find(has_cell)
                .map(|l| found(l, Vec::new())));
        }
        let first = files.remove(0);
        Ok(Some(of_file(&first, files)))
    }

    /// The cells of `deck` that have a layout, those that hold others first.
    pub(crate) fn layout_cells(
        &self,
        deck: &str,
        asked: &BTreeMap<String, String>,
        working_dir: Option<&str>,
    ) -> Result<Vec<LayoutCell>, EngineError> {
        let placed = placed_subckts(deck);
        let used = reached(&placed, "", &BTreeSet::new());
        let names = subckt_names(deck);
        if let Some(unknown) = asked
            .keys()
            .find(|cell| !names.iter().any(|name| name.eq_ignore_ascii_case(cell)))
        {
            return Err(invalid(no_testbench(unknown)));
        }
        let mut cells = Vec::new();
        for name in names {
            if used.contains(&name.to_ascii_lowercase()) {
                let asked = of_cell(asked, &name).map(String::as_str);
                cells.extend(self.layout_of(&name, asked, working_dir)?);
            }
        }
        let listed: Vec<String> = cells.iter().map(|c| c.cell.to_ascii_lowercase()).collect();
        for cell in &mut cells {
            let own = cell.cell.to_ascii_lowercase();
            cell.within = listed
                .iter()
                .filter(|other| **other != own)
                .filter(|other| {
                    // Without what is inside `other`, nothing places the cell any more.
                    !reached(&placed, "", &BTreeSet::from([(*other).clone()])).contains(&own)
                })
                .cloned()
                .collect();
        }
        cells.sort_by_key(|cell| cell.within.len());
        Ok(cells)
    }
}
