// SPDX-License-Identifier: GPL-3.0-or-later
//! The waveform viewer on a phone (plan/mobile-browser-layout.md, section 7).
//!
//! One pane shows at a time, picked from a row of pane names. Under it a row of
//! four buttons opens the signal tree, the cursor table, the measurements and
//! everything else as sheets, so the plot keeps the screen. A long press on the
//! plot opens the trace or pane menu as an action sheet, and the axis and
//! expression dialog opens as a sheet too.

use egui::{
    Color32, CornerRadius, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use lunarwave::{Plot, PlotTheme, ScaleMode, WaveformDataset};

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::stacked_button;
use crate::components::sheet::{Sheet, SheetStop};
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;
use crate::waveform::analysis::export_csv::{copy_visible_traces_csv, has_visible_traces_csv};
use crate::waveform::analysis::{ActiveCursor, CursorSnap};
use crate::waveform::dialog::AxisEditDialog;
use crate::waveform::drawer::show_drawer_tab;
use crate::waveform::interact::keys::nudge_cursor;
use crate::waveform::menus::{ContextZone, show_waveform_context_menu};
use crate::waveform::state::{
    WaveformPaneConfig, WaveformSideTab, WaveformThemeChoice, WaveformUiState,
};
use crate::waveform::viewer::{export_active_plot_png, export_active_plot_svg};

/// Height of a row a finger can hit.
const ROW: f32 = 44.0;
/// Height of the row of sheet buttons.
const BAR: f32 = 52.0;
/// More height than any table of a sheet needs, so that it does not scroll by itself.
const WHOLE_TABLE: f32 = 100_000.0;
pub use lunarwave_egui::state::phone::{CURSOR_GRAB, PhoneWaveSheet, WaveformPhone};

/// Bottom edge sheets keep clear of: the screen less the on-screen keyboard.
fn sheet_bounds(ui_state: &LunarSchemUi, ui: &Ui) -> Rect {
    let mut bounds = ui.ctx().screen_rect();
    bounds.max.y = (bounds.max.y - ui_state.keyboard_inset).max(bounds.min.y + 160.0);
    bounds
}

/// The name a pane goes by in the switcher.
fn pane_name(pane: &WaveformPaneConfig, idx: usize) -> String {
    pane.title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| format!("Pane {}", idx + 1))
}

/// The switcher of pane names, then the row of buttons that open the sheets.
pub(crate) fn show_phone_bar(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let wf = &mut ui_state.waveform_ui;
    if wf.panes.len() > 1 {
        let shown = wf.target_pane_index();
        let mut picked = None;
        egui::ScrollArea::horizontal()
            .id_salt("waveform_phone_panes")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (idx, pane) in wf.panes.iter().enumerate() {
                        let name = pane_name(pane, idx);
                        let font = egui::TextStyle::Button.resolve(ui.style());
                        let text_w = ui
                            .painter()
                            .layout_no_wrap(name.clone(), font, theme.text_primary)
                            .size()
                            .x;
                        let chip = ui.add_sized(
                            Vec2::new(text_w + 28.0, ROW - 4.0),
                            egui::SelectableLabel::new(shown == Some(idx), name),
                        );
                        layout.register_rect(format!("waveform.phone.pane.{idx}"), chip.rect);
                        if chip.clicked() {
                            picked = Some(idx);
                        }
                    }
                });
            });
        if let Some(idx) = picked {
            wf.select_pane(idx);
        }
    }

    let width = ui.available_width();
    let size = Vec2::new((width / 4.0).floor(), BAR);
    let open = wf.phone.sheet;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (sheet, icon, label) in [
            (PhoneWaveSheet::Signals, IconId::Waveform, "Signals"),
            (PhoneWaveSheet::Cursors, IconId::Cursors, "Cursors"),
            (PhoneWaveSheet::Measure, IconId::Ruler, "Measure"),
            (PhoneWaveSheet::More, IconId::LayoutGrid, "More"),
        ] {
            let on = open == Some(sheet)
                || (sheet == PhoneWaveSheet::More
                    && matches!(
                        open,
                        Some(
                            PhoneWaveSheet::Stats
                                | PhoneWaveSheet::Spectrum
                                | PhoneWaveSheet::Notes
                        )
                    ));
            let button = stacked_button(ui, size, icon, label, on, true, theme);
            layout.register_rect(format!("waveform.phone.{}", sheet.slug()), button.rect);
            if button.clicked() {
                ui_state.waveform_ui.phone.sheet = if on { None } else { Some(sheet) };
                ui_state.waveform_ui.phone.menu = None;
            }
        }
    });
}

/// The open sheet and the long-press menu, drawn above the viewer.
pub(crate) fn show_phone_sheets(
    ui_state: &mut LunarSchemUi,
    ui: &Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dataset: &WaveformDataset,
    plot: &Plot,
) {
    let bounds = sheet_bounds(ui_state, ui);
    if ui_state.waveform_ui.phone.menu.is_some() {
        show_menu_sheet(ui_state, ui, theme, layout, plot, bounds);
        return;
    }
    let Some(sheet) = ui_state.waveform_ui.phone.sheet else {
        return;
    };
    let id = Id::new("waveform_phone_sheet").with(sheet.slug());
    let initial = if sheet == PhoneWaveSheet::More {
        SheetStop::Full
    } else {
        SheetStop::Half
    };
    let mut next = Some(sheet);
    let shown = Sheet::new(id, bounds, sheet.title())
        .initial(initial)
        .backdrop(sheet == PhoneWaveSheet::More)
        .show(ui.ctx(), theme, |ui| {
            finger_spacing(ui);
            let width = ui.available_width();
            let height = ui.available_height();
            egui::ScrollArea::vertical()
                .id_salt(("waveform_phone_sheet_scroll", sheet.slug()))
                .auto_shrink([false, false])
                .show(ui, |ui| match sheet.tab() {
                    Some(tab) => {
                        // The signals scroll below their filter. The tables of the other tabs are only
                        // as wide as their text, so they get all the height they need, and the sheet
                        // scrolls them on its whole width.
                        let height = match tab {
                            WaveformSideTab::Signals => height,
                            _ => WHOLE_TABLE,
                        };
                        let top_left = ui.available_rect_before_wrap().min;
                        let room = Rect::from_min_size(top_left, Vec2::new(width, height));
                        ui.scope_builder(UiBuilder::new().max_rect(room), |ui| {
                            show_drawer_tab(
                                ui_state, ui, theme, layout, dataset, plot, tab, width, height,
                            );
                        });
                    }
                    None => next = show_more(ui_state, ui, theme, layout, dataset, plot),
                });
        });
    layout.register_rect(format!("waveform.phone.sheet.{}", sheet.slug()), shown.rect);
    layout.register_rect("waveform.phone.sheet.close", shown.close);
    if shown.closed {
        next = None;
    }
    if next != Some(sheet) {
        Sheet::forget(ui.ctx(), id);
    }
    ui_state.waveform_ui.phone.sheet = next;
}

/// Room for a finger between and inside the rows of a sheet.
fn finger_spacing(ui: &mut Ui) {
    let spacing = ui.spacing_mut();
    spacing.interact_size.y = ROW;
    spacing.button_padding = Vec2::new(10.0, 12.0);
    spacing.item_spacing.y = 6.0;
}

/// A full-width row with an icon and a label.
fn action_row(
    ui: &mut Ui,
    theme: &UiTheme,
    icon: IconId,
    label: &str,
    on: bool,
    enabled: bool,
) -> Response {
    let width = ui.available_width().max(160.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW), sense);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if on {
            painter.rect_filled(rect, 6.0, ui.visuals().selection.bg_fill);
        } else if enabled && (response.hovered() || response.is_pointer_button_down_on()) {
            painter.rect_filled(rect, 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let color = if enabled {
            theme.text_primary
        } else {
            theme.text_muted.gamma_multiply(0.7)
        };
        let icon_rect =
            Rect::from_center_size(rect.left_center() + Vec2::new(18.0, 0.0), Vec2::splat(18.0));
        paint_icon(painter, icon_rect, icon, color);
        painter.text(
            rect.left_center() + Vec2::new(40.0, 0.0),
            egui::Align2::LEFT_CENTER,
            label,
            egui::TextStyle::Button.resolve(ui.style()),
            color,
        );
    }
    response
}

/// The keyboard's actions and the toolbar's menus as rows. Returns the sheet to show next.
fn show_more(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dataset: &WaveformDataset,
    plot: &Plot,
) -> Option<PhoneWaveSheet> {
    let mut next = Some(PhoneWaveSheet::More);
    let mut row = |ui: &mut Ui, slug: &str, icon: IconId, label: &str, on: bool, enabled: bool| {
        let response = action_row(ui, theme, icon, label, on, enabled);
        layout.register_rect(format!("waveform.phone.more.{slug}"), response.rect);
        response.clicked()
    };
    let heading = |ui: &mut Ui, text: &str| {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(text).small().color(theme.text_muted));
    };

    heading(ui, "View");
    let wf = &mut ui_state.waveform_ui;
    if row(ui, "fit", IconId::Maximize, "Fit to data", false, true) {
        wf.reset_all_zoom();
        next = None;
    }
    let can_undo = wf.can_undo();
    if row(ui, "undo_zoom", IconId::Undo, "Undo", false, can_undo) {
        wf.undo();
    }
    let can_redo = wf.can_redo();
    if row(ui, "redo", IconId::Redo, "Redo", false, can_redo) {
        wf.redo();
    }
    let log_x = match wf.x_scale_override {
        Some(scale) => scale == ScaleMode::Log10,
        None => plot.default_x_scale == ScaleMode::Log10,
    };
    if row(ui, "log_x", IconId::Sliders, "Log X axis", log_x, true) {
        wf.push_undo_snapshot();
        wf.x_scale_override = Some(if log_x {
            ScaleMode::Linear
        } else {
            ScaleMode::Log10
        });
        wf.x_range = None;
    }
    heading(ui, "Traces and panes");
    if row(
        ui,
        "add_expr",
        IconId::Plus,
        "Add an expression",
        false,
        true,
    ) {
        let target = wf.target_pane_index();
        wf.axis_dialog = Some(AxisEditDialog::for_add_expr(target));
        next = None;
    }
    if row(
        ui,
        "add_pane",
        IconId::DockBottom,
        "Add a pane",
        false,
        true,
    ) {
        wf.add_empty_pane();
        next = None;
    }

    heading(ui, "Cursors");
    if row(
        ui,
        "cursors",
        IconId::Cursors,
        "Cursors",
        wf.cursors_enabled,
        true,
    ) {
        wf.cursors_enabled = !wf.cursors_enabled;
        if wf.cursors_enabled {
            wf.reset_cursors_to_plot(plot);
            wf.phone.next_is_b = false;
        }
    }
    let active = match wf.analysis.active_cursor {
        ActiveCursor::A => "A",
        ActiveCursor::B => "B",
    };
    let on = wf.cursors_enabled;
    if row(
        ui,
        "active_cursor",
        IconId::Cursors,
        &format!("Moving cursor {active}: tap for the other"),
        false,
        on,
    ) {
        wf.analysis.active_cursor = match wf.analysis.active_cursor {
            ActiveCursor::A => ActiveCursor::B,
            ActiveCursor::B => ActiveCursor::A,
        };
    }
    if row(
        ui,
        "nudge_back",
        IconId::ChevronLeft,
        "Step cursor back",
        false,
        on,
    ) {
        nudge_cursor(wf, plot, -1);
    }
    if row(
        ui,
        "nudge_forward",
        IconId::ChevronRight,
        "Step cursor forward",
        false,
        on,
    ) {
        nudge_cursor(wf, plot, 1);
    }
    if row(
        ui,
        "zoom_cursors",
        IconId::Maximize,
        "Zoom between A and B",
        false,
        on,
    ) {
        wf.zoom_to_cursors();
        next = None;
    }
    let y_on = wf.extras.y_cursors.is_some();
    if row(
        ui,
        "y_cursors",
        IconId::Cursors,
        "Horizontal Y cursors",
        y_on,
        true,
    ) {
        wf.toggle_y_cursors();
    }
    let snap = wf.analysis.snap;
    if row(
        ui,
        "snap",
        IconId::Cursors,
        &format!("Snap: {}", snap.label()),
        false,
        true,
    ) {
        let all = CursorSnap::all();
        let at = all.iter().position(|m| *m == snap).unwrap_or(0);
        wf.analysis.snap = all[(at + 1) % all.len()];
    }

    heading(ui, "Analysis");
    for (sheet, icon, label) in [
        (PhoneWaveSheet::Stats, IconId::Info, "Stats"),
        (PhoneWaveSheet::Spectrum, IconId::Spectrum, "Spectrum"),
        (PhoneWaveSheet::Notes, IconId::Note, "Notes"),
    ] {
        if row(ui, sheet.slug(), icon, label, false, true) {
            next = Some(sheet);
        }
    }
    let keep = wf.analysis.keep_reference;
    if row(
        ui,
        "keep_reference",
        IconId::Refresh,
        "Keep this run to compare",
        keep,
        true,
    ) {
        wf.analysis.keep_reference = !keep;
    }

    heading(ui, "Display");
    let wf = &mut ui_state.waveform_ui;
    if row(
        ui,
        "theme",
        IconId::Palette,
        &format!("Theme: {}", wf.theme_choice.label()),
        false,
        true,
    ) {
        let all = WaveformThemeChoice::all();
        let at = all.iter().position(|c| *c == wf.theme_choice).unwrap_or(0);
        wf.theme_choice = all[(at + 1) % all.len()];
    }
    for (slug, label, flag) in [
        ("grid", "Major grid", &mut wf.show_grid),
        ("minor_grid", "Minor grid", &mut wf.show_minor_grid),
        ("legend", "Legend", &mut wf.show_legend),
        ("overview", "Overview strip", &mut wf.analysis.show_overview),
        (
            "auto_line_styles",
            "Distinguish by line style",
            &mut wf.auto_line_styles,
        ),
        ("thick_traces", "Thick traces", &mut wf.thick_traces),
        ("large_targets", "Large hit targets", &mut wf.large_targets),
    ] {
        if row(ui, slug, IconId::Grid, label, *flag, true) {
            *flag = !*flag;
        }
    }

    heading(ui, "Export");
    if row(
        ui,
        "export_svg",
        IconId::Download,
        "Export SVG",
        false,
        true,
    ) {
        export_active_plot_svg(ui_state);
        next = None;
    }
    if row(
        ui,
        "export_png",
        IconId::Download,
        "Export PNG",
        false,
        true,
    ) {
        export_active_plot_png(ui_state);
        next = None;
    }
    if row(
        ui,
        "export_raw",
        IconId::Download,
        "Export .raw",
        false,
        true,
    ) {
        ui_state.request_export_raw();
        next = None;
    }
    if row(
        ui,
        "copy_csv",
        IconId::Duplicate,
        "Copy visible traces as CSV",
        false,
        has_visible_traces_csv(dataset, &ui_state.waveform_ui),
    ) {
        copy_visible_traces_csv(ui, dataset, &ui_state.waveform_ui);
        next = None;
    }
    next
}

/// The trace or pane menu a long press opened, as an action sheet.
fn show_menu_sheet(
    ui_state: &mut LunarSchemUi,
    ui: &Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    plot: &Plot,
    bounds: Rect,
) {
    let Some(zone) = ui_state.waveform_ui.phone.menu else {
        return;
    };
    let wf = &mut ui_state.waveform_ui;
    let title = match zone {
        ContextZone::TraceChip {
            pane_idx,
            trace_idx,
        } => wf
            .panes
            .get(pane_idx)
            .and_then(|p| p.traces.get(trace_idx))
            .map_or_else(|| "Trace".to_owned(), |t| t.display_name().to_owned()),
        ContextZone::XAxis => "X axis".to_owned(),
        ContextZone::LeftYAxis(_) | ContextZone::RightYAxis(_) => "Y axis".to_owned(),
        ContextZone::Pane(idx) => wf
            .panes
            .get(idx)
            .map_or_else(|| "Pane".to_owned(), |p| pane_name(p, idx)),
    };
    let id = Id::new("waveform_phone_menu");
    let mut done = false;
    let shown = Sheet::new(id, bounds, &title)
        .backdrop(true)
        .show(ui.ctx(), theme, |ui| {
            finger_spacing(ui);
            egui::ScrollArea::vertical()
                .id_salt("waveform_phone_menu_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| match zone {
                    ContextZone::TraceChip {
                        pane_idx,
                        trace_idx,
                    } => done = trace_actions(wf, ui, theme, layout, pane_idx, trace_idx),
                    other => show_waveform_context_menu(ui, wf, plot, other),
                });
        });
    layout.register_rect("waveform.phone.menu", shown.rect);
    layout.register_rect("waveform.phone.menu.close", shown.close);
    if shown.closed || done || wf.axis_dialog.is_some() {
        Sheet::forget(ui.ctx(), id);
        wf.phone.menu = None;
    }
}

/// A trace's actions: colour, cursors, visibility, its expression, its pane and removal.
/// Returns `true` once one was taken.
fn trace_actions(
    wf: &mut WaveformUiState,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    pane_idx: usize,
    trace_idx: usize,
) -> bool {
    let Some(trace) = wf
        .panes
        .get(pane_idx)
        .and_then(|p| p.traces.get(trace_idx))
        .cloned()
    else {
        return true;
    };
    let mut done = false;

    ui.label(
        egui::RichText::new("Colour")
            .small()
            .color(theme.text_muted),
    );
    ui.horizontal_wrapped(|ui| {
        let palette = PlotTheme::HighContrastDark.palette().trace_colors;
        for (n, c) in palette.into_iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(ROW), Sense::click());
            let selected = trace.color == Some(c);
            ui.painter().rect(
                rect.shrink(4.0),
                CornerRadius::same(8),
                Color32::from_rgb(c.r, c.g, c.b), // ui-components: allow: trace colour swatch
                Stroke::new(
                    if selected { 3.0_f32 } else { 1.0_f32 },
                    if selected {
                        ui.visuals().strong_text_color()
                    } else {
                        ui.visuals().widgets.noninteractive.bg_stroke.color
                    },
                ),
                StrokeKind::Inside,
            );
            layout.register_rect(format!("waveform.phone.menu.colour.{n}"), rect);
            if response.clicked()
                && let Some(tr) = wf
                    .panes
                    .get_mut(pane_idx)
                    .and_then(|p| p.traces.get_mut(trace_idx))
            {
                tr.color = Some(c);
                done = true;
            }
        }
    });
    let mut row = |ui: &mut Ui, slug: &str, icon: IconId, label: &str| {
        let response = action_row(ui, theme, icon, label, false, true);
        layout.register_rect(format!("waveform.phone.menu.{slug}"), response.rect);
        response.clicked()
    };
    if trace.color.is_some() && row(ui, "auto_colour", IconId::Palette, "Theme colour") {
        if let Some(tr) = wf
            .panes
            .get_mut(pane_idx)
            .and_then(|p| p.traces.get_mut(trace_idx))
        {
            tr.color = None;
        }
        done = true;
    }
    if row(ui, "cursor_a", IconId::Cursors, "Attach cursor A") {
        wf.attach_cursor("A", &trace.expr);
        done = true;
    }
    if row(ui, "cursor_b", IconId::Cursors, "Attach cursor B") {
        wf.attach_cursor("B", &trace.expr);
        done = true;
    }
    let (icon, label) = if trace.visible {
        (IconId::EyeOff, "Hide trace")
    } else {
        (IconId::Eye, "Show trace")
    };
    if row(ui, "visible", icon, label) {
        if let Some(tr) = wf
            .panes
            .get_mut(pane_idx)
            .and_then(|p| p.traces.get_mut(trace_idx))
        {
            tr.visible = !tr.visible;
        }
        done = true;
    }
    if row(ui, "edit", IconId::Text, "Edit expression or label") {
        wf.axis_dialog = Some(AxisEditDialog::for_edit_trace(pane_idx, trace_idx, &trace));
        done = true;
    }

    ui.add_space(4.0);
    ui.label(
        egui::RichText::new("Move to pane")
            .small()
            .color(theme.text_muted),
    );
    if row(ui, "move.new", IconId::DockBottom, "A new pane") {
        wf.remove_trace(pane_idx, trace_idx);
        wf.panes
            .push(WaveformPaneConfig::with_traces(vec![trace.clone()]));
        wf.select_pane(wf.panes.len() - 1);
        done = true;
    }
    let names: Vec<(usize, String)> = wf
        .panes
        .iter()
        .enumerate()
        .filter(|(idx, _)| *idx != pane_idx)
        .map(|(idx, p)| (idx, pane_name(p, idx)))
        .collect();
    for (target, name) in names {
        if row(ui, &format!("move.{target}"), IconId::Waveform, &name) {
            if let Some(pane) = wf.panes.get_mut(target) {
                pane.traces.push(trace.clone());
            }
            wf.remove_trace(pane_idx, trace_idx);
            done = true;
        }
    }

    ui.add_space(4.0);
    let remove = action_row(ui, theme, IconId::Trash, "Remove trace", false, true);
    layout.register_rect("waveform.phone.menu.remove", remove.rect);
    if remove.clicked() {
        wf.remove_trace(pane_idx, trace_idx);
        done = true;
    }
    done
}
