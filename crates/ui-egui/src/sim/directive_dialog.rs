// SPDX-License-Identifier: GPL-3.0-or-later
//! Dedicated popup dialog / mobile sheet for editing Simulation Commands
//! (Transient, AC, DC Sweep, DC Operating Point, Noise) and multi-line SPICE
//! Directives (free text).

use egui::{Align, Context, Id, Layout, Pos2, Rect, RichText, TextEdit, Ui};
use lunarschem_core::{Document, Point};
use lunarschem_sim::{AcSweepKind, AnalysisMode, validate_deck_safety};
use serde_json::json;

use crate::app::{LunarSchemUi, ShellLayoutSnapshot};
use crate::components::dialog::{Dialog, DialogButton, DialogOutcome};
use crate::components::overlay::Overlay;
use crate::components::segmented::Segmented;
use crate::components::select::Select;
use crate::components::sheet::{Sheet, SheetStop};
use crate::shell::phone::{is_phone, keep_focused_field_in_view};
use crate::style::icons::{IconId, icon_button};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, panel_title, section_heading};

use super::analysis::{
    AnalysisKind, AnalysisSpec, DirectiveDialogState, DirectiveDialogTab, analyze_tran_warnings,
    detect_schematic_analysis, format_directive_text, is_directive_text_instance,
    list_schematic_sources, parse_directive_text,
};
use crate::components::text_access::AcceptSetValue;

enum Action {
    Keep(Box<DirectiveDialogState>),
    Cancel,
    Save { text: String, run_after: bool },
}

const SNIPPETS: &[(&str, &str)] = &[
    (".tran", ".tran 10u 5m"),
    (".ac", ".ac dec 20 1 10Meg"),
    (".dc", ".dc V1 0 5 0.1"),
    (".op", ".op"),
    (".param", ".param Rval=1k"),
    (".model", ".model DMOD D(IS=1e-14 N=1)"),
    (".ic", ".ic V(out)=0"),
    (".temp", ".temp 27"),
    (".meas", ".meas tran vmax MAX v(out)"),
    (".include", ".include models.lib"),
];

impl LunarSchemUi {
    /// Open the Simulation Command / SPICE Directive popup for `target_instance`,
    /// or for the active schematic analysis directive (or a blank command if none).
    pub fn open_directive_dialog(&mut self, target_instance: Option<usize>) {
        if self.session.document.as_schematic().is_none() {
            self.report_error("SPICE directives are only supported on schematics.".to_owned());
            return;
        }
        let resolver = self.session.resolver();
        let sources = list_schematic_sources(&self.session.document, &resolver);
        let default_src = sources.first().map(String::as_str).unwrap_or("V1");
        let resolved = target_instance.or_else(|| {
            detect_schematic_analysis(&self.session.document, &resolver).map(|d| d.instance_idx)
        });
        let raw = resolved
            .and_then(|idx| {
                self.session
                    .document
                    .as_schematic()
                    .and_then(|s| s.instances.get(idx))
                    .and_then(|inst| inst.props.get("value"))
                    .map(str::to_owned)
            })
            .unwrap_or_default();

        self.directive_dialog = Some(DirectiveDialogState::from_raw(resolved, &raw, default_src));
    }

    pub(crate) fn open_directive_dialog_with_suggestion(&mut self, spec: AnalysisSpec) {
        let resolver = self.session.resolver();
        let sources = list_schematic_sources(&self.session.document, &resolver);
        let default_src = sources.first().map(String::as_str).unwrap_or("V1");
        let target =
            detect_schematic_analysis(&self.session.document, &resolver).map(|d| d.instance_idx);
        self.directive_dialog = Some(DirectiveDialogState::from_suggestion(
            target,
            spec,
            default_src,
        ));
    }
}

/// Draw the blocking Simulation Command / SPICE Directive popup or mobile sheet.
pub(crate) fn show_directive_dialog(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(mut dialog) = ui_state.directive_dialog.clone() else {
        return;
    };
    let enter = std::mem::take(&mut ui_state.dialog_enter);
    let resolver = ui_state.session.resolver();
    let schematic_sources = list_schematic_sources(&ui_state.session.document, &resolver);
    let phone = is_phone(ctx);
    let screen = ctx.screen_rect();
    let top = layout.canvas_rect.map_or(screen.top(), |r| r.top());
    let bottom = (screen.bottom() - ui_state.keyboard_inset).max(top + 180.0);
    let sheet_bounds = Rect::from_min_max(
        Pos2::new(screen.left(), top),
        Pos2::new(screen.right(), bottom),
    );

    let title = if dialog.target_instance.is_some() {
        "Edit Simulation Command / SPICE Directive"
    } else {
        "Add Simulation Command / SPICE Directive"
    };

    let mut action: Option<Action> = None;
    let mut render_body = |ui: &mut Ui, max_w: f32, max_scroll_h: f32, close_btn: bool| {
        let mut close_clicked = false;
        if close_btn {
            ui.horizontal(|ui| {
                ui.label(panel_title(title, theme));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close =
                        icon_button(ui, IconId::Close, "Close [Esc]", theme.text_muted, true);
                    if close.clicked() {
                        close_clicked = true;
                    }
                    layout.register_rect("modal.directive.close", close.rect);
                });
            });
            ui.separator();
        }

        let prev_tab = dialog.tab;
        let tabs = Segmented::new(Some(dialog.tab))
            .single_line()
            .options([
                (DirectiveDialogTab::SimCommand, "Simulation Command"),
                (
                    DirectiveDialogTab::SpiceDirective,
                    "SPICE Directive (Free Text)",
                ),
            ])
            .show(ui, theme);
        if let Some(picked) = tabs.picked
            && picked != prev_tab
        {
            match picked {
                DirectiveDialogTab::SpiceDirective => {
                    dialog.free_text = format_directive_text(&dialog.spec);
                }
                DirectiveDialogTab::SimCommand => {
                    dialog.spec = parse_directive_text(&dialog.free_text);
                    dialog.show_extra_lines = !dialog.spec.extra_lines.trim().is_empty();
                }
            }
            dialog.tab = picked;
            dialog.error = None;
        }
        for (tab, resp) in &tabs.options {
            layout.register_rect(
                format!("modal.directive.tab.{tab:?}").to_ascii_lowercase(),
                resp.rect,
            );
        }
        ui.add_space(6.0);

        egui::ScrollArea::vertical()
            .id_salt("directive_dialog_scroll")
            .max_height(max_scroll_h)
            .auto_shrink([false, !phone])
            .show(ui, |ui| {
                let body_w = ui.available_width().min(max_w).max(160.0);
                match dialog.tab {
                    DirectiveDialogTab::SimCommand => {
                        show_sim_command_tab(
                            ui_state,
                            ui,
                            theme,
                            layout,
                            &mut dialog,
                            &schematic_sources,
                            &resolver,
                            body_w,
                        );
                    }
                    DirectiveDialogTab::SpiceDirective => {
                        show_free_text_tab(ui, theme, layout, &mut dialog, body_w);
                    }
                }
                if phone {
                    let visible = ui.clip_rect();
                    keep_focused_field_in_view(ui, visible);
                }
            });

        ui.add_space(6.0);
        let candidate_text = match dialog.tab {
            DirectiveDialogTab::SimCommand => format_directive_text(&dialog.spec),
            DirectiveDialogTab::SpiceDirective => dialog.free_text.trim().to_owned(),
        };
        let validation_err = validate_candidate(&candidate_text);
        let submit_enter = enter && validation_err.is_none();
        let outcome = Dialog::new(
            DialogButton::id("Save to Schematic", "modal.directive.save"),
            DialogButton::id("Cancel", "modal.directive.cancel"),
        )
        .extra(DialogButton::id("Save & Run", "modal.directive.save_run"))
        .error(dialog.error.as_deref().or(validation_err.as_deref()))
        .enter(submit_enter)
        .show_in_ui(ui, theme, layout);

        if close_clicked {
            action = Some(Action::Cancel);
            return;
        }
        action = Some(match outcome {
            Some(DialogOutcome::Primary) => {
                if let Some(err) = validate_candidate(&candidate_text) {
                    dialog.error = Some(err);
                    Action::Keep(Box::new(dialog.clone()))
                } else {
                    Action::Save {
                        text: candidate_text,
                        run_after: false,
                    }
                }
            }
            Some(DialogOutcome::Extra) => {
                if let Some(err) = validate_candidate(&candidate_text) {
                    dialog.error = Some(err);
                    Action::Keep(Box::new(dialog.clone()))
                } else {
                    Action::Save {
                        text: candidate_text,
                        run_after: true,
                    }
                }
            }
            Some(DialogOutcome::Cancel) => Action::Cancel,
            None => Action::Keep(Box::new(dialog.clone())),
        });
    };

    if phone {
        let shown = Sheet::new(Id::new("directive_dialog_sheet"), sheet_bounds, title)
            .initial(SheetStop::Full)
            .backdrop(true)
            .show(ctx, theme, |ui| {
                let avail_w = ui.available_width();
                let max_h = (sheet_bounds.height() - 150.0).max(160.0);
                render_body(ui, avail_w, max_h, false);
            });
        layout.register_rect("modal.directive.panel", shown.rect);
        if shown.closed {
            action = Some(Action::Cancel);
        }
    } else {
        let max_w = (screen.width() - 48.0).clamp(280.0, 520.0);
        let max_scroll_h = (screen.height() - 180.0).clamp(180.0, 560.0);
        let shown = Overlay::centred(Id::new("directive_dialog_modal"), screen)
            .backdrop(true)
            .show(ctx, theme, |ui| {
                ui.set_min_width(max_w.min(400.0));
                ui.set_max_width(max_w);
                render_body(ui, max_w, max_scroll_h, true);
            });
        layout.register_rect("modal.directive.panel", shown.rect);
    }

    match action {
        Some(Action::Keep(next)) => ui_state.directive_dialog = Some(*next),
        Some(Action::Cancel) => ui_state.directive_dialog = None,
        Some(Action::Save { text, run_after }) => {
            ui_state.directive_dialog = None;
            apply_saved_directive(ui_state, dialog.target_instance, &text, run_after);
        }
        None => {}
    }
    ctx.request_repaint();
}

#[allow(clippy::too_many_arguments)]
fn show_sim_command_tab(
    ui_state: &LunarSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dialog: &mut DirectiveDialogState,
    sources: &[String],
    resolver: &dyn lunarschem_core::SymbolResolver,
    body_w: f32,
) {
    let kinds = Segmented::new(Some(dialog.spec.kind))
        .options(AnalysisKind::ALL.map(|k| (k, k.label())))
        .show(ui, theme);
    if let Some(kind) = kinds.picked {
        dialog.spec.kind = kind;
    }
    for (k, resp) in &kinds.options {
        layout.register_rect(
            format!("modal.directive.kind.{k:?}").to_ascii_lowercase(),
            resp.rect,
        );
    }
    ui.add_space(6.0);

    let margin_x =
        f32::from(crate::style::INPUT_MARGIN.left + crate::style::INPUT_MARGIN.right) + 4.0;
    let cols = if body_w >= 340.0 { 2 } else { 1 };
    let gap = ui.spacing().item_spacing.x.max(8.0);
    let col_w = ((body_w - gap * (cols as f32 - 1.0)) / cols as f32).max(110.0);
    let edit_w = (col_w - margin_x).max(60.0);

    match dialog.spec.kind {
        AnalysisKind::Tran => {
            ui.horizontal_wrapped(|ui| {
                ui.label(muted_caption("Quick Stop:", theme));
                for (label, stop, max_step) in [
                    ("200 ns", "200n", "1n"),
                    ("10 us", "10u", "50n"),
                    ("5 ms", "5m", "20u"),
                    ("100 ms", "100m", "200u"),
                    ("1 s", "1s", "250u"),
                ] {
                    let btn = ui.small_button(label);
                    layout.register_rect(format!("modal.directive.quick.{stop}"), btn.rect);
                    if btn.clicked() {
                        dialog.spec.tran.stop = stop.to_owned();
                        dialog.spec.tran.max_step = max_step.to_owned();
                        dialog.spec.tran.step.clear();
                    }
                }
            });
            ui.add_space(4.0);
            let tstep_hint = format!(
                "auto ({})",
                super::analysis::resolved_tran_step(&dialog.spec.tran)
            );
            param_grid(
                ui,
                theme,
                cols,
                col_w,
                edit_w,
                &mut [
                    ("Stop Time (e.g. 5m, 1s)", &mut dialog.spec.tran.stop, "5m"),
                    (
                        "Max Timestep TMAX (opt)",
                        &mut dialog.spec.tran.max_step,
                        "auto",
                    ),
                    (
                        "Start Saving TSTART (opt)",
                        &mut dialog.spec.tran.start,
                        "0",
                    ),
                    (
                        "Print Step TSTEP (opt)",
                        &mut dialog.spec.tran.step,
                        tstep_hint.as_str(),
                    ),
                ],
            );
            ui.checkbox(
                &mut dialog.spec.tran.uic,
                "Skip initial operating point solution (UIC)",
            );

            let warnings =
                analyze_tran_warnings(&dialog.spec.tran, &ui_state.session.document, resolver);
            for warn in warnings {
                ui.add(egui::Label::new(RichText::new(warn).small().color(theme.warning)).wrap());
            }
        }
        AnalysisKind::Ac => {
            ui.horizontal_wrapped(|ui| {
                ui.label(muted_caption("Presets:", theme));
                for (label, f0, f1) in [
                    ("Audio 20Hz-20kHz", "20", "20k"),
                    ("1Hz-10MHz", "1", "10Meg"),
                    ("100Hz-1GHz", "100", "1G"),
                ] {
                    if ui.small_button(label).clicked() {
                        dialog.spec.ac.f_start = f0.to_owned();
                        dialog.spec.ac.f_stop = f1.to_owned();
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(muted_caption("Type of Sweep:", theme));
                let sweep = Segmented::new(Some(dialog.spec.ac.sweep))
                    .single_line()
                    .options([
                        (AcSweepKind::Dec, "Decade"),
                        (AcSweepKind::Oct, "Octave"),
                        (AcSweepKind::Lin, "Linear"),
                    ])
                    .show(ui, theme);
                if let Some(s) = sweep.picked {
                    dialog.spec.ac.sweep = s;
                }
            });
            ui.add_space(4.0);
            param_grid(
                ui,
                theme,
                cols,
                col_w,
                edit_w,
                &mut [
                    ("Points per Decade/Oct", &mut dialog.spec.ac.points, "20"),
                    ("Start Frequency (Hz)", &mut dialog.spec.ac.f_start, "1"),
                    ("Stop Frequency (Hz)", &mut dialog.spec.ac.f_stop, "10Meg"),
                ],
            );
        }
        AnalysisKind::Dc => {
            if !sources.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(muted_caption("Schematic Source:", theme));
                    let mut picked = dialog.spec.dc.source.clone();
                    let mut sel = Select::new("modal_dc_source_pick", &mut picked).width(140.0);
                    for name in sources {
                        sel = sel.option(name.clone(), name.clone());
                    }
                    if sel.show(ui).changed {
                        dialog.spec.dc.source = picked;
                    }
                });
                ui.add_space(4.0);
            }
            param_grid(
                ui,
                theme,
                cols,
                col_w,
                edit_w,
                &mut [
                    ("1st Source Name", &mut dialog.spec.dc.source, "V1"),
                    ("Start Value", &mut dialog.spec.dc.start, "0"),
                    ("Stop Value", &mut dialog.spec.dc.stop, "5"),
                    ("Increment", &mut dialog.spec.dc.step, "0.1"),
                ],
            );
            ui.add_space(4.0);
            ui.label(muted_caption("2nd Nested Source (optional):", theme));
            param_grid(
                ui,
                theme,
                cols,
                col_w,
                edit_w,
                &mut [
                    ("2nd Source Name", &mut dialog.spec.dc.source2, "(none)"),
                    ("Start", &mut dialog.spec.dc.start2, ""),
                    ("Stop", &mut dialog.spec.dc.stop2, ""),
                    ("Increment", &mut dialog.spec.dc.step2, ""),
                ],
            );
        }
        AnalysisKind::Op => {
            ui.add(
                egui::Label::new(
                    muted_caption(
                        "Find the DC operating point (`.op`) and display DC node voltage badges directly on the schematic.",
                        theme,
                    ),
                )
                .wrap(),
            );
        }
        AnalysisKind::Noise => {
            if !sources.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(muted_caption("Input Source:", theme));
                    let mut picked = dialog.spec.noise.input_src.clone();
                    let mut sel = Select::new("modal_noise_source_pick", &mut picked).width(140.0);
                    for name in sources {
                        sel = sel.option(name.clone(), name.clone());
                    }
                    if sel.show(ui).changed {
                        dialog.spec.noise.input_src = picked;
                    }
                });
                ui.add_space(4.0);
            }
            param_grid(
                ui,
                theme,
                cols,
                col_w,
                edit_w,
                &mut [
                    ("Output Node", &mut dialog.spec.noise.output, "out"),
                    ("Ref Node (opt)", &mut dialog.spec.noise.ref_node, "0"),
                    ("Input Source", &mut dialog.spec.noise.input_src, "V1"),
                    ("Points", &mut dialog.spec.noise.points, "20"),
                    ("Start Freq (Hz)", &mut dialog.spec.noise.f_start, "1"),
                    ("Stop Freq (Hz)", &mut dialog.spec.noise.f_stop, "10Meg"),
                ],
            );
        }
    }

    ui.add_space(6.0);
    let extra_label = if dialog.show_extra_lines {
        "Hide Additional SPICE Lines"
    } else {
        "+ Additional SPICE Lines (.model / .param / .ic...)"
    };
    if ui.small_button(extra_label).clicked() {
        dialog.show_extra_lines = !dialog.show_extra_lines;
    }
    dialog.multiline_focused = false;
    if dialog.show_extra_lines {
        let resp = ui.add(
            TextEdit::multiline(&mut dialog.spec.extra_lines)
                .margin(crate::style::INPUT_MARGIN)
                .desired_rows(3)
                .desired_width((body_w - margin_x).max(120.0))
                .code_editor(),
        );
        dialog.multiline_focused = resp.has_focus();
        resp.accept_set_value(ui, &mut dialog.spec.extra_lines);
    }

    ui.add_space(6.0);
    let preview = format_directive_text(&dialog.spec);
    ui.label(section_heading("Preview", theme));
    ui.add(
        egui::Label::new(
            RichText::new(preview)
                .monospace()
                .small()
                .color(theme.text_primary),
        )
        .wrap(),
    );
}

fn show_free_text_tab(
    ui: &mut Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    dialog: &mut DirectiveDialogState,
    body_w: f32,
) {
    ui.add(
        egui::Label::new(
            muted_caption(
                "Enter one SPICE directive per line (`.tran`, `.param`, `.model`, `.ic`, `.temp`, `.meas`, `.include`).",
                theme,
            ),
        )
        .wrap(),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for &(label, snippet) in SNIPPETS {
            if ui.small_button(label).on_hover_text(snippet).clicked() {
                if !dialog.free_text.is_empty() && !dialog.free_text.ends_with('\n') {
                    dialog.free_text.push('\n');
                }
                dialog.free_text.push_str(snippet);
            }
        }
    });
    ui.add_space(4.0);
    let margin_x =
        f32::from(crate::style::INPUT_MARGIN.left + crate::style::INPUT_MARGIN.right) + 4.0;
    let editor = ui
        .add(
            TextEdit::multiline(&mut dialog.free_text)
                .margin(crate::style::INPUT_MARGIN)
                .desired_rows(6)
                .desired_width((body_w - margin_x).max(140.0))
                .hint_text(".tran 10u 5m\n.param Rload=1k")
                .code_editor(),
        )
        .accept_set_value(ui, &mut dialog.free_text);
    layout.register_rect("modal.directive.free_text", editor.rect);
}

fn param_grid(
    ui: &mut Ui,
    theme: &UiTheme,
    cols: usize,
    col_w: f32,
    edit_w: f32,
    fields: &mut [(&str, &mut String, &str)],
) {
    for row in fields.chunks_mut(cols) {
        ui.horizontal(|ui| {
            for (label, value, hint) in row.iter_mut() {
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.label(RichText::new(*label).small().color(theme.text_muted));
                    ui.add(
                        TextEdit::singleline(*value)
                            .margin(crate::style::INPUT_MARGIN)
                            .hint_text(*hint)
                            .desired_width(edit_w),
                    )
                    .accept_set_value(ui, *value);
                });
            }
        });
    }
}

fn validate_candidate(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some("Enter a simulation command or SPICE directive.".to_owned());
    }
    if let Err(err) = validate_deck_safety(trimmed) {
        return Some(err.to_string());
    }
    None
}

fn apply_saved_directive(
    ui_state: &mut LunarSchemUi,
    target_instance: Option<usize>,
    text: &str,
    run_after: bool,
) {
    let resolver = ui_state.session.resolver();
    let existing = target_instance.filter(|&idx| {
        ui_state
            .session
            .document
            .as_schematic()
            .and_then(|s| s.instances.get(idx))
            .is_some_and(|inst| is_directive_text_instance(inst, &resolver))
    });

    let res = if let Some(idx) = existing {
        ui_state.session.execute(
            "sch.prop.set",
            &json!({
                "target": { "kind": "instance", "index": idx },
                "key": "value",
                "value": text,
            }),
        )
    } else {
        let pos = default_directive_position(ui_state);
        ui_state.session.execute(
            "sch.instance.place",
            &json!({
                "symbol": "devices/code_shown.sym",
                "pos": [pos.x, pos.y],
                "props": { "value": text },
            }),
        )
    };

    match res {
        Ok(_) => {
            ui_state.sync_from_revision();
            // Schematic SPICE directives always win cleanly once saved.
            if ui_state.sim_ui.mode != AnalysisMode::Auto {
                ui_state.sim_ui.mode = AnalysisMode::Auto;
                let _ = ui_state.apply_sim_config_drafts();
            }
            if run_after {
                ui_state.trigger_run_sim_direct();
            }
        }
        Err(err) => ui_state.report_error(err.to_string()),
    }
}

fn default_directive_position(ui_state: &mut LunarSchemUi) -> Point {
    let indexed = ui_state.current_indexed_scene();
    if let Some(bounds) = indexed.scene.bounds {
        let x = ((bounds.min.x / 10.0).round() * 10.0).clamp(-800.0, 800.0);
        let y = (((bounds.min.y - 40.0) / 10.0).round() * 10.0).clamp(-800.0, 800.0);
        return Point::new(x, y);
    }
    if let Document::Schematic(_) = &ui_state.session.document {
        return Point::new(-140.0, -120.0);
    }
    Point::new(0.0, 0.0)
}

trait DialogFooterCompat<'a> {
    fn show_in_ui(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        layout: &mut ShellLayoutSnapshot,
    ) -> Option<DialogOutcome>;
}

impl<'a> DialogFooterCompat<'a> for Dialog<'a> {
    fn show_in_ui(
        self,
        ui: &mut Ui,
        theme: &UiTheme,
        layout: &mut ShellLayoutSnapshot,
    ) -> Option<DialogOutcome> {
        self.footer(ui, theme, layout)
    }
}
