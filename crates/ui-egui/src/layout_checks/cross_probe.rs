// SPDX-License-Identifier: GPL-3.0-or-later
//! The schematic and its layout as one: what is selected in one is shown in the other.
//!
//! The layout view finds nets and devices by their names in the schematic's netlist. Here those names
//! are matched with the sheet shown: its selection and coloured nets are marked in the layout, and what
//! the net tool clicks on in the layout is selected in the schematic, on the sheet where it is.

use egui::{Label, RichText, Ui};
use lunarlayout::circuit::Picked;
use lunarlayout_egui::{Click, Mark, Object, schematic_list};
use lunarlayout_engine::Editor;
use lunarschem_core::Point;
use lunarschem_engine::{CrossProbe, SelectionSet, expand_label};
use serde_json::{Value, json};

use crate::app::LunarSchemUi;
use crate::app::types::UiConnectivityCache;
use crate::canvas::overlay::highlight_color;
use crate::components::panel::PanelFrame;
use crate::layout_checks::open_layouts::LayoutOwner;
use crate::layout_checks::state::LayoutChecksState;

/// Most things of a schematic marked in the layout at once.
const MAX_MARKS: usize = 500;

/// What the marks in the layout were made from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MarkKey {
    document: u64,
    revision: u64,
    layout: LayoutOwner,
    cell: String,
    net: Option<String>,
    selection: SelectionSet,
}

/// The schematic beside the layout shown.
#[derive(Debug, Clone, Default)]
pub(crate) struct SchematicBeside {
    /// The list of its nets and devices is open.
    pub(crate) open: bool,
    /// What placing devices did.
    pub(crate) notice: Option<String>,
    netlist: Option<(u64, CrossProbe)>,
    /// Why there is no netlist, and for which document and revision.
    failed: Option<(u64, u64, String)>,
    marked: Option<MarkKey>,
}

/// The signals of net `name` as a netlist calls them.
fn signals(name: &str) -> Vec<String> {
    let name = name.trim_start_matches('#');
    expand_label(name).map_or_else(|_| vec![name.to_owned()], |bits| bits.items)
}

/// `["x1", "x2"]` of the session's `"x1.x2."`.
fn sheet_path(key: &str) -> Vec<String> {
    let steps = key.split('.').filter(|s| !s.is_empty());
    steps.map(str::to_owned).collect()
}

/// The net of the sheet that has `signal`.
fn net_with(conn: &UiConnectivityCache, is: impl Fn(&str) -> bool) -> Option<String> {
    let mut nets = conn.nets.iter();
    let net = nets.find(|n| signals(&n.name).iter().any(|s| is(s)))?;
    Some(net.name.clone())
}

impl LunarSchemUi {
    /// Whether the document shown is the schematic of the layout shown.
    pub(crate) fn schematic_is_beside(&self) -> bool {
        if self.loan.is_some() || !self.has_schematic() {
            return false;
        }
        match (self.front_layout(), self.open_layouts.owner) {
            (Some(id), _) => self.layout_partner(id) == Some(self.active_tab_id),
            (None, LayoutOwner::File(_)) => true,
            (None, LayoutOwner::Document(_)) => self.session.loaded_layout().is_some(),
        }
    }

    /// Give the layout view the netlist of its schematic, and mark in it what is selected there.
    /// Called before the view is drawn.
    pub(crate) fn follow_schematic_in_layout(&mut self) {
        let listed = self.layout_checks.schematic.open;
        self.layout_checks.view.probe.keep_listed(listed);
        let Some(cell) = self
            .session
            .loaded_layout()
            .filter(|_| self.schematic_is_beside())
            .map(|l| l.editor.cell().to_owned())
        else {
            self.layout_checks.view.probe.set_netlist(None, None);
            self.layout_checks.schematic.marked = None;
            return;
        };
        let (document, revision) = (self.active_tab_id, self.session.revision());
        let nothing = self.session.selection.wires.is_empty()
            && self.session.selection.instances.is_empty()
            && self.selected_net.is_none()
            && self.session.highlighted_nets().is_empty();
        let state = &mut self.layout_checks;
        if nothing && !listed && !state.view.analysis.net_tool {
            state.view.probe.set_marks(Vec::new());
            state.schematic.marked = None;
            return;
        }
        let beside = &mut state.schematic;
        let failed = beside.failed.as_ref();
        if failed.is_some_and(|(doc, rev, _)| (*doc, *rev) == (document, revision)) {
            return;
        }
        let last = beside.netlist.take().filter(|(doc, _)| *doc == document);
        match self.session.cross_probe(last.map(|(_, probe)| probe)) {
            Ok(probe) => {
                let view = &mut self.layout_checks.view;
                view.probe.set_netlist(Some(probe.netlist()), None);
                self.layout_checks.schematic.netlist = Some((document, probe));
                self.layout_checks.schematic.failed = None;
            }
            Err(e) => {
                self.layout_checks.view.probe.set_netlist(None, None);
                let failed = (document, revision, e.to_string());
                self.layout_checks.schematic.failed = Some(failed);
                return;
            }
        }
        let key = MarkKey {
            document,
            revision,
            layout: self.open_layouts.owner,
            cell,
            net: self.selected_net.clone(),
            selection: self.session.selection.clone(),
        };
        if self.layout_checks.schematic.marked.as_ref() != Some(&key) {
            let marks = self.marks_of_selection(&key.cell);
            self.layout_checks.view.probe.set_marks(marks);
            self.layout_checks.schematic.marked = Some(key);
        }
    }

    /// The coloured nets and the selection of the sheet shown, by their names in the netlist.
    fn marks_of_selection(&self, cell: &str) -> Vec<Mark> {
        let (Some((_, probe)), Some(conn), Some(sch)) = (
            &self.layout_checks.schematic.netlist,
            &self.connectivity,
            self.session.document.as_schematic(),
        ) else {
            return Vec::new();
        };
        let tree = probe.tree();
        let Some(within) = tree.compared(cell) else {
            return Vec::new();
        };
        let sheet = sheet_path(&self.session.hier_path());
        let (_, colors) = self.canvas_accents();
        let coloured = self.session.highlighted_nets().iter();
        let mut nets: Vec<(&str, _)> = coloured
            .map(|(net, &at)| (net.as_str(), Some(highlight_color(&colors, at))))
            .collect();
        nets.extend(self.selected_net.as_deref().map(|net| (net, None)));
        let selection = &self.session.selection;
        let wires = selection.wires.iter();
        let wires = wires.filter_map(|wire| conn.wire_to_net.get(&wire.to_string()));
        nets.extend(wires.map(|net| (net.as_str(), None)));
        let mut devices = Vec::new();
        for &at in selection.instances.iter().take(MAX_MARKS) {
            let mut pins = conn.pin_to_net.iter().filter(|p| p.instance_index == at);
            match (pins.next(), pins.next()) {
                // A port or a label: its net.
                (Some(only), None) => nets.push((only.net.as_str(), None)),
                _ => devices.extend(sch.instances.get(at).and_then(|i| i.instance_name())),
            }
        }
        let mut marks: Vec<Mark> = Vec::new();
        let mut add = |object, color| {
            if marks.len() < MAX_MARKS && !marks.iter().any(|m| m.object == object) {
                marks.push(Mark { object, color });
            }
        };
        for (net, color) in nets.into_iter().take(MAX_MARKS) {
            for signal in signals(net) {
                if let Some(name) = tree.net(within, &sheet, &signal) {
                    add(Object::Net(name), color);
                }
            }
        }
        for bit in devices.into_iter().flat_map(signals) {
            if let Some(name) = tree.device(within, &sheet, &bit) {
                add(Object::Device(name), None);
            }
        }
        marks
    }

    /// The net tool clicked in the layout.
    pub(crate) fn clicked_in_layout(&mut self, click: Click) {
        let (names, is_net) = match click {
            Click::On(Picked::Net { schematic, .. }) => (schematic, true),
            Click::On(Picked::Device { schematic, .. }) => (schematic, false),
            Click::Nothing => (Vec::new(), true),
        };
        let object = names.into_iter().next();
        if object.is_some() {
            self.layout_checks.view.schematic_panel.nets = is_net;
        }
        let object = object.map(|name| {
            if is_net {
                Object::Net(name)
            } else {
                Object::Device(name)
            }
        });
        self.select_from_layout(object.as_ref());
    }

    /// Select `object` of the netlist in the schematic, on the sheet where it is, without leaving the
    /// layout. `None` selects nothing.
    pub(crate) fn select_from_layout(&mut self, object: Option<&Object>) {
        if !self.schematic_is_beside() {
            return;
        }
        self.sync_from_revision();
        let _ = self.session.execute("sel.clear", &Value::Null);
        self.select_net(None);
        if let Some(object) = object
            && let Err(why) = self.find_in_schematic(object)
        {
            self.report_error(why);
        }
        self.sync_from_revision();
        if let Some(at) = self.selected_place() {
            self.bring_on_screen(at);
        }
    }

    fn find_in_schematic(&mut self, object: &Object) -> Result<(), String> {
        let cell = self
            .session
            .loaded_layout()
            .map(|l| l.editor.cell().to_owned())
            .unwrap_or_default();
        let netlist = self.layout_checks.schematic.netlist.clone();
        let (_, probe) = netlist.ok_or("the schematic has no netlist")?;
        let tree = probe.tree();
        let within = tree.compared(&cell).unwrap_or_default();
        let shown = sheet_path(&self.session.hier_path());
        if let (Object::Net(name), Some(conn)) = (object, &self.connectivity) {
            // A net that is also on the sheet shown is selected there.
            let here = net_with(conn, |signal| {
                let whole = tree.net(within, &shown, signal);
                whole.is_some_and(|n| n.eq_ignore_ascii_case(name))
            });
            if here.is_some() {
                self.select_net(here);
                return Ok(());
            }
        }
        let (Object::Net(name) | Object::Device(name)) = object;
        let (sheet, name) = tree.place(within, &shown, name);
        if sheet != shown {
            self.open_sheet_of_netlist(&sheet)?;
        }
        let missing = || format!("{name} was not found in the schematic");
        match object {
            Object::Net(_) => {
                let conn = self.connectivity.as_ref().ok_or_else(missing)?;
                let net = net_with(conn, |signal| signal.eq_ignore_ascii_case(&name));
                self.select_net(Some(net.ok_or_else(missing)?));
            }
            Object::Device(_) => {
                let at = self.session.instance_in_netlist(&name);
                let params = json!({ "instances": [at.ok_or_else(missing)?] });
                let set = self.session.execute("sel.set", &params);
                set.map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    /// Show the sheet that the netlist's instances `path` lead to.
    fn open_sheet_of_netlist(&mut self, path: &[String]) -> Result<(), String> {
        let run = |ui: &mut Self, id: &str, params: Value| {
            let done = ui.session.execute(id, &params);
            done.map(|_| ()).map_err(|e| e.to_string())
        };
        run(self, "hier.navigate", json!({ "path": [] }))?;
        for step in path {
            let at = self.session.instance_in_netlist(step);
            let at = at.ok_or_else(|| format!("{step} was not found in the schematic"))?;
            run(self, "hier.descend", json!({ "index": at }))?;
        }
        self.reset_transient_state();
        self.pending_fit = true;
        self.sync_from_revision();
        Ok(())
    }

    /// Where the selected instance or net is on the sheet.
    fn selected_place(&self) -> Option<Point> {
        let sch = self.session.document.as_schematic()?;
        if let Some(&at) = self.session.selection.instances.first() {
            return sch.instances.get(at).map(|i| i.pos);
        }
        let wire = self.inspected_net.as_ref()?.wire_indices.first()?;
        let wire = sch.wires.get(*wire)?;
        Some(Point::new(
            f64::midpoint(wire.a.x, wire.b.x),
            f64::midpoint(wire.a.y, wire.b.y),
        ))
    }

    /// Bring the schematic to the front, with what was picked in the layout selected.
    pub(crate) fn show_picked_in_schematic(&mut self) {
        self.show_document_view();
        if let Some(at) = self.selected_place() {
            self.center_canvas_on(at);
        }
    }

    /// Whether something is selected in the schematic that the layout tab hides.
    pub(crate) fn schematic_behind_has_selection(&self) -> bool {
        self.front_layout().is_some() && self.schematic_is_beside() && {
            self.selected_net.is_some() || !self.session.selection.instances.is_empty()
        }
    }
}

/// The nets and devices of the schematic beside the layout; `found` is whether there is one. Returns what
/// was clicked on.
pub(crate) fn schematic_drawer(
    ui: &mut Ui,
    editor: &Editor,
    state: &mut LayoutChecksState,
    found: bool,
    frame: &mut PanelFrame<'_>,
) -> Option<Object> {
    let beside = &state.schematic;
    let note = if found {
        beside.failed.as_ref().map(|(_, _, why)| why.as_str())
    } else {
        Some("No schematic goes with this layout. Choose one under Checks, on the LVS page.")
    };
    if let Some(note) = note {
        let text = RichText::new(note).color(frame.theme.text_muted);
        let note = ui.add(Label::new(text).wrap());
        frame
            .layout
            .register_rect("layout.schematic.note", note.rect);
        return None;
    }
    if let Some(notice) = &beside.notice {
        let notice = ui.add(Label::new(notice).wrap());
        frame
            .layout
            .register_rect("layout.schematic.notice", notice.rect);
    }
    schematic_list(ui, editor, &mut state.view, frame.layout)
}
