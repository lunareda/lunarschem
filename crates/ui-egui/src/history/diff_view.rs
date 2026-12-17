// SPDX-License-Identifier: GPL-3.0-or-later
//! Cached `edit.history.diff` query and structured [`DocumentDiff`] rendering
//! inside the History timeline panel.

use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use ferroschem_engine::{DocumentDiff, PropChange};
use serde::Deserialize;
use serde_json::json;

use crate::app::FerroSchemUi;
use crate::components::segmented::{Segment, Segmented};
use crate::components::status::{Tone, badge};
use crate::style::theme::UiTheme;
use crate::style::typography::{muted_caption, section_heading};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffCacheKey {
    pub(crate) revision: u64,
    pub(crate) from: usize,
    pub(crate) to: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct CachedHistoryDiff {
    pub(crate) key: DiffCacheKey,
    pub(crate) from_label: String,
    pub(crate) to_label: String,
    pub(crate) summary: String,
    pub(crate) diff: DocumentDiff,
}

#[derive(Debug, Deserialize)]
struct DiffResponse {
    from_label: String,
    to_label: String,
    summary: String,
    diff: DocumentDiff,
}

/// Fetch (or reuse cached) structured diff between snapshots `from` and `to`.
pub(crate) fn query_history_diff(
    ui_state: &mut FerroSchemUi,
    from: usize,
    to: usize,
) -> Option<CachedHistoryDiff> {
    let key = DiffCacheKey {
        revision: ui_state.session.revision(),
        from,
        to,
    };
    if let Some(cached) = &ui_state.history_ui.diff_cache
        && cached.key == key
    {
        return Some(cached.clone());
    }
    let val = ui_state
        .session
        .execute("edit.history.diff", &json!({ "from": from, "to": to }))
        .ok()?;
    let parsed: DiffResponse = serde_json::from_value(val).ok()?;
    let cached = CachedHistoryDiff {
        key,
        from_label: parsed.from_label,
        to_label: parsed.to_label,
        summary: parsed.summary,
        diff: parsed.diff,
    };
    ui_state.history_ui.diff_cache = Some(cached.clone());
    Some(cached)
}

/// Render the expandable inline diff drawer for snapshot `row_idx`.
pub(crate) fn show_inline_diff_drawer(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    theme: &UiTheme,
    row_idx: usize,
    cursor: usize,
) {
    let compare_current = ui_state.history_ui.diff_compare_current;
    let (from, to) = if compare_current {
        if row_idx <= cursor {
            (row_idx, cursor)
        } else {
            (cursor, row_idx)
        }
    } else {
        (row_idx.saturating_sub(1), row_idx)
    };

    let cached = query_history_diff(ui_state, from, to);

    Frame::new()
        .fill(theme.surface_base)
        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
        .corner_radius(CornerRadius::same(theme.pill_rounding))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let seg = Segmented::new(Some(compare_current))
                    .segments([
                        Segment::new(false, "vs. Previous"),
                        Segment::new(true, "vs. Active"),
                    ])
                    .show(ui, theme);
                if let Some(next) = seg.picked {
                    ui_state.history_ui.diff_compare_current = next;
                }
            });
            ui.add_space(4.0);

            let Some(cached) = cached else {
                ui.label(muted_caption("Diff unavailable for this snapshot.", theme));
                return;
            };

            ui.label(
                RichText::new(format!("{} -> {}", cached.from_label, cached.to_label))
                    .small()
                    .color(theme.text_muted),
            );
            ui.add_space(2.0);
            if cached.diff.is_empty() {
                ui.label(muted_caption("No structural changes.", theme));
                return;
            }
            ui.label(section_heading(&cached.summary, theme));
            ui.add_space(4.0);
            render_diff_details(ui, theme, &cached.diff);
        });
}

fn render_diff_details(ui: &mut Ui, theme: &UiTheme, diff: &DocumentDiff) {
    if diff.kind_changed {
        badge(ui, "Document kind changed", Tone::Warning, theme);
        return;
    }

    for inst in &diff.added_instances {
        let name = inst.name.as_deref().unwrap_or("unnamed");
        diff_line(
            ui,
            theme,
            "+",
            theme.success,
            format!("{} ({})", name, inst.symbol),
        );
    }
    for inst in &diff.removed_instances {
        let name = inst.name.as_deref().unwrap_or("unnamed");
        diff_line(
            ui,
            theme,
            "-",
            theme.danger,
            format!("{} ({})", name, inst.symbol),
        );
    }
    for inst in &diff.modified_instances {
        let name = inst.name.as_deref().unwrap_or("instance");
        let mut parts = Vec::new();
        if let Some((a, b)) = inst.moved {
            parts.push(format!(
                "moved ({:.0},{:.0})->({:.0},{:.0})",
                a.x, a.y, b.x, b.y
            ));
        }
        if let Some((r1, r2)) = inst.rotated {
            parts.push(format!("rot {}->{}", r1 * 90, r2 * 90));
        }
        if let Some((f1, f2)) = inst.flipped {
            parts.push(format!("flip {f1}->{f2}"));
        }
        if inst.symbol_before != inst.symbol_after {
            parts.push(format!("{}->{}", inst.symbol_before, inst.symbol_after));
        }
        let header = if parts.is_empty() {
            name.to_owned()
        } else {
            format!("{name}: {}", parts.join(", "))
        };
        diff_line(ui, theme, "~", theme.info, header);
        render_prop_changes(ui, theme, &inst.prop_changes);
    }

    for wire in &diff.added_wires {
        let lab = wire
            .label
            .as_deref()
            .map(|l| format!(" [{l}]"))
            .unwrap_or_default();
        diff_line(
            ui,
            theme,
            "+",
            theme.success,
            format!(
                "wire ({:.0},{:.0})->({:.0},{:.0}){lab}",
                wire.a.x, wire.a.y, wire.b.x, wire.b.y
            ),
        );
    }
    for wire in &diff.removed_wires {
        let lab = wire
            .label
            .as_deref()
            .map(|l| format!(" [{l}]"))
            .unwrap_or_default();
        diff_line(
            ui,
            theme,
            "-",
            theme.danger,
            format!(
                "wire ({:.0},{:.0})->({:.0},{:.0}){lab}",
                wire.a.x, wire.a.y, wire.b.x, wire.b.y
            ),
        );
    }
    for wire in &diff.modified_wires {
        diff_line(
            ui,
            theme,
            "~",
            theme.info,
            format!(
                "wire ({:.0},{:.0})->({:.0},{:.0})",
                wire.a.x, wire.a.y, wire.b.x, wire.b.y
            ),
        );
        render_prop_changes(ui, theme, &wire.prop_changes);
    }

    for pin in &diff.added_pins {
        diff_line(
            ui,
            theme,
            "+",
            theme.success,
            format!("pin {} ({})", pin.name, pin.dir),
        );
    }
    for pin in &diff.removed_pins {
        diff_line(
            ui,
            theme,
            "-",
            theme.danger,
            format!("pin {} ({})", pin.name, pin.dir),
        );
    }
    for pin in &diff.modified_pins {
        diff_line(ui, theme, "~", theme.info, format!("pin {}", pin.name));
        render_prop_changes(ui, theme, &pin.prop_changes);
    }

    for gfx in &diff.added_graphics {
        diff_line(
            ui,
            theme,
            "+",
            theme.success,
            format!("{} {}", gfx.kind, gfx.summary),
        );
    }
    for gfx in &diff.removed_graphics {
        diff_line(
            ui,
            theme,
            "-",
            theme.danger,
            format!("{} {}", gfx.kind, gfx.summary),
        );
    }
    for gfx in &diff.modified_graphics {
        diff_line(
            ui,
            theme,
            "~",
            theme.info,
            format!("{} {}", gfx.kind, gfx.summary),
        );
    }

    if !diff.doc_prop_changes.is_empty() {
        diff_line(ui, theme, "~", theme.info, "document properties".to_owned());
        render_prop_changes(ui, theme, &diff.doc_prop_changes);
    }
    if !diff.netlist_block_changes.is_empty() {
        diff_line(ui, theme, "~", theme.info, "netlist blocks".to_owned());
        render_prop_changes(ui, theme, &diff.netlist_block_changes);
    }
}

fn diff_line(
    ui: &mut Ui,
    theme: &UiTheme,
    prefix: &str,
    prefix_color: egui::Color32,
    text: String,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(prefix).small().strong().color(prefix_color));
        ui.add(egui::Label::new(RichText::new(text).small().color(theme.text_primary)).wrap());
    });
}

fn render_prop_changes(ui: &mut Ui, theme: &UiTheme, changes: &[PropChange]) {
    for prop in changes {
        let detail = match (&prop.before, &prop.after) {
            (Some(b), Some(a)) => format!("{} = {b} -> {a}", prop.key),
            (None, Some(a)) => format!("+ {} = {a}", prop.key),
            (Some(b), None) => format!("- {} ({b})", prop.key),
            (None, None) => prop.key.clone(),
        };
        ui.horizontal_wrapped(|ui| {
            ui.add_space(12.0);
            ui.add(egui::Label::new(muted_caption(&detail, theme)).wrap());
        });
    }
}
