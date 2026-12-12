// SPDX-License-Identifier: GPL-3.0-or-later
//! Docked panels (with tabs when a side holds several) and full-tab panels.

use egui::{Align, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};

use super::header::{HeaderParts, show_header};
use super::host::{InstanceTitle, PanelEvent, PanelFrame, PanelView, close_tooltip, font_scale};
use super::spec::PanelSpec;
use super::state::{DockSide, PanelId, PanelPlacement};
use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::UiButton;
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;

/// Canvas width that a right dock always leaves.
const MIN_CANVAS_WIDTH: f32 = 130.0;
/// Window height that a bottom dock always leaves to the rest.
const MIN_CANVAS_HEIGHT: f32 = 220.0;

/// Which sides have a dock on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DockSides {
    pub right: bool,
    pub bottom: bool,
}

/// A panel and its content.
pub struct DockTab<C: 'static> {
    pub spec: &'static PanelSpec,
    pub view: &'static PanelView<C>,
}

/// What happened to a docked or full-tab panel this frame.
#[derive(Debug, Clone, Copy)]
pub struct DockOutput {
    pub event: Option<(PanelId, PanelEvent)>,
    pub rect: Rect,
}

fn dock_frame(theme: &UiTheme, margin: i8) -> Frame {
    Frame::new()
        .fill(theme.surface_base)
        .stroke(Stroke::new(1.0_f32, theme.border_subtle))
        .inner_margin(Margin::same(margin))
}

/// Claim all of `ui` and hand back a clipped child, so that content never
/// feeds back into a panel size that egui owns.
fn fixed_child(ui: &mut Ui) -> Ui {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    let clip = rect.expand(child.visuals().clip_rect_margin);
    child.set_clip_rect(clip.intersect(ui.clip_rect()));
    child
}

/// Draw the dock of one side with `active` selected among `tabs`.
///
/// Returns `None` when `active` is not one of `tabs`.
pub fn show_dock<C>(
    cx: &mut C,
    ctx: &egui::Context,
    theme: &UiTheme,
    side: DockSide,
    tabs: &[DockTab<C>],
    active: PanelId,
    layout: &mut ShellLayoutSnapshot,
) -> Option<DockOutput> {
    let current = tabs.iter().find(|t| t.spec.id == active)?;
    // Every tab must fit, so that switching tabs never resizes the dock.
    let largest_min =
        |size: fn(&PanelSpec) -> f32| tabs.iter().map(|t| size(t.spec)).fold(0.0, f32::max);
    let screen = ctx.screen_rect();
    let mut event = None;
    let contents = |ui: &mut Ui| {
        let mut ui = fixed_child(ui);
        if tabs.len() > 1 {
            event = show_tab_strip(&mut ui, theme, tabs, active, layout);
        }
        let parts = HeaderParts {
            title: tabs.len() == 1,
            collapse: false,
            close: tabs.len() == 1,
            placement: side.placement(),
            instance: None,
        };
        let shown = show_content(cx, &mut ui, theme, current, layout, parts);
        event = event.or(shown.map(|e| (active, e)));
    };
    let rect = match side {
        DockSide::Right => {
            let size = current.spec.dock_right;
            let max = (screen.width() * 0.78)
                .min(screen.width() - MIN_CANVAS_WIDTH)
                .max(1.0);
            let min = largest_min(|s| s.dock_right.min).min(max);
            egui::SidePanel::right("panel_dock_right")
                .resizable(true)
                .default_width(size.default.clamp(min, max))
                .width_range(min..=max)
                .frame(dock_frame(theme, 8))
                .show(ctx, contents)
                .response
                .rect
        }
        DockSide::Bottom => {
            let size = current.spec.dock_bottom;
            let max = (screen.height() * 0.75)
                .min(screen.height() - MIN_CANVAS_HEIGHT)
                .max(1.0);
            let min = (largest_min(|s| s.dock_bottom.min) * font_scale(ctx)).min(max);
            egui::TopBottomPanel::bottom("panel_dock_bottom")
                .resizable(true)
                .default_height(size.default.clamp(min, max))
                .height_range(min..=max)
                .frame(dock_frame(theme, 8))
                .show(ctx, contents)
                .response
                .rect
        }
    };
    Some(DockOutput { event, rect })
}

/// Draw a panel as the whole view below the top bar.
pub fn show_full_panel<C>(
    cx: &mut C,
    ctx: &egui::Context,
    theme: &UiTheme,
    tab: &DockTab<C>,
    layout: &mut ShellLayoutSnapshot,
) -> DockOutput {
    let mut event = None;
    let rect = egui::CentralPanel::default()
        .frame(dock_frame(theme, 10))
        .show(ctx, |ui| {
            let mut ui = fixed_child(ui);
            let parts = HeaderParts {
                title: true,
                collapse: false,
                close: true,
                placement: PanelPlacement::FullTab,
                instance: None,
            };
            event = show_content(cx, &mut ui, theme, tab, layout, parts).map(|e| (tab.spec.id, e));
        })
        .response
        .rect;
    DockOutput { event, rect }
}

/// Draw a panel as the whole content of its OS window. `ctx` is that window's.
pub fn show_window_panel<C>(
    cx: &mut C,
    ctx: &egui::Context,
    theme: &UiTheme,
    spec: &PanelSpec,
    view: &PanelView<C>,
    instance: Option<&InstanceTitle>,
    layout: &mut ShellLayoutSnapshot,
) -> (Option<PanelEvent>, Rect) {
    let mut event = None;
    let rect = egui::CentralPanel::default()
        .frame(dock_frame(theme, 10))
        .show(ctx, |ui| {
            let mut ui = fixed_child(ui);
            let parts = HeaderParts {
                title: true,
                collapse: false,
                close: true,
                placement: PanelPlacement::Window,
                instance,
            };
            let mut frame = PanelFrame {
                theme,
                layout,
                width: ui.available_width(),
            };
            event = show_header(cx, &mut ui, spec, view, &mut frame, parts);
            (view.body)(cx, &mut ui, &mut frame);
        })
        .response
        .rect;
    (event, rect)
}

fn show_content<C>(
    cx: &mut C,
    ui: &mut Ui,
    theme: &UiTheme,
    tab: &DockTab<C>,
    layout: &mut ShellLayoutSnapshot,
    parts: HeaderParts,
) -> Option<PanelEvent> {
    let mut frame = PanelFrame {
        theme,
        layout,
        width: ui.available_width(),
    };
    let event = show_header(cx, ui, tab.spec, tab.view, &mut frame, parts);
    (tab.view.body)(cx, ui, &mut frame);
    event
}

fn show_tab_strip<C>(
    ui: &mut Ui,
    theme: &UiTheme,
    tabs: &[DockTab<C>],
    active: PanelId,
    layout: &mut ShellLayoutSnapshot,
) -> Option<(PanelId, PanelEvent)> {
    let mut event = None;
    ui.horizontal_wrapped(|ui| {
        for tab in tabs {
            let spec = tab.spec;
            let prefix = spec.id_prefix;
            let selected = spec.id == active;
            let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            let tint = if selected {
                theme.text_primary
            } else {
                theme.text_muted
            };
            paint_icon(ui.painter(), icon_rect, spec.icon, tint);
            let label = ui.selectable_label(selected, spec.short_title);
            layout.register_rect(format!("{prefix}.dock_tab"), label.rect);
            if label.clicked() {
                event = Some((spec.id, PanelEvent::Activate));
            }
            let close = UiButton::new()
                .icon(IconId::Close)
                .tooltip(&close_tooltip(spec, false))
                .paint(ui, theme.text_muted);
            layout.register_rect(format!("{prefix}.dock_tab.close"), close.rect);
            if let Some(alias) = spec.close_alias.filter(|_| selected) {
                layout.register_rect(alias, close.rect);
            }
            if close.clicked() {
                event = Some((spec.id, PanelEvent::Close));
            }
        }
    });
    ui.separator();
    event
}
