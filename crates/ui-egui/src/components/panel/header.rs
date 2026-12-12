// SPDX-License-Identifier: GPL-3.0-or-later
//! The header row shared by floating, docked and full-tab panels.

use egui::{Align, CursorIcon, Label, Layout, Sense, TextStyle, Ui, UiBuilder, Vec2};

use super::host::{PanelEvent, PanelFrame, PanelView, close_tooltip};
use super::spec::PanelSpec;
use super::state::PanelPlacement;
use super::switcher::PlacementSwitcher;
use crate::components::button::UiButton;
use crate::style::icons::{IconId, paint_icon};
use crate::style::typography::panel_title;

/// Which parts a header has. Dock tabs supply their own title and close button.
#[derive(Debug, Clone, Copy)]
pub(super) struct HeaderParts {
    pub title: bool,
    pub collapse: bool,
    pub close: bool,
    pub placement: PanelPlacement,
}

/// Icon, title and lead on the left; actions, placement, collapse and close on
/// the right. The placement switcher drops to its own row when it cannot fit.
pub(super) fn show_header<C>(
    cx: &mut C,
    ui: &mut Ui,
    spec: &PanelSpec,
    view: &PanelView<C>,
    frame: &mut PanelFrame<'_>,
    parts: HeaderParts,
) -> Option<PanelEvent> {
    let theme = frame.theme;
    let prefix = spec.id_prefix;
    let width = ui.available_width();
    let font = TextStyle::Button.resolve(ui.style());
    let spacing = ui.spacing().item_spacing.x;

    let title_w = if parts.title {
        let galley = ui.painter().layout_no_wrap(
            spec.header_title.to_owned(),
            TextStyle::Heading.resolve(ui.style()),
            theme.text_primary,
        );
        16.0 + galley.size().x + spacing * 2.0
    } else {
        0.0
    };
    let buttons = f32::from(u8::from(parts.collapse) + u8::from(parts.close));
    let fixed = title_w + buttons * (22.0 + spacing) + spacing;

    let mut switcher = PlacementSwitcher {
        allowed: spec.allowed,
        selected: Some(parts.placement),
        off: false,
        labelled: true,
    };
    // Labels only when they leave the slots plenty of room.
    if width < fixed + switcher.width(ui) + font.size * 26.0 + 60.0 {
        switcher.labelled = false;
    }
    let in_header = width >= fixed + switcher.width(ui);
    frame.width = if in_header {
        width - switcher.width(ui)
    } else {
        width
    };

    let mut event = None;
    let show_switcher = |ui: &mut Ui, frame: &mut PanelFrame<'_>| {
        let output = switcher.show(ui, theme);
        for (choice, rect) in output.rects {
            let Some(placement) = choice else {
                continue;
            };
            let name = placement.slug();
            frame
                .layout
                .register_rect(format!("{prefix}.placement.{name}"), rect);
            for &(alias_for, alias) in spec.placement_aliases {
                if alias_for == placement {
                    frame.layout.register_rect(alias, rect);
                }
            }
        }
        output.clicked.flatten().map(PanelEvent::Place)
    };

    // The bar senses clicks underneath its own widgets; drags fall through to the window.
    let bar = ui.scope_builder(
        UiBuilder::new()
            .id_salt("panel_header")
            .sense(Sense::click()),
        |ui| {
            ui.horizontal(|ui| {
                if parts.title {
                    let (icon_rect, icon) =
                        ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    paint_icon(ui.painter(), icon_rect, spec.icon, theme.accent);
                    icon.on_hover_cursor(CursorIcon::Grab);

                    let title = ui
                        .add(
                            Label::new(panel_title(spec.header_title, theme))
                                .selectable(false)
                                .sense(Sense::click()),
                        )
                        .on_hover_cursor(CursorIcon::Grab);
                    frame
                        .layout
                        .register_rect(format!("{prefix}.title"), title.rect);
                    if parts.collapse && title.double_clicked() {
                        event = Some(PanelEvent::Collapse);
                    }
                }

                (view.header_lead)(cx, ui, frame);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if parts.close {
                        let close = UiButton::new()
                            .icon(IconId::Close)
                            // Only an expanded floating window closes on Esc.
                            .tooltip(&close_tooltip(spec, parts.collapse))
                            .paint(ui, theme.text_muted);
                        frame
                            .layout
                            .register_rect(format!("{prefix}.close"), close.rect);
                        if let Some(alias) = spec.close_alias {
                            frame.layout.register_rect(alias, close.rect);
                        }
                        if close.clicked() {
                            event = Some(PanelEvent::Close);
                        }
                    }
                    if parts.collapse {
                        let chevron = UiButton::new()
                            .icon(IconId::ChevronUp)
                            .tooltip("Collapse to Title Card")
                            .show(ui, theme);
                        frame
                            .layout
                            .register_rect(format!("{prefix}.collapse"), chevron.rect);
                        if chevron.clicked() {
                            event = Some(PanelEvent::Collapse);
                        }
                    }
                    if in_header {
                        event = event.or(show_switcher(ui, frame));
                    }
                    (view.header_actions)(cx, ui, frame);
                });
            });
        },
    );
    if parts.collapse && event.is_none() && bar.response.double_clicked() {
        event = Some(PanelEvent::Collapse);
    }
    if !in_header {
        frame.width = width;
        ui.horizontal_wrapped(|ui| {
            event = event.or(show_switcher(ui, frame));
        });
    }
    event
}
