// SPDX-License-Identifier: GPL-3.0-or-later
//! Inline **Pending Proposals** structural diff review cards for the Assistant Panel (ADR 0007).
//!
//! Renders each staged [`StagedProposal`] from `Session::proposals()` with a
//! compact `diff_summary`, itemized added/removed/modified instances, wires,
//! pins, and document properties, stale/sheet-mismatch badges, and one-click
//! `Approve` / `Force Apply` / `Reject` actions.

use egui::{Align, Color32, Layout, RichText};
use lunarschem_engine::{DocumentDiff, LayoutMatch, PropChange, SourceChange, StagedProposal};

use crate::app::LunarSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::style::theme::UiTheme;
use crate::style::typography::section_heading;

const MAX_DIFF_LINES: usize = 12;
/// How high the changes of a source get before they scroll.
const SOURCE_CHANGE_HEIGHT: f32 = 260.0;

enum ProposalAction {
    Approve { id: u64, force: bool },
    Reject { id: u64 },
}

/// Render all pending staged AI proposals with inline structural diff cards.
pub(crate) fn show_pending_proposals(
    ui_state: &mut LunarSchemUi,
    ui: &mut egui::Ui,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if ui_state.session.proposals().is_empty() {
        return;
    }

    let doc_rev = ui_state.session.document_revision();
    let hier_path = ui_state.session.hier_path();
    let proposals: Vec<StagedProposal> = ui_state.session.proposals().iter().cloned().collect();

    ui.label(section_heading(
        format!("Pending Proposals ({})", proposals.len()),
        theme,
    ));
    layout.register("ai.proposals.list");

    let mut action: Option<ProposalAction> = None;
    for prop in &proposals {
        let of_sheet = !prop.only_sources();
        let sheet_mismatch = of_sheet && prop.base_hier_path != hier_path;
        let rev_stale = of_sheet && prop.base_document_revision != doc_rev;
        let source_changed = !ui_state.session.sources_as_staged(prop);
        let layout_match = ui_state.session.layout_state(prop);
        // Another sheet or layout is in front, so there is nothing to apply it to.
        let elsewhere = sheet_mismatch || layout_match == LayoutMatch::Other;
        let outdated = rev_stale || layout_match == LayoutMatch::Changed || source_changed;
        let stale = elsewhere || outdated;

        egui::Frame::NONE
            .fill(theme.surface_elevated)
            .stroke(egui::Stroke::new(
                1.0_f32,
                if stale {
                    theme.danger
                } else {
                    theme.border_active
                },
            ))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("#{} {}", prop.id, prop.label)).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{} step(s)", prop.commands.len()))
                                .small()
                                .color(theme.text_muted),
                        );
                    });
                });
                layout.register(format!("ai.proposal.card.{}", prop.id));

                ui.label(
                    RichText::new(prop.change_summary())
                        .small()
                        .color(theme.text_primary),
                );
                if let Some(summary) = &prop.summary {
                    ui.label(RichText::new(summary).small().color(theme.text_muted));
                }

                if sheet_mismatch {
                    ui.label(
                        RichText::new(format!(
                            "Stale: staged on sheet `{}` (switch back to apply)",
                            prop.base_hier_path
                        ))
                        .small()
                        .color(theme.danger),
                    );
                    layout.register(format!("ai.proposal.stale.{}", prop.id));
                } else if let (LayoutMatch::Other, Some(own)) = (layout_match, &prop.layout) {
                    let text = format!("For the layout {}: open its tab to apply", own.name);
                    ui.label(RichText::new(text).small().color(theme.danger));
                    layout.register(format!("ai.proposal.stale.{}", prop.id));
                } else if layout_match == LayoutMatch::Changed {
                    let text = "Stale: layout changed since staging";
                    ui.label(RichText::new(text).small().color(theme.danger));
                    layout.register(format!("ai.proposal.stale.{}", prop.id));
                } else if source_changed {
                    let text = "Stale: a source changed since staging";
                    ui.label(RichText::new(text).small().color(theme.danger));
                    layout.register(format!("ai.proposal.stale.{}", prop.id));
                } else if rev_stale {
                    ui.label(
                        RichText::new("Stale: schematic changed since staging")
                            .small()
                            .color(theme.danger),
                    );
                    layout.register(format!("ai.proposal.stale.{}", prop.id));
                }

                show_diff_details(ui, &prop.diff, theme);
                for change in &prop.sources {
                    if prop.sources.len() > 1 {
                        ui.label(RichText::new(change.summary()).small().strong());
                    }
                    show_source_change(ui, (prop.id, change), theme);
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let approve_label = if outdated && !elsewhere {
                        "Force Apply"
                    } else {
                        "Approve"
                    };
                    let approve_resp = ui
                        .add_enabled(!elsewhere, egui::Button::new(approve_label))
                        .on_disabled_hover_text("Return to the sheet or layout it is for");
                    if approve_resp.clicked() {
                        action = Some(ProposalAction::Approve {
                            id: prop.id,
                            force: outdated,
                        });
                    }
                    layout.register_rect(
                        format!("ai.proposal.approve.{}", prop.id),
                        approve_resp.rect,
                    );

                    let reject_resp = ui.button("Reject");
                    if reject_resp.clicked() {
                        action = Some(ProposalAction::Reject { id: prop.id });
                    }
                    layout
                        .register_rect(format!("ai.proposal.reject.{}", prop.id), reject_resp.rect);
                });
            });
        ui.add_space(6.0);
    }

    match action {
        Some(ProposalAction::Approve { id, force }) => {
            let _ = ui_state.approve_proposal(id, force);
        }
        Some(ProposalAction::Reject { id }) => {
            let _ = ui_state.reject_proposal(id);
        }
        None => {}
    }
}

fn show_diff_details(ui: &mut egui::Ui, diff: &DocumentDiff, theme: &UiTheme) {
    let lines = format_diff_lines(diff, theme.success, theme.accent, theme.danger);
    for (color, text) in lines.iter().take(MAX_DIFF_LINES) {
        ui.label(RichText::new(text).monospace().small().color(*color));
    }
    if lines.len() > MAX_DIFF_LINES {
        ui.label(
            RichText::new(format!(
                "... and {} more change(s)",
                lines.len() - MAX_DIFF_LINES
            ))
            .small()
            .color(theme.text_muted),
        );
    }
}

/// The changed lines of one source, all of them: they are what the user says yes to.
fn show_source_change(ui: &mut egui::Ui, (id, change): (u64, &SourceChange), theme: &UiTheme) {
    egui::ScrollArea::both()
        .id_salt(("ai.proposal.source", id, &change.path))
        .max_height(SOURCE_CHANGE_HEIGHT)
        .show(ui, |ui| {
            for line in &change.lines {
                let color = match line.chars().next() {
                    Some('+') => theme.success,
                    Some('-') => theme.danger,
                    _ => theme.text_muted,
                };
                let text = RichText::new(line).monospace().small().color(color);
                ui.add(egui::Label::new(text).extend());
            }
        });
}

/// Format structured [`DocumentDiff`] entries into color-tagged single-line strings.
pub(crate) fn format_diff_lines(
    diff: &DocumentDiff,
    added_color: Color32,
    modified_color: Color32,
    removed_color: Color32,
) -> Vec<(Color32, String)> {
    let mut lines = Vec::new();

    for inst in &diff.added_instances {
        let name = inst.name.as_deref().unwrap_or("<unnamed>");
        lines.push((
            added_color,
            format!(
                "+ inst {name} ({}) @ ({:.0}, {:.0})",
                inst.symbol, inst.pos.x, inst.pos.y
            ),
        ));
    }
    for inst in &diff.removed_instances {
        let name = inst.name.as_deref().unwrap_or("<unnamed>");
        lines.push((removed_color, format!("- inst {name} ({})", inst.symbol)));
    }
    for inst in &diff.modified_instances {
        let name = inst.name.as_deref().unwrap_or("<unnamed>");
        let mut details = Vec::new();
        if let Some((a, b)) = inst.moved {
            details.push(format!(
                "move ({:.0},{:.0})->({:.0},{:.0})",
                a.x, a.y, b.x, b.y
            ));
        }
        if let Some((a, b)) = inst.rotated {
            details.push(format!("rot {a}->{b}"));
        }
        if let Some((a, b)) = inst.flipped {
            details.push(format!("flip {a}->{b}"));
        }
        for pc in &inst.prop_changes {
            details.push(format_prop_change(pc));
        }
        lines.push((
            modified_color,
            format!("~ inst {name}: {}", details.join(", ")),
        ));
    }

    for w in &diff.added_wires {
        let lab = w
            .label
            .as_deref()
            .map_or(String::new(), |l| format!(" [{l}]"));
        lines.push((
            added_color,
            format!(
                "+ wire ({:.0},{:.0})->({:.0},{:.0}){lab}",
                w.a.x, w.a.y, w.b.x, w.b.y
            ),
        ));
    }
    for w in &diff.removed_wires {
        lines.push((
            removed_color,
            format!(
                "- wire ({:.0},{:.0})->({:.0},{:.0})",
                w.a.x, w.a.y, w.b.x, w.b.y
            ),
        ));
    }
    for w in &diff.modified_wires {
        let props: Vec<String> = w.prop_changes.iter().map(format_prop_change).collect();
        lines.push((
            modified_color,
            format!(
                "~ wire ({:.0},{:.0})->({:.0},{:.0}): {}",
                w.a.x,
                w.a.y,
                w.b.x,
                w.b.y,
                props.join(", ")
            ),
        ));
    }

    for pin in &diff.added_pins {
        lines.push((added_color, format!("+ pin {} ({})", pin.name, pin.dir)));
    }
    for pin in &diff.removed_pins {
        lines.push((removed_color, format!("- pin {}", pin.name)));
    }
    for pin in &diff.modified_pins {
        lines.push((modified_color, format!("~ pin {}", pin.name)));
    }
    for g in &diff.added_graphics {
        lines.push((added_color, format!("+ {} {}", g.kind, g.summary)));
    }
    for g in &diff.removed_graphics {
        lines.push((removed_color, format!("- {} {}", g.kind, g.summary)));
    }
    for g in &diff.modified_graphics {
        lines.push((modified_color, format!("~ {} {}", g.kind, g.summary)));
    }
    for pc in &diff.doc_prop_changes {
        lines.push((modified_color, format!("~ doc {}", format_prop_change(pc))));
    }
    for pc in &diff.netlist_block_changes {
        lines.push((
            modified_color,
            format!("~ netlist_block {}", format_prop_change(pc)),
        ));
    }

    lines
}

fn format_prop_change(pc: &PropChange) -> String {
    match (&pc.before, &pc.after) {
        (None, Some(after)) => format!("+{}={after}", pc.key),
        (Some(before), None) => format!("-{}={before}", pc.key),
        (Some(before), Some(after)) => format!("{}={before}->{after}", pc.key),
        (None, None) => pc.key.clone(),
    }
}
