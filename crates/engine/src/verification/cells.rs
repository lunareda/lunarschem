// SPDX-License-Identifier: GPL-3.0-or-later
//! Cells of PDK libraries and other files for the layout editor (`layout.library.find`, and
//! `layout.instance.add` with `from`).
//!
//! LunarLayout reads them ([`CellLibraries`]); here is which PDK they come from, and the messages with which
//! the browser app gets them from the Local Bridge. The browser asks by name for a library of an installed
//! PDK and a cell in it. Folders stay with the bridge, in what it takes and in what it answers.

use std::sync::Arc;

use lunarlayout::tech::builtin::by_name;
use lunarlayout::{CellFile, CellFiles, Libraries, ListedCell, WriteOptions, gzip, write_gds};
use lunarlayout_verify::{CellLibraries, ToolHost};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Session, base64};

/// Where a session gets cells from.
#[derive(Debug, Default)]
pub(crate) struct CellSource {
    /// Shared by an app between its sessions, with what was read already.
    lent: Option<Arc<CellLibraries>>,
    /// Else over the session's own tool host.
    own: Option<(Arc<dyn ToolHost>, Arc<CellLibraries>)>,
}

impl Session {
    /// Take cells from `files` from now on, which the app keeps to the PDK it works with.
    pub fn set_cell_files(&mut self, files: Option<Arc<CellLibraries>>) {
        self.cell_source.lent = files;
    }

    /// The PDK of the project, when it names one.
    #[must_use]
    pub fn project_pdk(&self) -> Option<&str> {
        self.script_runtime.config.pdk.name.as_deref()
    }

    pub(super) fn cell_files(&mut self) -> Option<Arc<dyn CellFiles>> {
        let own = self.finished_layouts_folder();
        if let Some(files) = &self.cell_source.lent {
            files.choose_own(own);
            return Some(files.clone());
        }
        let host = self.tool_host.as_ref()?;
        let last = self.cell_source.own.take();
        let last = last.filter(|(of, _)| Arc::ptr_eq(of, host));
        let (host, files) = last.unwrap_or_else(|| {
            let files = CellLibraries::new(Arc::clone(host));
            (Arc::clone(host), Arc::new(files))
        });
        files.choose(None, self.project_pdk());
        files.choose_own(own);
        self.cell_source.own = Some((host, Arc::clone(&files)));
        Some(files)
    }
}

/// What the browser asks the bridge for: the libraries of `pdk`, or a `cell` of the library `from`.
#[derive(Serialize, Deserialize)]
struct Asked {
    /// The PDK of the layout.
    pdk: String,
    /// The one the user has chosen, when several of its family are installed.
    #[serde(default)]
    chosen: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    cell: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SentLibraries {
    pdk: String,
    files: Vec<SentFile>,
    problems: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct SentFile {
    from: String,
    pdk: Option<String>,
    /// The cells that no other cell of the file uses, then the others.
    tops: Vec<String>,
    parts: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct SentCell {
    /// The cell with those it uses, as a packed GDSII file.
    gds_base64: String,
    renamed: Vec<(String, String)>,
}

/// The message that asks a bridge for the libraries of `pdk`, or with `cell` for one cell of a library.
#[must_use]
pub fn remote_cells_request(pdk: &str, chosen: Option<&str>, cell: Option<(&str, &str)>) -> String {
    let asked = Asked {
        pdk: pdk.to_owned(),
        chosen: chosen.map(str::to_owned),
        from: cell.map(|(from, _)| from.to_owned()),
        cell: cell.map(|(_, cell)| cell.to_owned()),
    };
    serde_json::to_string(&asked).unwrap_or_default()
}

/// On the bridge: answer the message in `body` from the PDKs in the folder `root`.
///
/// # Errors
/// Why there is no answer, in words for the user of the browser and without a folder of this computer.
pub fn answer_remote_cells(
    files: &CellLibraries,
    host: &dyn ToolHost,
    root: Option<&str>,
    body: &[u8],
) -> Result<Value, String> {
    let without_folder = |text: String| {
        let real = root.and_then(|root| host.resolve(root));
        let known = [real.as_deref(), root];
        let known = known.into_iter().flatten().filter(|f| f.len() > 1);
        known.fold(text, |text, folder| text.replace(folder, "PDK folder"))
    };
    let plain = |e: lunarlayout::LayoutError| without_folder(e.to_string());
    let asked: Asked =
        serde_json::from_slice(body).map_err(|e| format!("the request cannot be read: {e}"))?;
    files.choose(root, asked.chosen.as_deref());
    let all = files.libraries(&asked.pdk).map_err(plain)?;
    let answer = match (&asked.from, &asked.cell) {
        (Some(from), Some(cell)) => {
            // Only what is in the list: a path would be one too for `CellLibraries`.
            if !all.files.iter().any(|f| f.from == *from) {
                return Err(format!("the PDK {} has no library `{from}`", all.pdk));
            }
            let tree = files.cell(Some(&asked.pdk), from, cell).map_err(plain)?;
            let gds = write_gds(&tree.layout, &WriteOptions::default()).map_err(plain)?;
            serde_json::to_value(&SentCell {
                gds_base64: base64::encode(&gzip(&gds)),
                renamed: tree.renamed.clone(),
            })
        }
        _ => serde_json::to_value(&SentLibraries {
            pdk: all.pdk.clone(),
            files: all.files.iter().map(|f| SentFile::of(f)).collect(),
            problems: all.problems.iter().cloned().map(without_folder).collect(),
        }),
    };
    answer.map_err(|e| e.to_string())
}

impl SentFile {
    fn of(file: &CellFile) -> Self {
        let names = |top: bool| {
            let cells = file.cells.iter().filter(move |c| c.top == top);
            cells.map(|c| c.name.clone()).collect()
        };
        Self {
            from: file.from.clone(),
            pdk: file.pdk.map(|p| p.name.to_owned()),
            tops: names(true),
            parts: names(false),
        }
    }

    fn listed(self) -> CellFile {
        let cell = |top| move |name| ListedCell { name, top };
        let tops = self.tops.into_iter().map(cell(true));
        CellFile {
            from: self.from,
            cells: tops
                .chain(self.parts.into_iter().map(cell(false)))
                .collect(),
            pdk: self.pdk.as_deref().and_then(by_name),
        }
    }
}

fn read<'a, T: Deserialize<'a>>(answer: &'a str) -> Result<T, String> {
    serde_json::from_str(answer).map_err(|e| format!("invalid sim-bridge answer: {e}"))
}

/// In the browser: keep the libraries of `pdk` that the bridge answered with.
///
/// # Errors
/// When the answer cannot be read.
pub fn take_remote_libraries(files: &CellLibraries, pdk: &str, answer: &str) -> Result<(), String> {
    let sent: SentLibraries = read(answer)?;
    let libraries = Libraries {
        pdk: sent.pdk,
        files: sent
            .files
            .into_iter()
            .map(|f| Arc::new(f.listed()))
            .collect(),
        problems: sent.problems,
    };
    files.give_libraries(pdk, Ok(Arc::new(libraries)));
    Ok(())
}

/// In the browser: keep the cell that the bridge answered with.
///
/// # Errors
/// When the answer cannot be read, or does not have the cell.
pub fn take_remote_cell(
    files: &CellLibraries,
    from: &str,
    cell: &str,
    answer: &str,
) -> Result<(), String> {
    let sent: SentCell = read(answer)?;
    let gds =
        base64::decode(&sent.gds_base64).map_err(|e| format!("invalid sim-bridge answer: {e}"))?;
    files
        .give_cell(from, cell, gds, sent.renamed)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
