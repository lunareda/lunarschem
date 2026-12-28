// SPDX-License-Identifier: GPL-3.0-or-later
//! Which open layout the checks work on (ADR 0038).
//!
//! Each open layout has a tab, and its results, cell and view stay with it. One is current: the
//! layout tab in front, or else the layout of the document shown. That is the one opened or
//! chosen for the document, or an open layout with the schematic's name (`inv.gds` for
//! `inv.lsch`). The document's session is handed the current layout, so commands, the panel and
//! an agent all work on what is on screen, and a check never runs on another schematic's layout.

use std::collections::BTreeMap;
use std::mem;

use lunarlayout_verify::PexReport;
use lunarschem_engine::LoadedLayout;
use serde_json::Value;

use crate::app::LunarSchemUi;
use crate::app::file_tabs::{FileTab, FileTabKind};
use crate::app::tabs::{TabSlot, TabSummary, file_name_from_path};
use crate::components::panel::{PanelId, PanelPlacement};
use crate::layout_checks::editing::PendingLayoutSave;
use crate::layout_checks::state::{
    CheckStatus, DrcResult, LayoutChecksState, LvsResult, PexResult,
};

/// Whose settings and results the Layout Checks panel holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum LayoutOwner {
    /// A document without a layout: at most a path typed for it.
    Document(u64),
    /// The layout in this file tab.
    File(u64),
}

/// The part of [`LayoutChecksState`] that belongs to one layout.
#[derive(Debug, Clone)]
pub(crate) struct LayoutFileChecks {
    layout_path: String,
    typed: bool,
    cell: String,
    status: CheckStatus,
    drc: Option<DrcResult>,
    lvs: Option<LvsResult>,
    pex: Option<PexResult>,
    pex_report: Option<PexReport>,
    log: String,
    focus: Option<([f64; 4], Option<usize>)>,
    view: lunarlayout_egui::LayoutViewState,
    editing: bool,
}

impl Default for LayoutFileChecks {
    fn default() -> Self {
        Self {
            layout_path: String::new(),
            typed: false,
            cell: String::new(),
            status: CheckStatus::Idle,
            drc: None,
            lvs: None,
            pex: None,
            pex_report: None,
            log: String::new(),
            focus: None,
            view: lunarlayout_egui::LayoutViewState::new(),
            editing: false,
        }
    }
}

impl LayoutChecksState {
    /// Trade the part that belongs to one layout. A run under way stays: there is only one, and
    /// its status line names what it checks.
    fn swap_file(&mut self, file: &mut LayoutFileChecks) {
        mem::swap(&mut self.layout_path, &mut file.layout_path);
        mem::swap(&mut self.typed, &mut file.typed);
        mem::swap(&mut self.cell, &mut file.cell);
        mem::swap(&mut self.drc, &mut file.drc);
        mem::swap(&mut self.lvs, &mut file.lvs);
        mem::swap(&mut self.pex, &mut file.pex);
        mem::swap(&mut self.pex_report, &mut file.pex_report);
        mem::swap(&mut self.log, &mut file.log);
        mem::swap(&mut self.focus, &mut file.focus);
        mem::swap(&mut self.view, &mut file.view);
        mem::swap(&mut self.editing, &mut file.editing);
        if self.is_running() {
            file.status = CheckStatus::Idle;
        } else {
            mem::swap(&mut self.status, &mut file.status);
        }
    }
}

/// Which layout goes with which document, and the results of those not shown.
#[derive(Debug)]
pub(crate) struct OpenLayouts {
    /// Whose part is in the live [`LayoutChecksState`].
    pub(crate) owner: LayoutOwner,
    parked: BTreeMap<LayoutOwner, LayoutFileChecks>,
    /// The layout chosen for a document.
    links: BTreeMap<u64, u64>,
    /// The document and owner the active session's layout was last set for.
    handed: Option<(u64, LayoutOwner)>,
    /// The layout the check under way started on.
    pub(crate) running: Option<LayoutOwner>,
    /// The document whose Layout Checks panel asked the host for a layout.
    asked_by: Option<u64>,
    /// Saves of layouts the host has not answered yet, by tab.
    pub(crate) saves: BTreeMap<u64, PendingLayoutSave>,
}

impl OpenLayouts {
    pub(crate) const fn new(document: u64) -> Self {
        Self {
            owner: LayoutOwner::Document(document),
            parked: BTreeMap::new(),
            links: BTreeMap::new(),
            handed: None,
            running: None,
            asked_by: None,
            saves: BTreeMap::new(),
        }
    }
}

/// `inv` of `/d/inv.gds.gz`.
fn stem(name: &str) -> &str {
    let name = file_name_from_path(name);
    let name = name.strip_suffix(".gz").unwrap_or(name);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// Whether both were read from the same file. A browser knows only its name.
fn same_file(a: &LoadedLayout, b: &LoadedLayout) -> bool {
    match (&a.path, &b.path) {
        (Some(a), Some(b)) => a == b,
        (None, None) => a.data.is_some() && b.data.is_some() && a.layout().name == b.layout().name,
        _ => false,
    }
}

/// The folder part of a path.
fn folder(path: &str) -> Option<&str> {
    path.rfind(['/', '\\']).and_then(|end| path.get(..end))
}

impl LunarSchemUi {
    /// Take in what commands did to the active session's layout, then make the layout of what is
    /// on screen the current one. Called every frame, and by whatever needs it to be so at once.
    pub(crate) fn settle_layouts(&mut self) {
        if self.loan.is_some() {
            return;
        }
        let doc = self.active_tab_id;
        if self.session.take_layout_change() {
            self.open_layouts.handed = None;
            match self.session.loaded_layout().cloned() {
                Some(layout) => {
                    let id = self.adopt_layout(layout);
                    self.link_layout(doc, id);
                    if self
                        .active_file_tab()
                        .is_some_and(|tab| tab.id != id && tab.layout().is_some())
                    {
                        self.change_panels(|panels| panels.select_file(id));
                    }
                }
                // The command closed it.
                None => {
                    if let LayoutOwner::File(id) = self.open_layouts.owner {
                        self.close_file_tab(id);
                    }
                }
            }
        }
        let owner = self
            .active_file_tab()
            .filter(|tab| tab.layout().is_some())
            .map_or_else(
                || self.layout_owner_of(doc),
                |tab| LayoutOwner::File(tab.id),
            );
        self.make_layout_current(owner);
        self.leave_full_layout_panel();
    }

    /// The session's layout is no longer the one it was handed.
    pub(crate) const fn forget_handed_layout(&mut self) {
        self.open_layouts.handed = None;
    }

    /// Hand the active session `owner`'s layout and show its results.
    fn make_layout_current(&mut self, owner: LayoutOwner) {
        let doc = self.active_tab_id;
        let old = self.open_layouts.owner;
        if old != owner {
            let mut part = self.open_layouts.parked.remove(&owner).unwrap_or_default();
            self.layout_checks.swap_file(&mut part);
            self.open_layouts.parked.insert(old, part);
            self.open_layouts.owner = owner;
            if let Some(tab) = self.layout_tab(owner) {
                // Whatever was typed over it, this is the file it holds.
                let path = tab.path.clone().unwrap_or_default();
                self.layout_checks.layout_path = path;
                self.layout_checks.typed = false;
            }
            self.forget_closed_documents();
        }
        if self.open_layouts.handed != Some((doc, owner)) {
            let layout = self.layout_tab(owner).and_then(|tab| tab.layout().cloned());
            self.session.show_layout(layout);
            self.open_layouts.handed = Some((doc, owner));
        }
    }

    /// Drop what was kept for documents that are closed.
    fn forget_closed_documents(&mut self) {
        let docs: Vec<u64> = (0..self.tabs.len())
            .filter_map(|index| self.tab_id_at(index))
            .collect();
        self.open_layouts.links.retain(|doc, _| docs.contains(doc));
        self.open_layouts.parked.retain(|owner, _| match owner {
            LayoutOwner::Document(doc) => docs.contains(doc),
            LayoutOwner::File(_) => true,
        });
    }

    /// The layout `doc` works on.
    fn layout_owner_of(&self, doc: u64) -> LayoutOwner {
        let none = LayoutOwner::Document(doc);
        if let Some(&id) = self.open_layouts.links.get(&doc)
            && self.file_tab(id).is_some()
        {
            return LayoutOwner::File(id);
        }
        let typed = if self.open_layouts.owner == none {
            self.layout_checks.typed || !self.layout_checks.layout_path.is_empty()
        } else {
            self.open_layouts
                .parked
                .get(&none)
                .is_some_and(|part| part.typed || !part.layout_path.is_empty())
        };
        if typed || self.file_tabs.is_empty() {
            return none;
        }
        let name = self.session.document_name.as_deref().unwrap_or_default();
        let path = self.source_path.as_deref();
        self.layout_named_like(path.unwrap_or(name))
            .map_or(none, LayoutOwner::File)
    }

    /// The open layout with the name of schematic `path`, one in the same folder first.
    fn layout_named_like(&self, path: &str) -> Option<u64> {
        let same_name = || {
            self.file_tabs.iter().filter(|tab| {
                tab.layout().is_some() && stem(&tab.name).eq_ignore_ascii_case(stem(path))
            })
        };
        let near = |tab: &&crate::app::file_tabs::FileTab| {
            tab.path.as_deref().and_then(folder) == folder(path)
        };
        same_name()
            .find(near)
            .or_else(|| same_name().next())
            .map(|tab| tab.id)
    }

    /// The document whose schematic goes with layout `id`: the one it was opened or chosen for,
    /// else one with its name, else one that works on it.
    pub(crate) fn layout_partner(&self, id: u64) -> Option<u64> {
        let tab = self.file_tab(id)?;
        let FileTabKind::Layout { partner, .. } = &tab.kind else {
            return None;
        };
        if let Some(doc) = partner.filter(|&doc| self.find_tab_index_by_id(doc).is_some()) {
            return Some(doc);
        }
        let path = tab.path.as_deref();
        let name = stem(&tab.name);
        let tabs = self.schematic_tabs();
        let same_name = || {
            tabs.iter()
                .filter(|doc| stem(&doc.file_title).eq_ignore_ascii_case(name))
        };
        same_name()
            .find(|doc| doc.source_path.as_deref().and_then(folder) == path.and_then(folder))
            .or_else(|| same_name().next())
            .map(|doc| doc.id)
            .or_else(|| {
                let linked = |doc: u64| self.open_layouts.links.get(&doc) == Some(&id);
                // The one shown before any other.
                Some(self.active_tab_id)
                    .filter(|&doc| linked(doc))
                    .or_else(|| tabs.iter().map(|doc| doc.id).find(|&doc| linked(doc)))
            })
    }

    /// The open documents that are schematics.
    pub(crate) fn schematic_tabs(&self) -> Vec<TabSummary> {
        self.tab_summaries()
            .into_iter()
            .filter(|tab| {
                match self.tabs.get(tab.index) {
                    Some(TabSlot::Inactive(parked)) => parked.session.document.as_schematic(),
                    _ => self.session.document.as_schematic(),
                }
                .is_some()
            })
            .collect()
    }

    /// Keep `layout` in the tab of its file, a new one if it has none.
    fn adopt_layout(&mut self, layout: LoadedLayout) -> u64 {
        let open = self.file_tabs.iter_mut().find_map(|tab| {
            let id = tab.id;
            match &mut tab.kind {
                FileTabKind::Layout { layout: held, .. }
                    if held.editor.id() == layout.editor.id()
                        || (!held.is_modified() && same_file(held, &layout)) =>
                {
                    Some((id, held))
                }
                _ => None,
            }
        });
        if let Some((id, held)) = open {
            **held = layout;
            return id;
        }
        let path = layout.path.clone();
        let name = path
            .as_deref()
            .map_or(layout.layout().name.as_str(), file_name_from_path)
            .to_owned();
        let kind = FileTabKind::Layout {
            layout: Box::new(layout),
            partner: None,
        };
        let id = self.add_file_tab(name, path.clone(), kind);
        // What was set for a typed path is for this file.
        let typed = self.layout_checks.layout_path.trim();
        if self.open_layouts.owner == LayoutOwner::Document(self.active_tab_id)
            && !typed.is_empty()
            && path.as_deref().is_some_and(|path| path.starts_with(typed))
        {
            self.open_layouts.owner = LayoutOwner::File(id);
            self.layout_checks.layout_path = path.unwrap_or_default();
            self.layout_checks.typed = false;
        }
        id
    }

    /// Let `doc` work on layout `id` from now on.
    fn link_layout(&mut self, doc: u64, id: u64) {
        self.open_layouts.links.insert(doc, id);
        self.open_layouts.parked.remove(&LayoutOwner::Document(doc));
        if self.open_layouts.owner == LayoutOwner::Document(doc) {
            // Its typed path gives way to the layout chosen.
            self.layout_checks
                .swap_file(&mut LayoutFileChecks::default());
        }
    }

    fn set_layout_partner(&mut self, id: u64, doc: u64) {
        if let Some(tab) = self.file_tab_mut(id)
            && let FileTabKind::Layout { partner, .. } = &mut tab.kind
        {
            *partner = Some(doc);
        }
    }

    /// Work on open layout `id`: its tab comes to the front if another layout's is there, else
    /// the document shown takes it.
    pub(crate) fn choose_layout(&mut self, id: u64) {
        if self
            .active_file_tab()
            .is_some_and(|tab| tab.layout().is_some())
        {
            self.show_file_tab(id);
        } else {
            self.link_layout(self.active_tab_id, id);
            self.settle_layouts();
        }
    }

    /// Compare the current layout with the schematic of document `doc`.
    pub(crate) fn choose_layout_partner(&mut self, doc: u64) {
        let (LayoutOwner::File(id), Some(index)) =
            (self.open_layouts.owner, self.find_tab_index_by_id(doc))
        else {
            return;
        };
        let in_front = self.active_file_tab().is_some_and(|tab| tab.id == id);
        self.set_layout_partner(id, doc);
        self.link_layout(doc, id);
        if in_front {
            self.show_file_tab(id);
        } else {
            let _ = self.switch_tab(index);
            self.settle_layouts();
        }
    }

    /// The path in the Layout Checks panel was edited: it names another file, so the document
    /// lets go of its layout, which keeps its own path and results.
    pub(crate) fn detach_typed_layout(&mut self) {
        let doc = self.active_tab_id;
        let text = mem::take(&mut self.layout_checks.layout_path);
        if let LayoutOwner::File(id) = self.open_layouts.owner {
            self.open_layouts.links.remove(&doc);
            if self.layout_partner(id) == Some(doc)
                && let Some(tab) = self.file_tab_mut(id)
                && let FileTabKind::Layout { partner, .. } = &mut tab.kind
            {
                *partner = None;
            }
            self.make_layout_current(LayoutOwner::Document(doc));
        }
        self.layout_checks.forget_results();
        self.layout_checks.layout_path = text;
        self.layout_checks.typed = true;
    }

    /// Remember that the Layout Checks panel of the document shown asked for a layout.
    pub(crate) fn ask_for_layout_of_document(&mut self, for_document: bool) {
        self.open_layouts.asked_by =
            (for_document && self.active_file_tab().is_none()).then_some(self.active_tab_id);
    }

    /// Load a layout with `params` into a tab of its own, or the tab it has, and bring that to
    /// the front.
    pub(crate) fn load_layout_tab(&mut self, params: &Value) -> Result<u64, String> {
        self.layout_into_tab("layout.load", params)
    }

    /// Run `command`, `layout.load` or `layout.new`, and bring the layout it gives to the front.
    pub(crate) fn layout_into_tab(&mut self, command: &str, params: &Value) -> Result<u64, String> {
        self.settle_layouts();
        // Open layouts stay in their tabs. The same file read again keeps its undo history.
        let path = params.get("path").and_then(Value::as_str);
        let same = self
            .file_tabs
            .iter()
            .find(|tab| path.is_some() && tab.path.as_deref() == path)
            .and_then(FileTab::layout)
            .cloned();
        self.session.show_layout(same);
        let loaded = self.session.execute(command, params);
        let layout = self.session.loaded_layout().cloned();
        let _ = self.session.take_layout_change();
        // The document works on its own layout again until this one is shown.
        self.open_layouts.handed = None;
        loaded.map_err(|e| e.to_string())?;
        let mut layout = layout.ok_or("no layout was loaded")?;
        // The same file read again keeps the last DRC's markers, as its results are kept.
        if let Some(old) = self
            .file_tabs
            .iter()
            .filter_map(|tab| tab.layout())
            .find(|old| old.path.is_some() && old.path == layout.path && old.top == layout.top)
        {
            layout.markers.clone_from(&old.markers);
            layout.marker_rows.clone_from(&old.marker_rows);
        }
        let id = self.adopt_layout(layout);
        if self.layout_partner(id).is_none()
            && self.has_schematic()
            && !matches!(
                self.layout_owner_of(self.active_tab_id),
                LayoutOwner::File(_)
            )
        {
            // No schematic has its name: the one shown takes it, if it has none yet.
            self.link_layout(self.active_tab_id, id);
        }
        self.show_file_tab(id);
        Ok(id)
    }

    /// Open the layouts picked in the dialog of [`Self::request_open_layout`]. A single one
    /// picked in a document's Layout Checks panel becomes that document's.
    pub(crate) fn finish_layout_dialog(&mut self, opened: &[u64]) {
        let asked_by = self.open_layouts.asked_by.take();
        if let (Some(doc), &[id]) = (asked_by, opened)
            && self.find_tab_index_by_id(doc).is_some()
        {
            self.set_layout_partner(id, doc);
            self.link_layout(doc, id);
            self.show_file_tab(id);
        }
    }

    /// Show the current layout: beside the schematic when the Layout panel is open there, else
    /// in its tab.
    pub(crate) fn reveal_layout(&mut self) {
        let beside = self.panels.layout.open
            && self.panels.placement(PanelId::Layout) != PanelPlacement::FullTab;
        match self.open_layouts.owner {
            // Its tab stays in front, perhaps with the panel that asks docked beside it.
            LayoutOwner::File(id) if !beside || self.panels.front_file() == Some(id) => {
                self.change_panels(|panels| panels.select_file(id));
            }
            _ => self.open_panel(PanelId::Layout),
        }
    }

    /// A layout has its own tab, so the Layout panel as a tab would show it twice.
    fn leave_full_layout_panel(&mut self) {
        let LayoutOwner::File(id) = self.open_layouts.owner else {
            return;
        };
        if self.panels.layout.open
            && self.panels.placement(PanelId::Layout) == PanelPlacement::FullTab
        {
            let in_front = self.active_panel_tab() == Some(PanelId::Layout);
            self.change_panels(|panels| {
                panels.close(PanelId::Layout);
                if in_front {
                    panels.select_file(id);
                }
            });
        }
    }

    /// Run `act` on the state with the results of `owner`, shown or not.
    pub(crate) fn with_layout_checks_of(
        &mut self,
        owner: LayoutOwner,
        act: impl FnOnce(&mut LayoutChecksState),
    ) {
        if owner == self.open_layouts.owner {
            act(&mut self.layout_checks);
            return;
        }
        let mut part = self.open_layouts.parked.remove(&owner).unwrap_or_default();
        self.layout_checks.swap_file(&mut part);
        act(&mut self.layout_checks);
        self.layout_checks.swap_file(&mut part);
        self.open_layouts.parked.insert(owner, part);
    }

    /// The results of LVS, each with the open layout it is of.
    pub(crate) fn lvs_results(&self) -> impl Iterator<Item = (Option<&LoadedLayout>, &LvsResult)> {
        let live = (self.open_layouts.owner, self.layout_checks.lvs.as_ref());
        let parked = self.open_layouts.parked.iter();
        std::iter::once(live)
            .chain(parked.map(|(owner, part)| (*owner, part.lvs.as_ref())))
            .filter_map(|(owner, lvs)| {
                let layout = self.layout_tab(owner).and_then(FileTab::layout);
                Some((layout, lvs?))
            })
    }

    pub(super) fn lvs_result_mut(&mut self, owner: LayoutOwner) -> Option<&mut LvsResult> {
        let live = self.open_layouts.owner == owner;
        let part = self.open_layouts.parked.get_mut(&owner);
        match part.filter(|_| !live) {
            Some(part) => part.lvs.as_mut(),
            None => self.layout_checks.lvs.as_mut().filter(|_| live),
        }
    }

    /// Do `act` with the view of each open layout.
    pub(crate) fn every_layout_view(
        &mut self,
        act: impl Fn(&mut lunarlayout_egui::LayoutViewState),
    ) {
        act(&mut self.layout_checks.view);
        for part in self.open_layouts.parked.values_mut() {
            act(&mut part.view);
        }
    }

    /// Keep `layout`, with the markers a check put on it, in tab `id`.
    pub(crate) fn update_layout_tab(&mut self, id: u64, layout: LoadedLayout) {
        if let Some(tab) = self.file_tab_mut(id)
            && let FileTabKind::Layout { layout: held, .. } = &mut tab.kind
        {
            **held = layout;
            self.open_layouts.handed = None;
        }
    }

    /// Drop everything known of the layout whose tab `id` was closed.
    pub(crate) fn forget_layout(&mut self, id: u64) {
        let gone = LayoutOwner::File(id);
        if self.open_layouts.running == Some(gone) {
            self.stop_layout_check();
        }
        if self.open_layouts.owner == gone {
            self.make_layout_current(LayoutOwner::Document(self.active_tab_id));
        }
        self.open_layouts.parked.remove(&gone);
        self.open_layouts.saves.remove(&id);
        let docs: Vec<u64> = self
            .open_layouts
            .links
            .iter()
            .filter(|&(_, &file)| file == id)
            .map(|(&doc, _)| doc)
            .collect();
        for doc in docs {
            self.open_layouts.links.remove(&doc);
            // A parked session would keep the shapes in memory.
            if doc != self.active_tab_id
                && let Some(session) = self.tab_session_mut(doc)
            {
                session.show_layout(None);
            }
        }
        self.settle_layouts();
    }
}
