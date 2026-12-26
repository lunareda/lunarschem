// SPDX-License-Identifier: GPL-3.0-or-later
//! Cells of PDK libraries and other files for the Cell tool of the layout editor.
//!
//! LunarLayout's view asks for what it needs ([`CellAsk`]). The host reads it away from the window, on the
//! desktop with [`CellRead::answer`] and in the browser through the Local Bridge, and hands the answer to
//! [`LunarSchemUi::deliver_cells`]. All open documents share one [`CellLibraries`], so the command that
//! places the cell finds there what was read.

use std::sync::Arc;

use lunarlayout::CellFiles;
use lunarlayout_egui::{CellAnswer, CellAsk};
use lunarlayout_verify::CellLibraries;
use lunarschem_engine::{remote_cells_request, take_remote_cell, take_remote_libraries};

use crate::app::LunarSchemUi;
use crate::app::tabs::PlatformRequest;
use crate::layout_checks::open_layouts::LayoutOwner;

/// What a web page tells a user who looks for library cells there without the Local Bridge.
pub const CELLS_NEED_BRIDGE: &str = "The PDK is on your computer, where a web page cannot read it. \
     Run `lunarschem-cli sim-bridge` there and choose Local Bridge in Preferences > Simulation, or pick \
     a GDSII file of the library with From file...";

/// The cells of other files, and the PDK they are taken from.
#[derive(Debug, Clone, Default)]
pub(crate) struct LayoutCells {
    pub(crate) files: Arc<CellLibraries>,
    /// The folder of the PDKs, the PDK, and the folder of the project's finished layouts, as last set.
    chosen: (Option<String>, Option<String>, Option<String>),
}

impl LayoutCells {
    pub(crate) fn new(files: CellLibraries) -> Self {
        Self {
            files: Arc::new(files),
            chosen: (None, None, None),
        }
    }
}

/// Something to read for the Cell tool, for the host.
#[derive(Debug, Clone)]
pub struct CellRead {
    ask: CellAsk,
    files: Arc<CellLibraries>,
    chosen: Option<String>,
}

impl PartialEq for CellRead {
    fn eq(&self, other: &Self) -> bool {
        self.ask == other.ask && Arc::ptr_eq(&self.files, &other.files)
    }
}

impl Eq for CellRead {}

impl CellRead {
    /// Read it on this computer. A big library takes a moment, so a host does this on a thread.
    #[must_use]
    pub fn answer(self) -> Option<CellAnswer> {
        self.ask.answer(self.files.as_ref())
    }

    /// In the browser: the answer when it is here already, or else the message for the bridge.
    ///
    /// # Errors
    /// The message for the bridge.
    pub fn answer_or_ask(&self) -> Result<Option<CellAnswer>, String> {
        let files = self.files.as_ref();
        let chosen = self.chosen.as_deref();
        let request = match &self.ask {
            CellAsk::Libraries { pdk } if files.libraries(pdk).is_err() => {
                remote_cells_request(pdk, chosen, None)
            }
            CellAsk::Cell {
                pdk: Some(pdk),
                from,
                cell,
            } if files.cell(Some(pdk), from, cell).is_err() && files.file(None, from).is_err() => {
                remote_cells_request(pdk, chosen, Some((from, cell)))
            }
            _ => return Ok(self.clone().answer()),
        };
        Err(request)
    }

    /// What the bridge answered, or why it did not.
    #[must_use]
    pub fn answered(self, answer: Result<&str, String>) -> Option<CellAnswer> {
        let files = self.files.as_ref();
        let taken = answer.and_then(|answer| match &self.ask {
            CellAsk::Libraries { pdk } => take_remote_libraries(files, pdk, answer),
            CellAsk::Cell { from, cell, .. } => take_remote_cell(files, from, cell, answer),
            CellAsk::PickFile | CellAsk::File { .. } => Ok(()),
        });
        match taken {
            Ok(()) => self.answer(),
            Err(why) => self.ask.refuse(&why),
        }
    }
}

impl LunarSchemUi {
    /// Follow the PDK of the Layout Checks panel, or else that of the project.
    pub(crate) fn follow_cell_pdk(&mut self) {
        let given = |text: &str| Some(text.trim().to_owned()).filter(|t| !t.is_empty());
        let project = || self.session.project_pdk().and_then(given);
        let now = (
            given(&self.layout_checks.pdk_root),
            given(&self.layout_checks.pdk).or_else(project),
            self.session.finished_layouts_folder(),
        );
        if self.layout_cells.chosen == now {
            return;
        }
        let (root, pdk) = (now.0.as_deref(), now.1.as_deref());
        self.layout_cells.files.choose(root, pdk);
        self.layout_cells.files.choose_own(now.2.clone());
        self.layout_cells.chosen = now;
        self.every_layout_view(lunarlayout_egui::LayoutViewState::forget_libraries);
    }

    /// Pass on what the view of the current layout asks for.
    pub(crate) fn ask_for_cells(&mut self, asks: Vec<CellAsk>) {
        let LayoutOwner::File(tab_id) = self.open_layouts.owner else {
            return;
        };
        for ask in asks {
            self.platform_requests.push(match ask {
                CellAsk::PickFile => PlatformRequest::OpenCellFileDialog { tab_id },
                ask => PlatformRequest::ReadCells {
                    tab_id,
                    read: CellRead {
                        ask,
                        files: Arc::clone(&self.layout_cells.files),
                        chosen: self.layout_cells.chosen.1.clone(),
                    },
                },
            });
        }
    }

    /// The answer to [`PlatformRequest::ReadCells`], for the layout that asked, if it is still open.
    pub fn deliver_cells(&mut self, tab_id: u64, answer: CellAnswer) {
        if self.file_tab(tab_id).is_some() {
            self.with_layout_checks_of(LayoutOwner::File(tab_id), |state| {
                state.view.answer_cells(answer);
            });
        }
    }

    /// The file picked for [`PlatformRequest::OpenCellFileDialog`] (desktop).
    pub fn pick_cell_file(&mut self, tab_id: u64, path: &str) {
        if self.file_tab(tab_id).is_some() {
            self.with_layout_checks_of(LayoutOwner::File(tab_id), |state| {
                state.view.pick_cell_file(path);
            });
        }
    }

    /// The same in the browser, where a file comes with its contents and without a path.
    pub fn pick_cell_file_bytes(&mut self, tab_id: u64, name: &str, bytes: Vec<u8>) {
        match self.layout_cells.files.give_file(name, bytes) {
            Ok(_) => self.pick_cell_file(tab_id, name),
            Err(e) => self.report_error(format!("Could not read {name}: {e}")),
        }
    }
}
