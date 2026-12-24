// SPDX-License-Identifier: GPL-3.0-or-later
//! Docked panels (with tabs when a side holds several) and full-tab panels.

use std::ops::RangeInclusive;

use egui::{Align, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};

use super::header::{HeaderParts, show_header};
use super::host::{InstanceTitle, PanelEvent, PanelFrame, PanelView, close_tooltip, font_scale};
use super::side;
use super::spec::{PanelSpec, spec};
use super::state::{DockSide, PanelId, PanelPlacement};
use crate::app::types::ShellLayoutSnapshot;
use crate::components::button::UiButton;
use crate::components::page::page_header;
use crate::style::icons::{IconId, paint_icon};
use crate::style::theme::UiTheme;

/// Canvas width that the side docks together always leave.
const MIN_CANVAS_WIDTH: f32 = 130.0;
/// Window height that a bottom dock always leaves to the rest.
const MIN_CANVAS_HEIGHT: f32 = 220.0;

const LEFT_ID: &str = "panel_dock_left";
const RIGHT_ID: &str = "panel_dock_right";
const BOTTOM_ID: &str = "panel_dock_bottom";

/// Drop the dock sizes egui remembers, so that the next ones are used.
pub fn forget_dock_sizes(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        for id in [LEFT_ID, RIGHT_ID, BOTTOM_ID] {
            data.remove::<egui::containers::panel::PanelState>(egui::Id::new(id));
        }
    });
}

/// The size to remember for a dock drawn `extent` wide or high, if any: what
/// the user is dragging it to, or the default it first took. A size forced by
/// a small window is neither.
fn size_to_keep(
    ctx: &egui::Context,
    id: &str,
    extent: f32,
    known: Option<f32>,
    default: f32,
) -> Option<f32> {
    let resizing = ctx
        .read_response(egui::Id::new(id).with("__resize"))
        .is_some_and(|r| r.dragged() || r.drag_stopped());
    let first = known.is_none() && (extent - default).abs() < 1.0;
    (resizing || first).then_some(extent)
}

/// Which sides have a dock on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DockSides {
    pub left: bool,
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
    /// A dock size to remember.
    pub keep_size: Option<f32>,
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

/// The dock of one side, as to be drawn this frame.
pub struct Dock<'a, C: 'static> {
    pub side: DockSide,
    pub tabs: &'a [DockTab<C>],
    /// The tab whose content is shown.
    pub active: PanelId,
    /// [`min_side_width`] of the dock across the canvas, 0 without one.
    pub opposite_min: f32,
    /// The size to start at instead of the panel's default.
    pub size: Option<f32>,
}

/// Narrowest width at which a side dock holds any of `ids`.
pub fn min_side_width(ids: impl Iterator<Item = PanelId>) -> f32 {
    ids.map(|id| spec(id).dock_side.min).fold(0.0, f32::max)
}

/// Width range of a side dock needing `min`. `available` is what the other side
/// dock has not taken yet; `opposite_min` is what that one needs. When the two
/// minimums cannot both fit beside the canvas, they shrink in proportion.
fn side_width_range(
    screen: f32,
    available: f32,
    min: f32,
    opposite_min: f32,
) -> RangeInclusive<f32> {
    let budget = (screen - MIN_CANVAS_WIDTH).max(1.0);
    let scale = (budget / (min + opposite_min)).min(1.0);
    // Room still to be kept for a dock that is drawn after this one.
    let reserved = (opposite_min * scale - (screen - available)).max(0.0);
    let max = (screen * 0.78)
        .min(available - MIN_CANVAS_WIDTH - reserved)
        .max(1.0);
    (min * scale).min(max)..=max
}

/// Draw the dock of one side.
///
/// Returns `None` when the active panel is not one of the tabs.
pub fn show_dock<C>(
    cx: &mut C,
    ctx: &egui::Context,
    theme: &UiTheme,
    dock: &Dock<'_, C>,
    layout: &mut ShellLayoutSnapshot,
) -> Option<DockOutput> {
    let &Dock {
        side,
        tabs,
        active,
        opposite_min,
        size: known,
    } = dock;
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
            // The way out of a dock for a panel that cannot be closed.
            collapse: !current.spec.closable,
            close: tabs.len() == 1 && current.spec.closable,
            placement: side.placement(),
            instance: None,
        };
        let shown = show_content(cx, &mut ui, theme, current, layout, parts);
        event = event.or(shown.map(|e| (active, e)));
    };
    let (rect, keep_size) = match side {
        DockSide::Left | DockSide::Right => {
            let size = current.spec.dock_side;
            let range = side_width_range(
                screen.width(),
                ctx.available_rect().width(),
                min_side_width(tabs.iter().map(|t| t.spec.id)),
                opposite_min,
            );
            let (id, panel) = if side == DockSide::Left {
                (LEFT_ID, egui::SidePanel::left(LEFT_ID))
            } else {
                (RIGHT_ID, egui::SidePanel::right(RIGHT_ID))
            };
            let start = known.unwrap_or(size.default);
            let rect = panel
                .resizable(true)
                .default_width(start.clamp(*range.start(), *range.end()))
                .width_range(range)
                .frame(dock_frame(theme, 8))
                .show(ctx, contents)
                .response
                .rect;
            let keep = size_to_keep(ctx, id, rect.width(), known, size.default);
            (rect, keep)
        }
        DockSide::Bottom => {
            let size = current.spec.dock_bottom;
            let max = (screen.height() * 0.75)
                .min(screen.height() - MIN_CANVAS_HEIGHT)
                .max(1.0);
            let min = (largest_min(|s| s.dock_bottom.min) * font_scale(ctx)).min(max);
            let start = known.unwrap_or(size.default);
            let rect = egui::TopBottomPanel::bottom(BOTTOM_ID)
                .resizable(true)
                .default_height(start.clamp(min, max))
                .height_range(min..=max)
                .frame(dock_frame(theme, 8))
                .show(ctx, contents)
                .response
                .rect;
            let keep = size_to_keep(ctx, BOTTOM_ID, rect.height(), known, size.default);
            (rect, keep)
        }
    };
    Some(DockOutput {
        event,
        rect,
        keep_size,
    })
}

/// Draw a panel as the whole view below the top bar, named `title` if it shows one file.
pub fn show_full_panel<C>(
    cx: &mut C,
    ctx: &egui::Context,
    theme: &UiTheme,
    tab: &DockTab<C>,
    title: Option<&InstanceTitle>,
    layout: &mut ShellLayoutSnapshot,
) -> DockOutput {
    let mut event = None;
    let rect = egui::CentralPanel::default()
        .frame(dock_frame(theme, 10))
        .show(ctx, |ui| {
            event = full_content(cx, ui, theme, tab, title, layout)
        })
        .response
        .rect;
    DockOutput {
        event,
        rect,
        keep_size: None,
    }
}

fn full_content<C>(
    cx: &mut C,
    ui: &mut Ui,
    theme: &UiTheme,
    tab: &DockTab<C>,
    title: Option<&InstanceTitle>,
    layout: &mut ShellLayoutSnapshot,
) -> Option<(PanelId, PanelEvent)> {
    let mut ui = fixed_child(ui);
    let parts = HeaderParts {
        title: true,
        collapse: false,
        close: true,
        placement: PanelPlacement::FullTab,
        instance: title,
    };
    show_content(cx, &mut ui, theme, tab, layout, parts).map(|e| (tab.spec.id, e))
}

/// [`show_full_panel`] in the right part of the space, with an edge that can be dragged. What is
/// drawn after it takes the rest.
pub fn show_beside_panel<C>(
    cx: &mut C,
    ctx: &egui::Context,
    theme: &UiTheme,
    tab: &DockTab<C>,
    title: Option<&InstanceTitle>,
    layout: &mut ShellLayoutSnapshot,
) -> DockOutput {
    let room = ctx.available_rect().width();
    let least = (room * 0.2).min(200.0);
    let mut event = None;
    let rect = egui::SidePanel::right("beside_panel")
        .frame(dock_frame(theme, 10))
        .default_width(room / 2.0)
        .width_range(least..=(room - least).max(least))
        .show(ctx, |ui| {
            event = full_content(cx, ui, theme, tab, title, layout)
        })
        .response
        .rect;
    DockOutput {
        event,
        rect,
        keep_size: None,
    }
}

/// What a panel drawn as a phone page asked for.
pub struct PageOutput {
    pub event: Option<(PanelId, PanelEvent)>,
    /// Back was pressed: show the canvas and keep the page open.
    pub back: bool,
    pub rect: Rect,
}

/// Draw a panel as a phone page below the top bar: Back, the title, the
/// panel's own header tools and a close button in one row, then its body.
pub fn show_page_panel<C>(
    cx: &mut C,
    ctx: &egui::Context,
    theme: &UiTheme,
    tab: &DockTab<C>,
    title: Option<&InstanceTitle>,
    layout: &mut ShellLayoutSnapshot,
) -> PageOutput {
    let spec = tab.spec;
    let prefix = spec.id_prefix;
    let mut event = None;
    let mut back = false;
    let rect = egui::CentralPanel::default()
        .frame(dock_frame(theme, 6))
        .show(ctx, |ui| {
            let mut ui = fixed_child(ui);
            let header = page_header(
                &mut ui,
                theme,
                title.map_or(spec.short_title, |title| &title.text),
                Some(spec.icon),
                |ui, room| {
                    if spec.closable {
                        let close = UiButton::new()
                            .icon(IconId::Close)
                            .tooltip(&close_tooltip(spec, false))
                            .paint(ui, theme.text_muted);
                        layout.register_rect(format!("{prefix}.close"), close.rect);
                        if let Some(alias) = spec.close_alias {
                            layout.register_rect(alias, close.rect);
                        }
                        if close.clicked() {
                            event = Some((spec.id, PanelEvent::Close));
                        }
                    }
                    // The tools that fit beside the title; the body shows the rest.
                    let mut frame = PanelFrame {
                        theme,
                        layout,
                        width: (room - 30.0).max(0.0),
                    };
                    (tab.view.header_actions)(cx, ui, &mut frame);
                    (tab.view.header_lead)(cx, ui, &mut frame);
                },
            );
            layout.register_rect(format!("{prefix}.page.back"), header.back.rect);
            back = header.back.clicked();
            ui.separator();
            let mut frame = PanelFrame {
                theme,
                layout,
                width: ui.available_width(),
            };
            if spec.side.is_some() {
                side::show_scrolled_body(cx, &mut ui, spec, tab.view, &mut frame);
            } else {
                (tab.view.body)(cx, &mut ui, &mut frame);
            }
        })
        .response
        .rect;
    PageOutput { event, back, rect }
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
    if tab.spec.side.is_some() {
        side::show_scrolled_body(cx, ui, tab.spec, tab.view, &mut frame);
    } else {
        (tab.view.body)(cx, ui, &mut frame);
    }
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
            if !spec.closable {
                continue;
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
