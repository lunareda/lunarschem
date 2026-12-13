// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame shared by the canvas toolbars.
//!
//! A toolbar is a list of [`Group`]s. On a canvas of 640 points or more all of
//! them are drawn, wrapping as needed. On a narrower one the toolbar stays one
//! row inside the canvas and gives up, in this order: extras (hints and
//! readouts), labels, and last the groups that do not fit.

use egui::{Align, Layout, Margin, Rect, Ui, UiBuilder, Vec2};

use crate::app::FerroSchemUi;
use crate::app::types::ShellLayoutSnapshot;
use crate::style::theme::UiTheme;

/// Canvases narrower than this get the fitted form.
const FITTED_BELOW: f32 = 640.0;
/// Canvases narrower than this also get tighter margins and no separators.
const CRAMPED_BELOW: f32 = 200.0;
/// Gap between a toolbar and the sides of the canvas.
pub(super) const SIDE_GAP: f32 = 12.0;
const CRAMPED_SIDE_GAP: f32 = 4.0;
/// Width egui gives a separator in a row.
const SEPARATOR: f32 = 6.0;

/// What a group draws with.
pub(super) struct Bar<'a> {
    pub ui_state: &'a mut FerroSchemUi,
    pub theme: &'a UiTheme,
    pub layout: &'a mut ShellLayoutSnapshot,
}

/// One part of a toolbar that is shown or hidden as a whole.
#[derive(Clone, Copy)]
pub(super) struct Group {
    /// A separator goes between groups of different sections.
    pub section: u8,
    /// The lower, the longer the group stays when room runs out.
    pub rank: u8,
    /// Dropped first: hints and readouts.
    pub extra: bool,
    /// The flag asks for icons without their labels.
    pub draw: fn(&mut Bar<'_>, &mut Ui, bool),
}

/// Gap to keep to the sides of `canvas`.
pub(super) fn side_gap(canvas: Rect) -> f32 {
    if canvas.width() < CRAMPED_BELOW {
        CRAMPED_SIDE_GAP
    } else {
        SIDE_GAP
    }
}

/// Draw `groups` in a pill that never leaves `canvas`.
pub(super) fn show_toolbar(bar: &mut Bar<'_>, ui: &mut Ui, canvas: Rect, groups: &[Group]) {
    let fitted = canvas.width() < FITTED_BELOW;
    let cramped = canvas.width() < CRAMPED_BELOW;
    let max_outer = (canvas.width() - side_gap(canvas) * 2.0).max(0.0);
    let mut frame = bar.theme.pill_frame();
    if cramped {
        frame.inner_margin = Margin::symmetric(6, 6);
    }
    // The frame's border adds a point on each side.
    let max_inner = (max_outer - frame.inner_margin.sum().x - 2.0).max(0.0);
    ui.set_max_width(max_outer);
    if fitted {
        // Whatever still does not fit is neither drawn nor clickable outside.
        ui.set_clip_rect(ui.clip_rect().intersect(canvas));
    }
    frame.show(ui, |ui| {
        ui.set_max_width(max_inner);
        if fitted {
            ui.horizontal(|ui| show_fitted(bar, ui, groups, max_inner, !cramped));
        } else {
            let all: Vec<&Group> = groups.iter().collect();
            ui.horizontal_wrapped(|ui| draw(bar, ui, &all, false, true));
        }
    });
}

fn draw(bar: &mut Bar<'_>, ui: &mut Ui, groups: &[&Group], icons: bool, separators: bool) {
    let mut section = None;
    for group in groups {
        if separators && section.is_some_and(|previous| previous != group.section) {
            ui.separator();
        }
        section = Some(group.section);
        (group.draw)(bar, ui, icons);
    }
}

/// The width `group` takes, found by drawing it unseen and unclickable.
fn width_of(bar: &mut Bar<'_>, ui: &mut Ui, index: usize, group: &Group, icons: bool) -> f32 {
    let room = Rect::from_min_size(ui.next_widget_position(), Vec2::new(4000.0, 100.0));
    let mut unseen = ui.new_child(
        UiBuilder::new()
            .id_salt(("toolbar_measure", index, icons))
            .max_rect(room)
            .layout(Layout::left_to_right(Align::Center))
            .sizing_pass()
            .invisible(),
    );
    unseen.set_clip_rect(Rect::NOTHING);
    let mut ignored = ShellLayoutSnapshot::default();
    let mut scratch = Bar {
        ui_state: &mut *bar.ui_state,
        theme: bar.theme,
        layout: &mut ignored,
    };
    (group.draw)(&mut scratch, &mut unseen, icons);
    unseen.min_rect().width()
}

/// The width of a row of the groups in `shown`, given each one's width.
fn row_width(shown: &[(&Group, f32)], spacing: f32, separators: bool) -> f32 {
    let mut total = 0.0;
    let mut section = None;
    for &(group, width) in shown {
        if let Some(previous) = section {
            total += spacing;
            if separators && previous != group.section {
                total += SEPARATOR + spacing;
            }
        }
        section = Some(group.section);
        total += width;
    }
    total
}

pub(super) fn show_fitted(
    bar: &mut Bar<'_>,
    ui: &mut Ui,
    groups: &[Group],
    room: f32,
    separators: bool,
) {
    let spacing = ui.spacing().item_spacing.x;
    let mut icons_only = Vec::new();
    for (extras, icons) in [(true, false), (false, false), (false, true)] {
        let measured: Vec<(&Group, f32)> = groups
            .iter()
            .enumerate()
            .filter(|(_, group)| extras || !group.extra)
            .map(|(index, group)| (group, width_of(bar, ui, index, group, icons)))
            .collect();
        if row_width(&measured, spacing, separators) <= room {
            let shown: Vec<&Group> = measured.iter().map(|&(group, _)| group).collect();
            draw(bar, ui, &shown, icons, separators);
            return;
        }
        icons_only = measured;
    }
    // Take groups by rank while they fit, then draw them in their own order.
    let mut by_rank: Vec<usize> = (0..icons_only.len()).collect();
    by_rank.sort_by_key(|&i| icons_only.get(i).map(|(group, _)| group.rank));
    let mut kept: Vec<usize> = Vec::new();
    for candidate in by_rank {
        let mut trial = kept.clone();
        trial.push(candidate);
        trial.sort_unstable();
        let row: Vec<(&Group, f32)> = trial
            .iter()
            .filter_map(|&i| icons_only.get(i).copied())
            .collect();
        if row_width(&row, spacing, separators) <= room {
            kept = trial;
        }
    }
    let shown: Vec<&Group> = kept
        .iter()
        .filter_map(|&i| icons_only.get(i).map(|&(group, _)| group))
        .collect();
    draw(bar, ui, &shown, true, separators);
}
