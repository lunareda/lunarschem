// SPDX-License-Identifier: GPL-3.0-or-later
//! Tabs of files that are not schematics: layouts, waveform files, and Verilog and VHDL sources
//! (ADR 0038 and 0042).
//!
//! They stand after the document tabs. No document hides behind one, so what works on the active
//! schematic (saving, agents, recovery) never meets a file tab. A layout tab holds the loaded
//! layout, and [`crate::layout_checks::open_layouts`] decides which schematic works on it. A
//! waveform tab holds a session of its own for its results, lent to the viewer while it is drawn. A
//! source tab shows a file of the Digital panel ([`crate::digital::sources`]).

use std::mem;

use lunarschem_engine::{LoadedLayout, Session};

use crate::app::pinned::Loan;
use crate::app::tabs::{PlatformRequest, file_name_from_path};
use crate::app::types::WaveformViewMode;
use crate::app::{AppView, LunarSchemUi};
use crate::components::panel::{InstanceTitle, PanelId, PanelLayout};
use crate::digital::state::DigitalFile;
use crate::layout_checks::open_layouts::LayoutOwner;
use crate::sim::panel::SimUiState;
use crate::style::icons::IconId;
use crate::waveform::state::WaveformUiState;

/// Most file tabs the user can open at once.
pub const MAX_FILE_TABS: usize = 32;

/// A layout, a waveform file or a source open in a tab of its own.
pub struct FileTab {
    pub(crate) id: u64,
    pub(crate) name: String,
    /// Where it is; `None` for a file handed over as data, as in the browser.
    pub(crate) path: Option<String>,
    pub(crate) kind: FileTabKind,
}

pub(crate) enum FileTabKind {
    Layout {
        layout: Box<LoadedLayout>,
        /// The document whose schematic goes with it: shown again when the tab is left, and what
        /// LVS compares it with.
        partner: Option<u64>,
    },
    Waveforms(Box<WaveFile>),
    /// The Verilog or VHDL file of this id in [`crate::digital::state::DigitalUiState::files`].
    Source(u64),
}

/// What the viewer of a waveform file works on.
#[derive(Default)]
pub(crate) struct WaveFile {
    pub(crate) session: Session,
    pub(crate) sim_ui: SimUiState,
    pub(crate) waveform_ui: WaveformUiState,
}

impl FileTab {
    /// The file it was opened from or saved to, when the host knows it.
    #[must_use]
    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// The file's name, as the tab shows it.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The panel that draws the file.
    #[must_use]
    pub const fn panel(&self) -> PanelId {
        match self.kind {
            FileTabKind::Layout { .. } => PanelId::Layout,
            FileTabKind::Waveforms(_) => PanelId::Waveforms,
            FileTabKind::Source(_) => PanelId::Digital,
        }
    }

    pub(crate) const fn icon(&self) -> IconId {
        match self.kind {
            FileTabKind::Layout { .. } => IconId::LunarLayout,
            FileTabKind::Waveforms(_) => IconId::Waveform,
            FileTabKind::Source(_) => IconId::FileText,
        }
    }

    pub(crate) fn tooltip(&self) -> String {
        self.path.clone().unwrap_or_else(|| self.name.clone())
    }

    pub(crate) fn layout(&self) -> Option<&LoadedLayout> {
        match &self.kind {
            FileTabKind::Layout { layout, .. } => Some(layout),
            FileTabKind::Waveforms(_) | FileTabKind::Source(_) => None,
        }
    }

    /// The file of the Digital panel it shows.
    pub(crate) const fn source(&self) -> Option<u64> {
        match self.kind {
            FileTabKind::Source(file) => Some(file),
            FileTabKind::Layout { .. } | FileTabKind::Waveforms(_) => None,
        }
    }

    const fn is_waveforms(&self) -> bool {
        matches!(self.kind, FileTabKind::Waveforms(_))
    }

    pub(crate) fn wave_mut(&mut self) -> Option<&mut WaveFile> {
        match &mut self.kind {
            FileTabKind::Waveforms(wave) => Some(wave),
            FileTabKind::Layout { .. } | FileTabKind::Source(_) => None,
        }
    }
}

impl LunarSchemUi {
    /// The open layouts, waveform files and sources, in tab order.
    #[must_use]
    pub fn file_tabs(&self) -> &[FileTab] {
        &self.file_tabs
    }

    /// The file shown instead of the document, if any.
    #[must_use]
    pub fn active_file_tab(&self) -> Option<&FileTab> {
        self.file_tab(self.panels.front_file()?)
    }

    /// Whether `tab` has changes that are in no file.
    #[must_use]
    pub fn file_tab_modified(&self, tab: &FileTab) -> bool {
        match tab.source() {
            Some(file) => self
                .digital
                .file_by_id(file)
                .is_some_and(DigitalFile::is_dirty),
            None => tab.layout().is_some_and(LoadedLayout::is_modified),
        }
    }

    /// Where the file of `tab` is. In a browser a source has only its path in the workspace.
    fn file_tab_path(&self, tab: &FileTab) -> Option<String> {
        tab.path.clone().or_else(|| {
            let root = self.workspace_ui.root.as_deref()?;
            let path = &self.digital.file_by_id(tab.source()?)?.path;
            let listed = self.workspace_ui.files.contains(path);
            listed.then(|| format!("{}/{path}", root.trim_end_matches(['/', '\\'])))
        })
    }

    /// The path of what is in use: the file in front or beside, else the document.
    #[must_use]
    pub fn front_path(&self) -> Option<String> {
        match self.file_in_use().and_then(|id| self.file_tab(id)) {
            Some(tab) => self.file_tab_path(tab),
            None => self.source_path.clone(),
        }
    }

    /// Ask the host to show the file at `path` in the system's file manager.
    pub(crate) fn reveal_file(&mut self, path: Option<String>) {
        if let Some(path) = path {
            self.platform_requests
                .push(PlatformRequest::RevealInFileManager { path });
        }
    }

    /// The paths of the open files and documents that have unsaved changes.
    pub(crate) fn unsaved_paths(&self) -> impl Iterator<Item = String> {
        let documents = self.tab_summaries().into_iter().filter(|tab| tab.dirty);
        let files = self.file_tabs.iter();
        let files = files.filter(|tab| self.file_tab_modified(tab));
        documents
            .filter_map(|tab| tab.source_path)
            .chain(files.filter_map(|tab| self.file_tab_path(tab)))
    }

    /// The name of `tab` as it is shown, marked while there are unsaved changes.
    pub(crate) fn file_tab_label(&self, tab: &FileTab) -> String {
        let mark = if self.file_tab_modified(tab) { "*" } else { "" };
        format!("{}{mark}", tab.name)
    }

    pub(crate) fn file_tab_title(&self, tab: &FileTab) -> InstanceTitle {
        InstanceTitle {
            text: self.file_tab_label(tab),
            tooltip: tab.tooltip(),
            copy: false,
        }
    }

    /// The canvas is hidden behind a panel's or a file's tab.
    pub(crate) fn document_covered(&self) -> bool {
        self.active_panel_tab().is_some() || self.active_file_tab().is_some()
    }

    pub(crate) fn file_tab(&self, id: u64) -> Option<&FileTab> {
        self.file_tabs.iter().find(|tab| tab.id == id)
    }

    pub(crate) fn file_tab_mut(&mut self, id: u64) -> Option<&mut FileTab> {
        self.file_tabs.iter_mut().find(|tab| tab.id == id)
    }

    /// The viewer state of the waveform file in front.
    pub(crate) fn front_wave_mut(&mut self) -> Option<&mut WaveFile> {
        let id = self.file_in_use()?;
        self.file_tab_mut(id)?.wave_mut()
    }

    /// Whether another file can be opened; says why not.
    pub(crate) fn room_for_file_tab(&mut self) -> bool {
        let room = self.file_tabs.len() < MAX_FILE_TABS;
        if !room {
            self.report_error(format!(
                "{MAX_FILE_TABS} file tabs are open. Close one to open another"
            ));
        }
        room
    }

    pub(crate) fn add_file_tab(
        &mut self,
        name: String,
        path: Option<String>,
        kind: FileTabKind,
    ) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id = self.next_tab_id.saturating_add(1);
        self.file_tabs.push(FileTab {
            id,
            name,
            path,
            kind,
        });
        id
    }

    /// Bring the tab of file `id` to the front. A layout brings its schematic along, which is
    /// then the document behind it.
    pub fn show_file_tab(&mut self, id: u64) {
        if self.file_tab(id).is_none() {
            return;
        }
        if self.beside() == Some(id) {
            self.use_beside(true);
            return;
        }
        self.use_beside(false);
        if let Some(index) = self
            .layout_partner(id)
            .filter(|&doc| !self.in_canvas_window(doc))
            .and_then(|doc| self.find_tab_index_by_id(doc))
        {
            let _ = self.switch_tab(index);
        }
        if let Some(file) = self.file_tab(id).and_then(FileTab::source)
            && let Some(index) = self.digital.files.iter().position(|f| f.id == file)
        {
            self.digital.active = index;
        }
        self.view = AppView::Workspace;
        self.change_panels(|panels| panels.select_file(id));
        self.settle_layouts();
    }

    /// Close the tab of file `id`. The file itself is untouched.
    pub fn close_file_tab(&mut self, id: u64) {
        let Some(index) = self.file_tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        if self.panels.front_file() == Some(id) {
            self.change_panels(PanelLayout::show_documents);
        }
        let tab = self.file_tabs.remove(index);
        self.drop_closed_beside();
        if tab.layout().is_some() {
            self.forget_layout(id);
        }
        if let Some(file) = tab.source() {
            self.source_tab_closed(id, file);
        }
        self.toasts.clear_scope(id);
    }

    pub(crate) fn close_all_file_tabs(&mut self) {
        while let Some(id) = self.file_tabs.last().map(FileTab::id) {
            self.close_file_tab(id);
        }
    }

    /// Ask the host for waveform files, each to be opened in a tab of its own.
    pub fn request_open_waveforms(&mut self) {
        self.platform_requests
            .push(PlatformRequest::OpenWaveformsDialog);
    }

    /// Open the waveform file `name` in a tab of its own, or in the tab it already has. `load`
    /// delivers the file to the tab id it is given, with [`Self::deliver_raw_stream_to`],
    /// [`Self::deliver_raw_import_to`] or [`Self::deliver_wave_path_to`]. A file that cannot be
    /// read leaves no tab.
    ///
    /// # Errors
    /// What `load` returned.
    pub fn open_waveform_file(
        &mut self,
        name: &str,
        path: Option<&str>,
        load: impl FnOnce(&mut Self, u64) -> Result<(), String>,
    ) -> Result<(), String> {
        let open = self
            .file_tabs
            .iter()
            .find(|tab| tab.is_waveforms() && tab.path.as_deref() == path && tab.name == name);
        let open = open.map(FileTab::id);
        let is_new = open.is_none();
        let id = match open {
            Some(id) => id,
            None => {
                if !self.room_for_file_tab() {
                    return Ok(());
                }
                let mut wave = Box::<WaveFile>::default();
                wave.session.document_name = Some(name.to_owned());
                let kind = FileTabKind::Waveforms(wave);
                self.add_file_tab(name.to_owned(), path.map(str::to_owned), kind)
            }
        };
        let done = load(self, id);
        let empty = self
            .file_tab_mut(id)
            .and_then(FileTab::wave_mut)
            .is_some_and(|wave| wave.session.sim_dataset().is_none());
        if empty {
            self.close_file_tab(id);
        } else if done.is_ok() {
            if is_new && let Some(wave) = self.file_tab_mut(id).and_then(FileTab::wave_mut) {
                wave.waveform_ui
                    .apply_sidebar_default(WaveformViewMode::FullPage);
            }
            self.show_file_tab(id);
        }
        done
    }

    /// Open waveform file bytes (`.raw`, `.vcd` or `.fst`), which a browser has no path for, in a
    /// tab of their own. A file of the same name is replaced.
    pub fn open_waveform_bytes(&mut self, name: &str, bytes: &[u8]) {
        let name = file_name_from_path(name);
        let _ = self.open_waveform_file(name, None, |ui, id| {
            ui.deliver_raw_import_to(id, name, bytes, false, None);
            Ok(())
        });
    }

    /// Run `draw` with the waveform file `id` in the live fields, the way a pinned panel borrows
    /// them ([`super::pinned`]).
    pub(crate) fn with_wave_file<R>(
        &mut self,
        id: u64,
        draw: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        self.file_tab_mut(id)?.wave_mut()?;
        let home = self.active_tab_id;
        let source = self.source_path.take();
        self.source_path = self.file_tab(id).map(FileTab::tooltip);
        self.active_tab_id = id;
        self.swap_wave_file(id);
        self.loan = Some(Loan::of_document(home));
        let out = draw(self);
        self.loan = None;
        self.swap_wave_file(id);
        self.active_tab_id = home;
        self.source_path = source;
        Some(out)
    }

    fn swap_wave_file(&mut self, id: u64) {
        let Self {
            file_tabs,
            session,
            sim_ui,
            waveform_ui,
            ..
        } = self;
        if let Some(wave) = file_tabs
            .iter_mut()
            .find(|tab| tab.id == id)
            .and_then(FileTab::wave_mut)
        {
            mem::swap(session, &mut wave.session);
            mem::swap(sim_ui, &mut wave.sim_ui);
            mem::swap(waveform_ui, &mut wave.waveform_ui);
        }
    }

    /// The layout tab that `owner` stands for.
    pub(crate) fn layout_tab(&self, owner: LayoutOwner) -> Option<&FileTab> {
        match owner {
            LayoutOwner::File(id) => self.file_tab(id),
            LayoutOwner::Document(_) => None,
        }
    }
}
