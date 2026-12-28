// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the Layout Checks panel: one page each for DRC, LVS and extraction, with the
//! settings, Run and Stop. What the last run found is drawn by `results`.

use egui::{Color32, DragValue, Key, RichText, ScrollArea, TextEdit, Ui};

use crate::app::LunarSchemUi;
use crate::app::docs::DocsPage;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::docs_link::DocsLink;
use crate::components::panel::{PanelFrame, PanelView};
use crate::components::segmented::{Segment, Segmented};
use crate::components::select::Select;
use crate::components::text_access::AcceptSetValue;
use crate::layout_checks::actions::CHECKS_NEED_BRIDGE;
use crate::layout_checks::open_layouts::LayoutOwner;
use crate::layout_checks::results::{drc_results, log_section, lvs_results, pex_results};
use crate::layout_checks::state::{
    CheckFailure, CheckPage, CheckStatus, DrcTool, LayoutChecksState, LvsResult, LvsTool, ShowOn,
    Verdict,
};
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;

pub(crate) const VIEW: PanelView<LunarSchemUi> = PanelView {
    document: |_| String::new(),
    caption,
    header_lead: |_, _, _| {},
    header_actions: |_, _, _| {},
    body,
};

fn caption(ui_state: &LunarSchemUi) -> String {
    let state = &ui_state.layout_checks;
    if let CheckStatus::Running { page, .. } = state.status {
        return format!("Running {}", page.label());
    }
    match state.verdict(state.page) {
        None => "Not run".to_owned(),
        Some(Verdict::Pass) => "Passed".to_owned(),
        Some(Verdict::Fail) => "Problems found".to_owned(),
        Some(Verdict::Incomplete) => "Did not finish".to_owned(),
    }
}

/// What the user pressed this frame, done after drawing.
#[derive(Default)]
pub(super) struct Pressed {
    pub(super) open_layout: bool,
    pub(super) view_layout: bool,
    pub(super) run: bool,
    /// The PDK to run it again with.
    pub(super) pdk: Option<String>,
    pub(super) stop: bool,
    pub(super) marker: Option<usize>,
    pub(super) difference: Option<(usize, ShowOn)>,
    pub(super) simulate: bool,
    /// The path was edited.
    pub(super) typed: bool,
    /// Another open layout was picked.
    pub(super) layout: Option<u64>,
    /// Another schematic was picked to compare with.
    pub(super) partner: Option<u64>,
}

/// What can be picked for a check: the open layouts and schematics, by tab id.
struct Choices {
    layouts: Vec<(u64, String)>,
    layout: Option<u64>,
    schematics: Vec<(u64, String)>,
    schematic: u64,
    /// The subcircuit shown, as `x1.x2`; empty for the top sheet.
    sheet: String,
}

impl Choices {
    fn of(ui_state: &LunarSchemUi) -> Self {
        let layouts: Vec<(u64, String)> = ui_state
            .file_tabs()
            .iter()
            .filter(|tab| tab.layout().is_some())
            .map(|tab| (tab.id(), tab.name().to_owned()))
            .collect();
        Self {
            layout: match ui_state.open_layouts.owner {
                LayoutOwner::File(id) => Some(id),
                LayoutOwner::Document(_) => None,
            },
            layouts,
            schematics: ui_state
                .schematic_tabs()
                .into_iter()
                .map(|tab| (tab.id, tab.file_title))
                .collect(),
            schematic: ui_state.active_tab_id(),
            sheet: ui_state
                .session
                .hier_path()
                .trim_end_matches('.')
                .to_owned(),
        }
    }
}

/// Stands above a result when the layout is no longer the one that was checked.
const CHANGED_SINCE: &str =
    "The layout was changed after this check, so this result is out of date. Run it again.";

fn body(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    let mut pressed = Pressed::default();
    let choices = Choices::of(ui_state);
    // The violation the Layout panel stands on, stepped to there or picked in the list here.
    let shown_marker = ui_state
        .session
        .loaded_layout()
        .zip(ui_state.layout_checks.view.active_marker)
        .and_then(|(l, active)| l.marker_rows.get(active).copied());
    let shown_on = if ui_state.front_layout().is_some() {
        ShowOn::Layout
    } else {
        ShowOn::Schematic
    };
    let docs = ui_state.docs.link(DocsPage::LayoutTools);
    let now = ui_state.layout_step(ui_state.open_layouts.owner);
    let state = &mut ui_state.layout_checks;

    let pages = Segmented::new(Some(state.page))
        .single_line()
        .segments(CheckPage::ALL.map(|page| {
            let count = match page {
                CheckPage::Drc => state.drc.as_ref().map_or(0, |r| r.violations),
                CheckPage::Lvs => state.lvs.as_ref().map_or(0, |r| r.difference_count),
                CheckPage::Extraction => 0,
            };
            Segment::new(page, page.label()).badge(count)
        }))
        .show(ui, theme);
    if let Some(&page) = pages.picked.as_ref() {
        state.page = page;
    }
    for (page, response) in &pages.options {
        let id = format!("layout_checks.page.{}", page.id());
        frame.layout.register_rect(id, response.rect);
    }

    settings(state, ui, frame, &mut pressed, &choices);
    tools_line(state, ui, frame, &docs);
    run_row(state, ui, frame, &mut pressed);
    ui.separator();

    let page = state.page;
    ScrollArea::vertical()
        .id_salt(("layout_checks_results", page.id()))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let checked = match page {
                CheckPage::Drc => state.drc.as_ref().map(|r| r.checked),
                CheckPage::Lvs => state.lvs.as_ref().map(|r| r.checked),
                CheckPage::Extraction => state.pex.as_ref().map(|r| r.checked),
            };
            if checked.flatten().is_some_and(|step| Some(step) != now) {
                let text = RichText::new(CHANGED_SINCE).color(theme.warning);
                let line = ui.add(egui::Label::new(text).wrap());
                let id = "layout_checks.changed_since".to_owned();
                frame.layout.register_rect(id, line.rect);
            }
            match page {
                CheckPage::Drc => drc_results(state, ui, frame, &mut pressed, shown_marker),
                CheckPage::Lvs => {
                    let before = state
                        .lvs
                        .as_ref()
                        .and_then(|r| compared_before(r, &choices));
                    lvs_results(state, ui, frame, &mut pressed, before, shown_on);
                }
                CheckPage::Extraction => pex_results(state, ui, frame, &mut pressed),
            }
            log_section(state, ui, frame);
        });
    apply(ui_state, pressed);
}

fn apply(ui_state: &mut LunarSchemUi, pressed: Pressed) {
    if pressed.typed {
        ui_state.detach_typed_layout();
    }
    if let Some(id) = pressed.layout {
        ui_state.choose_layout(id);
    }
    if let Some(id) = pressed.partner {
        ui_state.choose_layout_partner(id);
    }
    if pressed.open_layout {
        ui_state.request_document_layout();
    }
    if pressed.view_layout {
        ui_state.show_checked_layout();
    }
    let named = pressed.pdk.is_some();
    if let Some(pdk) = pressed.pdk {
        ui_state.layout_checks.pdk = pdk;
    }
    if pressed.run || named {
        let page = ui_state.layout_checks.page;
        ui_state.run_layout_check(page);
    }
    if pressed.stop {
        ui_state.stop_layout_check();
    }
    if let Some(index) = pressed.marker {
        ui_state.show_drc_marker(index);
    }
    if let Some((index, on)) = pressed.difference {
        ui_state.show_lvs_difference(index, on);
    }
    if pressed.simulate {
        ui_state.simulate_extraction();
    }
}

fn settings(
    state: &mut LayoutChecksState,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
    choices: &Choices,
) {
    let theme = frame.theme;
    if !choices.layouts.is_empty() {
        ui.horizontal(|ui| {
            ui.label("Open layout");
            let mut picked = choices.layout;
            let select = Select::new("layout_checks.open_layouts", &mut picked)
                .options(
                    choices
                        .layout
                        .is_none()
                        .then(|| (None, "Not chosen".to_owned()))
                        .into_iter()
                        .chain(choices.layouts.iter().map(|(id, n)| (Some(*id), n.clone()))),
                )
                .show(ui);
            frame
                .layout
                .register_rect("layout_checks.open_layouts", select.response.rect);
            if select.changed {
                pressed.layout = picked;
            }
        });
    }
    let has_layout = choices.layout.is_some();
    ui.horizontal(|ui| {
        ui.label("Layout");
        let hint = match (has_layout, state.on_bridge) {
            (true, _) => "The layout already open",
            (false, true) => ".gds file",
            (false, false) => ".gds or .mag file",
        };
        let width = (ui.available_width() - 160.0).max(120.0);
        let field = ui
            // A page has no paths: there the layout is the one that was opened.
            .add_enabled(
                !state.on_bridge,
                TextEdit::singleline(&mut state.layout_path)
                    .hint_text(hint)
                    .desired_width(width),
            )
            .accept_set_value(ui, &mut state.layout_path);
        pressed.typed = field.changed();
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let named = !state.on_bridge && !state.layout_path.trim().is_empty();
        frame
            .layout
            .register_rect("layout_checks.layout", field.rect);
        let open = UiButton::new()
            .icon(IconId::Upload)
            .label("Open...")
            .tooltip(if state.on_bridge {
                "Pick a .gds layout and show it. After a change in Magic or KLayout, open it again"
            } else {
                "Pick a .gds or .mag layout and show it"
            })
            .show(ui, theme);
        pressed.open_layout = open.clicked();
        frame.layout.register_rect("layout_checks.open", open.rect);
        let view = UiButton::new()
            .icon(IconId::Polygon)
            .tooltip("Show the layout")
            .enabled(has_layout || named)
            .show(ui, theme);
        pressed.view_layout = view.clicked() || (entered && named);
        frame.layout.register_rect("layout_checks.view", view.rect);
    });
    egui::CollapsingHeader::new("Settings")
        .id_salt("layout_checks_settings")
        .show(ui, |ui| {
            egui::Grid::new("layout_checks_settings_grid")
                .num_columns(2)
                .show(ui, |ui| {
                    let mut text = |ui: &mut Ui, label: &str, value: &mut String, hint: &str| {
                        ui.label(label);
                        let field = ui
                            .add(
                                TextEdit::singleline(value)
                                    .hint_text(hint)
                                    .desired_width(220.0),
                            )
                            .accept_set_value(ui, value);
                        let id =
                            format!("layout_checks.{}", label.to_lowercase().replace(' ', "_"));
                        frame.layout.register_rect(id, field.rect);
                        ui.end_row();
                    };
                    text(ui, "Cell", &mut state.cell, "The top cell");
                    text(ui, "PDK", &mut state.pdk, "The one the layout is drawn for");
                    // The bridge knows where its own PDKs are.
                    if !state.on_bridge {
                        text(ui, "PDK root", &mut state.pdk_root, "$PDK_ROOT");
                    }
                    ui.label("Time limit");
                    let limit = ui.add(
                        DragValue::new(&mut state.timeout_min)
                            .range(1..=360)
                            .suffix(" min"),
                    );
                    frame
                        .layout
                        .register_rect("layout_checks.timeout", limit.rect);
                    ui.end_row();
                });
        });
    ui.horizontal_wrapped(|ui| match state.page {
        CheckPage::Drc => {
            ui.label("Rules from");
            let tool = Segmented::new(Some(state.drc_tool))
                .single_line()
                .options([(DrcTool::Magic, "Magic"), (DrcTool::Klayout, "KLayout")])
                .show(ui, theme);
            if let Some(&picked) = tool.picked.as_ref() {
                state.drc_tool = picked;
            }
        }
        CheckPage::Lvs => {
            ui.label("Compare with");
            let tool = Segmented::new(Some(state.lvs_tool))
                .single_line()
                .options([
                    (LvsTool::Netgen, "Magic and Netgen"),
                    (LvsTool::Klayout, "KLayout"),
                ])
                .show(ui, theme);
            if let Some(&picked) = tool.picked.as_ref() {
                state.lvs_tool = picked;
            }
            ui.end_row();
            against(ui, frame, pressed, choices);
            ui.end_row();
            second_reading(ui, frame, state);
        }
        CheckPage::Extraction => {
            let r = ui.checkbox(&mut state.resistance, "Wire resistance too");
            frame
                .layout
                .register_rect("layout_checks.resistance", r.rect);
            ui.end_row();
            second_reading(ui, frame, state);
        }
    });
}

fn second_reading(ui: &mut Ui, frame: &mut PanelFrame<'_>, state: &mut LayoutChecksState) {
    let r = ui
        .checkbox(&mut state.check_connections, "Check GDSII connections")
        .on_hover_text("Reads the file a second time and warns when the nets differ. Slower.");
    frame
        .layout
        .register_rect("layout_checks.check_connections", r.rect);
}

/// What an LVS result is of, when that is not the schematic chosen now.
fn compared_before(lvs: &LvsResult, choices: &Choices) -> Option<String> {
    let compared = lvs.sheet.trim_end_matches('.');
    if lvs.tab_id == choices.schematic && compared == choices.sheet {
        return None;
    }
    let name = choices
        .schematics
        .iter()
        .find(|(id, _)| *id == lvs.tab_id)
        .map_or(lvs.schematic_cell.as_str(), |(_, name)| name);
    let sheet = if compared.is_empty() {
        String::new()
    } else {
        format!(", sheet {compared}")
    };
    Some(format!(
        "This result is against {name}{sheet}. Run LVS again to compare with the schematic chosen now."
    ))
}

/// Name the schematic LVS compares with, and let the user pick another.
fn against(ui: &mut Ui, frame: &mut PanelFrame<'_>, pressed: &mut Pressed, choices: &Choices) {
    ui.label("Against");
    let mut picked = choices.schematic;
    let known = choices
        .schematics
        .iter()
        .any(|(id, _)| *id == choices.schematic);
    let select = Select::new("layout_checks.schematic", &mut picked)
        .options(
            (!known)
                .then(|| (choices.schematic, "No schematic".to_owned()))
                .into_iter()
                .chain(choices.schematics.iter().cloned()),
        )
        .show(ui);
    frame
        .layout
        .register_rect("layout_checks.schematic", select.response.rect);
    if select.changed {
        pressed.partner = Some(picked);
    }
    if !choices.sheet.is_empty() {
        ui.label(
            RichText::new(format!("sheet {}", choices.sheet))
                .small()
                .color(frame.theme.text_muted),
        );
    }
}

/// Name the programs this page needs that the app did not find.
fn tools_line(state: &LayoutChecksState, ui: &mut Ui, frame: &mut PanelFrame<'_>, docs: &DocsLink) {
    let theme = frame.theme;
    if !state.runs_available {
        return;
    }
    let missing = state.missing_tools(state.page);
    if missing.is_empty() {
        return;
    }
    let names: Vec<String> = missing
        .iter()
        .map(|t| format!("{} (or set {})", t.label(), t.variable()))
        .collect();
    let place = if state.on_bridge {
        "the bridge's computer"
    } else {
        "this computer"
    };
    let text = format!(
        "Not found on {place}: {}. Install it to run this check.",
        names.join(", ")
    );
    ui.add(egui::Label::new(RichText::new(text).color(theme.warning)).wrap());
    let link = docs.show(ui, theme);
    frame.layout.register_rect("layout_checks.docs", link.rect);
}

fn run_row(
    state: &LayoutChecksState,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
) {
    let theme = frame.theme;
    ui.horizontal_wrapped(|ui| {
        if state.is_running() {
            let stop = UiButton::new()
                .icon(IconId::Stop)
                .label("Stop")
                .variant(ButtonVariant::Danger)
                .show(ui, theme);
            pressed.stop = stop.clicked();
            frame.layout.register_rect("layout_checks.stop", stop.rect);
        } else {
            let label = match state.page {
                CheckPage::Drc => "Run DRC",
                CheckPage::Lvs => "Run LVS",
                CheckPage::Extraction => "Extract",
            };
            let run = UiButton::new()
                .icon(IconId::Play)
                .label(label)
                .variant(ButtonVariant::Primary)
                .enabled(state.runs_available)
                .show(ui, theme);
            pressed.run = run.clicked();
            frame.layout.register_rect("layout_checks.run", run.rect);
        }
        let (text, color) = status_text(state, theme);
        if !text.is_empty() {
            let status = ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            frame
                .layout
                .register_rect("layout_checks.status", status.rect);
        }
        if let CheckStatus::Failed {
            page,
            failure: CheckFailure::WhichPdk(names),
        } = &state.status
            && *page == state.page
        {
            for name in names {
                let choice = UiButton::new()
                    .label(name)
                    .variant(ButtonVariant::Secondary)
                    .show(ui, theme);
                if choice.clicked() {
                    pressed.pdk = Some(name.clone());
                }
                frame
                    .layout
                    .register_rect(format!("layout_checks.pdk.{name}"), choice.rect);
            }
        }
    });
    let ended = match &state.status {
        CheckStatus::Stopped { page } | CheckStatus::Failed { page, .. } => *page == state.page,
        CheckStatus::Idle | CheckStatus::Running { .. } => false,
    };
    let earlier = match state.page {
        CheckPage::Drc => state.drc.is_some(),
        CheckPage::Lvs => state.lvs.is_some(),
        CheckPage::Extraction => state.pex.is_some(),
    };
    if ended && earlier {
        ui.label(RichText::new("The result below is from an earlier run.").color(theme.text_muted));
    }
}

fn status_text(state: &LayoutChecksState, theme: &UiTheme) -> (String, Color32) {
    match &state.status {
        CheckStatus::Idle if !state.runs_available => {
            (CHECKS_NEED_BRIDGE.to_owned(), theme.text_muted)
        }
        CheckStatus::Idle => (String::new(), theme.text_muted),
        CheckStatus::Running { page, what, .. } => (
            format!("{} of {what} running...", page.label()),
            theme.accent,
        ),
        // A run that ended on another page says nothing here: its words belong to that page.
        CheckStatus::Stopped { page } | CheckStatus::Failed { page, .. } if *page != state.page => {
            (String::new(), theme.text_muted)
        }
        CheckStatus::Stopped { page } => (
            format!("{} stopped. Nothing was checked to the end.", page.label()),
            theme.warning,
        ),
        CheckStatus::Failed { page, failure } => {
            let color = match failure {
                CheckFailure::ToolMissing(_)
                | CheckFailure::Timeout(_)
                | CheckFailure::WhichPdk(_) => theme.warning,
                CheckFailure::Other(_) => theme.danger,
            };
            let lead = match failure {
                CheckFailure::ToolMissing(_) => "could not start",
                CheckFailure::Timeout(_) => "did not finish",
                CheckFailure::WhichPdk(_) => "needs to know the PDK",
                CheckFailure::Other(_) => "failed",
            };
            (
                format!("{} {lead}: {}", page.label(), failure.message()),
                color,
            )
        }
    }
}
