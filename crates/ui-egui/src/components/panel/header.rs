// SPDX-License-Identifier: GPL-3.0-or-later
//! The header row shared by floating, docked and full-tab panels.

use egui::{Align, CursorIcon, Label, Layout, Sense, TextStyle, Ui, UiBuilder, Vec2};

use super::host::{
    InstanceTitle, PanelEvent, PanelFrame, PanelView, close_tooltip, show_instance_title,
};
use super::spec::PanelSpec;
use super::state::PanelPlacement;
use super::switcher::PlacementSwitcher;
use crate::app::types::primary_mod_label;
use crate::components::button::UiButton;
use crate::style::icons::{IconId, paint_icon};
use crate::style::typography::{panel_title, panel_title_style};

/// Which parts a header has. Dock tabs supply their own title and close button.
#[derive(Debug, Clone, Copy)]
pub(super) struct HeaderParts<'a> {
    pub title: bool,
    pub collapse: bool,
    pub close: bool,
    pub placement: PanelPlacement,
    /// `Some` for a panel named after its document. A pinned copy also has no
    /// pin button, and a switcher only between floating and its own window.
    pub instance: Option<&'a InstanceTitle>,
}

/// Where a pinned copy can be.
const PINNED_PLACEMENTS: &[PanelPlacement] = &[PanelPlacement::Floating, PanelPlacement::Window];

/// Icon, title and lead on the left; actions, placement, collapse and close on
/// the right. The placement switcher drops to its own row when it cannot fit.
pub(super) fn show_header<C>(
    cx: &mut C,
    ui: &mut Ui,
    spec: &PanelSpec,
    view: &PanelView<C>,
    frame: &mut PanelFrame<'_>,
    parts: HeaderParts<'_>,
) -> Option<PanelEvent> {
    let theme = frame.theme;
    let prefix = spec.id_prefix;
    let width = ui.available_width();
    let font = TextStyle::Button.resolve(ui.style());
    let spacing = ui.spacing().item_spacing.x;

    let title_w = if parts.title {
        // A side card is too narrow for a generous estimate: measure the title
        // in the size it is drawn in.
        let style = if spec.side.is_some() {
            panel_title_style()
        } else {
            TextStyle::Heading
        };
        let galley = ui.painter().layout_no_wrap(
            spec.header_title.to_owned(),
            style.resolve(ui.style()),
            theme.text_primary,
        );
        16.0 + galley.size().x + spacing * 2.0
    } else {
        0.0
    };
    let main = parts.instance.is_none_or(|instance| !instance.copy);
    let pin = main && spec.pinnable;
    let in_window = parts.placement == PanelPlacement::Window;
    // A pinned copy that can only float has nothing to switch.
    let switch = main || !ui.ctx().embed_viewports();
    let grab = if in_window {
        CursorIcon::Default
    } else {
        CursorIcon::Grab
    };
    let buttons = f32::from(u8::from(parts.collapse) + u8::from(parts.close) + u8::from(pin));
    // A pinned copy takes part of the row for its title, however long.
    let mut title_extra = 0.0;
    let mut instance_title_w = 0.0;
    let title_w = match parts.instance {
        Some(instance) => {
            let text_width = |text: &str| {
                ui.painter()
                    .layout_no_wrap(
                        text.to_owned(),
                        TextStyle::Heading.resolve(ui.style()),
                        theme.text_primary,
                    )
                    .size()
                    .x
            };
            // All that the header's own buttons leave.
            let room = width - 16.0 - spacing * 3.0 - buttons * (22.0 + spacing);
            instance_title_w = text_width(&instance.text).ceil().min(room.max(60.0));
            // The slots were sized for the static title.
            title_extra = (instance_title_w - text_width(spec.header_title)).max(0.0);
            16.0 + instance_title_w + spacing * 2.0
        }
        None => title_w,
    };
    let fixed = title_w + buttons * (22.0 + spacing) + spacing;

    let mut switcher = PlacementSwitcher {
        allowed: if main {
            spec.allowed
        } else {
            PINNED_PLACEMENTS
        },
        selected: Some(parts.placement),
        off: false,
        labelled: true,
    };
    // Labels only when they leave the slots plenty of room.
    if width < fixed + switcher.width(ui) + font.size * 26.0 + 60.0 {
        switcher.labelled = false;
    }
    // The slots were sized for a header without the pin button.
    let pin_w = if pin { 22.0 + spacing } else { 0.0 };
    let in_header = switch && width >= fixed + switcher.width(ui);
    let switcher_w = if in_header { switcher.width(ui) } else { 0.0 };
    frame.width = width - switcher_w - pin_w - title_extra;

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
                    icon.on_hover_cursor(grab);

                    let title = match parts.instance {
                        Some(instance) => {
                            show_instance_title(ui, theme, instance, instance_title_w)
                        }
                        None => ui.add(
                            Label::new(panel_title(spec.header_title, theme))
                                .selectable(false)
                                .sense(Sense::click()),
                        ),
                    }
                    .on_hover_cursor(grab);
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
                            .tooltip(&if in_window {
                                format!("Close [{}W]", primary_mod_label())
                            } else {
                                close_tooltip(spec, parts.collapse)
                            })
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
                            .tooltip(
                                spec.side
                                    .map_or("Collapse to Title Card", |card| card.toggle_tooltip),
                            )
                            .show(ui, theme);
                        if let Some(card) = spec.side {
                            frame.layout.register_rect(card.toggle_alias, chevron.rect);
                        }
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
                    if pin {
                        let document = (view.document)(cx);
                        let button = UiButton::new()
                            .icon(IconId::Pin)
                            .tooltip(&format!("Pin a copy for {document}"))
                            .show(ui, theme);
                        frame
                            .layout
                            .register_rect(format!("{prefix}.pin"), button.rect);
                        if button.clicked() {
                            event = Some(PanelEvent::Pin);
                        }
                    }
                    (view.header_actions)(cx, ui, frame);
                });
            });
        },
    );
    if parts.collapse && event.is_none() && bar.response.double_clicked() {
        event = Some(PanelEvent::Collapse);
    }
    if switch && !in_header {
        frame.width = width - pin_w - title_extra;
        ui.horizontal_wrapped(|ui| {
            event = event.or(show_switcher(ui, frame));
        });
    }
    event
}
