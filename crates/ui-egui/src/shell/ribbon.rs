// SPDX-License-Identifier: GPL-3.0-or-later
//! The floating toolbar card at the top of the canvas (ADR 0015): a row of
//! menus, a quick bar of the tools the user chose, and a context strip with
//! the active tool's options. It folds to menus only or to a small card.

use egui::{Align2, Area, Context, Id, Key, Margin, Modifiers, Order, Pos2, Rect, RichText, Ui};

use crate::app::FerroSchemUi;
use crate::app::types::{ShellLayoutSnapshot, SimRunStatus, ToolMenu};
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::menu::{DROPDOWN_WIDTH, dropdown, dropdown_max_height};
use crate::shell::ribbon_context::{has_context, show_context};
use crate::shell::ribbon_menus::{items, pick, show_customise, show_menu, show_overflow};
use crate::shell::tool_actions::{enabled, selected, toggles};
use crate::shell::toolbar::side_gap;
use crate::shell::tools::{Tool, ToolGroup, tool};
use crate::style::icons::IconId;
use crate::style::theme::UiTheme;

/// Below this room the menu row and context strip wrap.
const NARROW: f32 = 480.0;
/// Widest quick bar button (a toggle).
const BUTTON: f32 = 24.0;
/// Width egui gives a separator in a row, its own spacing included.
const SEPARATOR: f32 = 6.0;
/// The full card is never narrower than this, unless the canvas is.
const MIN_CARD_WIDTH: f32 = 640.0;
/// The customise popover holds rows of checkboxes, so it is wider than a menu.
const CUSTOMISE_WIDTH: f32 = 320.0;

/// Where the dropdowns hang from, found while drawing the card.
#[derive(Default)]
struct Anchors {
    menus: Vec<(ToolMenu, Rect)>,
    row: Option<Rect>,
    gear: Option<Rect>,
    overflow: Option<Rect>,
    overflow_tools: Vec<&'static Tool>,
}

pub(super) fn menu_title(menu: ToolMenu, schematic: bool) -> &'static str {
    match menu {
        ToolMenu::Document if schematic => "Schematic",
        ToolMenu::Document => "Symbol",
        ToolMenu::View => "View",
        ToolMenu::Edit => "Edit",
        ToolMenu::Inspect => "Inspect",
        ToolMenu::Simulate => "Simulate",
    }
}

fn menu_slug(menu: ToolMenu) -> &'static str {
    match menu {
        ToolMenu::Document => "document",
        ToolMenu::View => "view",
        ToolMenu::Edit => "edit",
        ToolMenu::Inspect => "inspect",
        ToolMenu::Simulate => "simulate",
    }
}

/// Menus shown for the active document. Symbols have no `Simulate`.
pub(super) fn menus(schematic: bool) -> Vec<ToolMenu> {
    let mut all = vec![
        ToolMenu::Document,
        ToolMenu::View,
        ToolMenu::Edit,
        ToolMenu::Inspect,
    ];
    if schematic {
        all.push(ToolMenu::Simulate);
    }
    all
}

/// Floating toolbar card anchored below the top app bar.
pub fn show_floating_ribbon(
    ui_state: &mut FerroSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    canvas_rect: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let popup_was_open = ctx.memory(|m| m.any_popup_open());
    handle_keys(ui_state, ctx);
    // The card hangs centred from the top of the canvas and sizes itself to
    // its contents, from a minimum width up to the canvas less a margin.
    let gap = side_gap(canvas_rect);
    let pos = Pos2::new(canvas_rect.center().x, canvas_rect.top() + gap);
    let max_outer = (canvas_rect.width() - gap * 2.0).max(0.0);
    let mut anchors = Anchors::default();
    // ui-components: allow: the floating toolbar card owns its own area
    let area = Area::new(Id::new("floating_ribbon"))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_TOP)
        .fixed_pos(pos)
        // A short first guess, so the very first frame, which only measures
        // the card, never claims clicks far down the canvas.
        .default_size(egui::Vec2::new(MIN_CARD_WIDTH.min(max_outer), 32.0))
        .show(ctx, |ui| {
            ui.set_max_width(max_outer);
            ui.set_clip_rect(ui.clip_rect().intersect(canvas_rect));
            if ui_state.toolbar_prefs.collapsed {
                show_collapsed(ui, ui_state, theme, layout);
            } else {
                show_card(ui, ui_state, theme, layout, max_outer, &mut anchors);
            }
        });
    layout.ribbon_rect = Some(area.response.rect);
    show_dropdowns(ui_state, ctx, theme, layout, &anchors, popup_was_open);
}

fn show_collapsed(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    theme
        .card_frame()
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            let expand = UiButton::new()
                .icon(IconId::ChevronDown)
                .label("Tools")
                .show(ui, theme)
                .on_hover_text("Show the toolbar");
            if expand.clicked() {
                // Unfolding goes back to the full card.
                ui_state.toolbar_prefs.collapsed = false;
                ui_state.toolbar_prefs.quick_bar_shown = true;
            }
            layout.register_rect("toolbar.expand", expand.rect);
        });
}

/// Row widths measured on the last frame, used to centre the menu row over the
/// quick bar and to correct the quick bar's width estimate.
#[derive(Clone, Copy, Default)]
struct RowWidths {
    menu: f32,
    quick: f32,
    context: f32,
    /// Room the quick bar was given, and how far it overran that room.
    quick_room: f32,
    quick_excess: f32,
}

fn show_card(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    max_outer: f32,
    anchors: &mut Anchors,
) {
    let frame = theme.card_frame().inner_margin(Margin::symmetric(8, 6));
    let room = (max_outer - frame.inner_margin.sum().x - 2.0).max(0.0);
    let widths_id = Id::new("floating_ribbon_rows");
    let last: RowWidths = ui.ctx().data(|d| d.get_temp(widths_id)).unwrap_or_default();
    let mut now = RowWidths::default();
    let quick_shown = ui_state.toolbar_prefs.quick_bar_shown;
    frame.show(ui, |ui| {
        ui.set_max_width(room);
        // Only the full card keeps the minimum width; menus only hugs its row.
        let min_width = if quick_shown {
            MIN_CARD_WIDTH.min(room)
        } else {
            0.0
        };
        ui.set_min_width(min_width);
        // Rows hug their content; they wrap only where the canvas is narrow.
        let narrow = room < NARROW;
        // The menu row sits centred over the tool groups, using last frame's
        // widths since an area only knows its size after drawing.
        let card_width = min_width
            .max(last.menu)
            .max(last.quick)
            .max(last.context)
            .min(room);
        let pad = if narrow {
            0.0
        } else {
            ((card_width - last.menu) * 0.5).max(0.0).floor()
        };
        let row = ui
            .horizontal(|ui| {
                ui.add_space(pad);
                if narrow {
                    ui.horizontal_wrapped(|ui| show_menu_row(ui, ui_state, theme, layout, anchors))
                } else {
                    ui.horizontal(|ui| show_menu_row(ui, ui_state, theme, layout, anchors))
                }
            })
            .inner;
        now.menu = row.response.rect.width();
        anchors.row = Some(row.response.rect);
        if quick_shown {
            ui.add_space(2.0);
            // When the estimate overran this room on an earlier frame, give
            // the bar that much less, so groups move into the overflow menu
            // instead of past the card's edge.
            let excess = if (last.quick_room - room).abs() < 1.0 {
                last.quick_excess
            } else {
                0.0
            };
            let quick_room = (room - excess).max(0.0);
            let bar = ui
                .horizontal(|ui| show_quick_bar(ui, ui_state, theme, layout, quick_room, anchors));
            now.quick = bar.response.rect.width();
            now.quick_room = room;
            now.quick_excess = excess + (now.quick - quick_room).max(0.0);
        }
        if has_context(ui_state) {
            ui.add_space(2.0);
            let context = if narrow {
                ui.horizontal_wrapped(|ui| show_context(ui, ui_state, theme, layout))
            } else {
                ui.horizontal(|ui| show_context(ui, ui_state, theme, layout))
            };
            now.context = context.response.rect.width();
        }
    });
    let moved = (now.menu - last.menu).abs() > 0.5
        || (now.quick - last.quick).abs() > 0.5
        || (now.context - last.context).abs() > 0.5
        || (now.quick_excess - last.quick_excess).abs() > 0.5;
    ui.ctx().data_mut(|d| d.insert_temp(widths_id, now));
    if moved {
        ui.ctx().request_repaint();
    }
}

fn hover_opened_id() -> egui::Id {
    egui::Id::new("toolbar_menu_hover_opened")
}

/// The menu that hover switched to, until it is clicked or every menu closes.
fn hover_opened(ui: &Ui) -> Option<ToolMenu> {
    ui.data(|d| d.get_temp::<Option<ToolMenu>>(hover_opened_id()))
        .flatten()
}

fn set_hover_opened(ui: &Ui, menu: Option<ToolMenu>) {
    ui.data_mut(|d| d.insert_temp(hover_opened_id(), menu));
}

fn show_menu_row(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    anchors: &mut Anchors,
) {
    let schematic = ui_state.session.document.as_schematic().is_some();
    let pointer_moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
    if ui_state.toolbar_menu.open.is_none() {
        set_hover_opened(ui, None);
    }
    for menu in menus(schematic) {
        let open = ui_state.toolbar_menu.open == Some(menu);
        let mut title = RichText::new(menu_title(menu, schematic));
        if menu == ToolMenu::Simulate && ui_state.waveform_ui.unread_probes > 0 {
            title = title.color(theme.accent);
        }
        let response = ui.selectable_label(open, title);
        if response.clicked() {
            // A menu that hover just opened stays open on the click that follows.
            let keep = open && hover_opened(ui) == Some(menu);
            set_hover_opened(ui, None);
            let menu_state = &mut ui_state.toolbar_menu;
            menu_state.open = if open && !keep { None } else { Some(menu) };
            menu_state.cursor = None;
            menu_state.customise = false;
            menu_state.overflow = false;
        } else if response.hovered()
            && pointer_moved
            && ui_state.toolbar_menu.open.is_some()
            && !open
        {
            // Only a moving pointer switches menus, so a pointer resting on a
            // title does not take over from F10 and the arrow keys.
            ui_state.toolbar_menu.open = Some(menu);
            ui_state.toolbar_menu.cursor = None;
            set_hover_opened(ui, Some(menu));
        }
        layout.register_rect(format!("toolbar.menu.{}", menu_slug(menu)), response.rect);
        anchors.menus.push((menu, response.rect));
    }
    ui.separator();
    let search = UiButton::new()
        .icon(IconId::Search)
        .tooltip("Search commands [Ctrl/Cmd+K]")
        .selected(ui_state.command_palette_open)
        .show(ui, theme);
    if search.clicked() {
        ui_state.toggle_command_palette();
    }
    layout.register_rect("ribbon.search_commands", search.rect);
    let gear = UiButton::new()
        .icon(IconId::Gear)
        .tooltip("Customise the quick bar")
        .selected(ui_state.toolbar_menu.customise)
        .show(ui, theme);
    if gear.clicked() {
        let menu_state = &mut ui_state.toolbar_menu;
        menu_state.customise = !menu_state.customise;
        menu_state.open = None;
        menu_state.overflow = false;
    }
    layout.register_rect("toolbar.customise", gear.rect);
    anchors.gear = Some(gear.rect);
    // The fold button steps down: full card, then menus only, then the small
    // folded card. With the quick bar hidden, a second button brings it back.
    let quick_shown = ui_state.toolbar_prefs.quick_bar_shown;
    if !quick_shown {
        let unfold = UiButton::new()
            .icon(IconId::ChevronDown)
            .tooltip("Show the quick bar")
            .show(ui, theme);
        if unfold.clicked() {
            ui_state.toolbar_prefs.quick_bar_shown = true;
        }
        layout.register_rect("toolbar.show_quick_bar", unfold.rect);
    }
    let tip = if quick_shown {
        "Hide the quick bar, keep the menus"
    } else {
        "Fold the toolbar"
    };
    let fold = UiButton::new()
        .icon(IconId::ChevronUp)
        .tooltip(tip)
        .show(ui, theme);
    if fold.clicked() {
        if quick_shown {
            ui_state.toolbar_prefs.quick_bar_shown = false;
        } else {
            ui_state.toolbar_prefs.collapsed = true;
            ui_state.toolbar_menu = Default::default();
        }
    }
    layout.register_rect("toolbar.collapse", fold.rect);
}

/// The quick bar's groups for the active document, in the user's order.
fn quick_groups(ui_state: &FerroSchemUi) -> Vec<(ToolGroup, Vec<&'static Tool>)> {
    let schematic = ui_state.session.document.as_schematic().is_some();
    let prefs = &ui_state.toolbar_prefs;
    prefs
        .group_order()
        .into_iter()
        .map(|group| {
            let tools = prefs
                .quick_bar
                .iter()
                .filter_map(|id| tool(id))
                .filter(|t| t.group == group && t.applies(schematic))
                // Drawing tools sit on the quick bar of symbols only; in a
                // schematic they stay in the Schematic menu.
                .filter(|t| !(schematic && t.group == ToolGroup::Draw))
                .collect::<Vec<_>>();
            (group, tools)
        })
        .filter(|(_, tools)| !tools.is_empty())
        .collect()
}

fn show_quick_bar(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    room: f32,
    anchors: &mut Anchors,
) {
    let groups = quick_groups(ui_state);
    let spacing = ui.spacing().item_spacing.x;
    let button = BUTTON + spacing;
    let divider = SEPARATOR + spacing;
    let font = egui::TextStyle::Small.resolve(ui.style());
    let label_width = |group: ToolGroup| {
        ui.fonts(|f| {
            f.layout_no_wrap(group.label().to_owned(), font.clone(), theme.text_muted)
                .size()
                .x
        }) + ui.spacing().item_spacing.x
    };
    let width = |labels: bool, group: &(ToolGroup, Vec<&Tool>)| {
        group.1.len() as f32 * button + if labels { label_width(group.0) } else { 0.0 }
    };
    let total = |labels: bool| -> f32 {
        groups.iter().map(|g| width(labels, g)).sum::<f32>()
            + divider * groups.len().saturating_sub(1) as f32
    };
    let labels = total(true) <= room;
    // Groups that do not fit go into the overflow menu, never off the bar.
    let mut used = 0.0;
    let mut kept = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        let gap = if kept.is_empty() { 0.0 } else { divider };
        let rest_needs_overflow = index + 1 < groups.len();
        let reserve = if rest_needs_overflow {
            button + divider
        } else {
            0.0
        };
        let need = used + gap + width(labels, group);
        let fits = need + reserve <= room || (!rest_needs_overflow && need <= room);
        if fits && anchors.overflow_tools.is_empty() {
            used = need;
            kept.push(group);
        } else {
            anchors.overflow_tools.extend(group.1.iter().copied());
        }
    }
    for (index, (group, tools)) in kept.iter().enumerate() {
        if index > 0 {
            ui.separator();
        }
        if labels {
            ui.label(RichText::new(group.label()).small().color(theme.text_muted));
        }
        for t in tools {
            quick_button(ui, ui_state, t, theme, layout);
        }
    }
    if !anchors.overflow_tools.is_empty() {
        if !kept.is_empty() {
            ui.separator();
        }
        let more = ui
            .selectable_label(ui_state.toolbar_menu.overflow, "»")
            .on_hover_text("More tools");
        if more.clicked() {
            let menu_state = &mut ui_state.toolbar_menu;
            menu_state.overflow = !menu_state.overflow;
            menu_state.open = None;
            menu_state.customise = false;
        }
        layout.register_rect("toolbar.overflow", more.rect);
        anchors.overflow = Some(more.rect);
    }
}

fn quick_button(
    ui: &mut Ui,
    ui_state: &mut FerroSchemUi,
    t: &Tool,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    let Some(mut icon) = t.icon else {
        return;
    };
    let running = matches!(ui_state.sim_ui.status, SimRunStatus::Running { .. });
    let stop = t.id == "sim.run" && running;
    let mut name = t.tooltip(t.label);
    if stop {
        icon = IconId::Stop;
        name = "Stop".to_owned();
    }
    let state = enabled(ui_state, t);
    let mut button = UiButton::new().icon(icon).enabled(state.is_ok());
    if toggles(t) {
        button = button.selected(selected(ui_state, t));
    }
    if stop {
        button = button.variant(ButtonVariant::Danger).selected(true);
    }
    let tip = match state {
        Ok(()) => name,
        Err(reason) => format!("{name}: {reason}"),
    };
    let response = if t.id == "sim.run" && !stop {
        button.tooltip(&tip).paint(ui, theme.accent)
    } else {
        button.tooltip(&tip).show(ui, theme)
    };
    let id = if stop {
        "ribbon.sim.stop".to_owned()
    } else {
        t.control_id()
    };
    layout.register_rect(id, response.rect);
    if response.clicked() {
        pick(ui_state, ui.ctx(), t);
    }
}

fn show_dropdowns(
    ui_state: &mut FerroSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    anchors: &Anchors,
    popup_was_open: bool,
) {
    let mut drop_rect = None;
    let menu_state = ui_state.toolbar_menu;
    if let Some(menu) = menu_state.open {
        match anchors.menus.iter().find(|(m, _)| *m == menu) {
            Some((_, anchor)) => {
                let shown = dropdown(
                    ctx,
                    Id::new("toolbar_menu_dropdown"),
                    *anchor,
                    theme,
                    DROPDOWN_WIDTH,
                    true,
                    |ui| show_menu(ui, ui_state, menu, theme, layout),
                );
                drop_rect = Some(shown.response.rect);
                if let Some(t) = shown.inner {
                    pick(ui_state, ctx, t);
                }
            }
            None => ui_state.toolbar_menu.open = None,
        }
    } else if menu_state.customise {
        if let Some(anchor) = anchors.gear {
            // The tool list scrolls; Restore defaults stays in view under it.
            let list_height = (dropdown_max_height(ctx, anchor) - 80.0).max(120.0);
            let shown = dropdown(
                ctx,
                Id::new("toolbar_customise"),
                anchor,
                theme,
                CUSTOMISE_WIDTH,
                false,
                |ui| {
                    show_customise(ui, ui_state, theme, layout, list_height);
                },
            );
            drop_rect = Some(shown.response.rect);
        }
    } else if menu_state.overflow {
        match anchors.overflow {
            Some(anchor) => {
                let shown = dropdown(
                    ctx,
                    Id::new("toolbar_overflow"),
                    anchor,
                    theme,
                    DROPDOWN_WIDTH,
                    true,
                    |ui| show_overflow(ui, ui_state, &anchors.overflow_tools, theme, layout),
                );
                drop_rect = Some(shown.response.rect);
                if let Some(t) = shown.inner {
                    pick(ui_state, ctx, t);
                }
            }
            None => ui_state.toolbar_menu.overflow = false,
        }
    }
    // A press anywhere else closes what is open; a press in a list that a
    // dropdown opened (the analysis mode) does not.
    let Some(drop_rect) = drop_rect else {
        return;
    };
    let pressed = ctx.input(|i| {
        i.pointer
            .interact_pos()
            .filter(|_| i.pointer.primary_clicked())
    });
    let on_toolbar = |pos: Pos2| {
        drop_rect.contains(pos)
            || anchors.row.is_some_and(|r| r.contains(pos))
            || anchors.overflow.is_some_and(|r| r.contains(pos))
    };
    if let Some(pos) = pressed
        && !on_toolbar(pos)
        && !popup_was_open
    {
        let menu_state = &mut ui_state.toolbar_menu;
        menu_state.open = None;
        menu_state.cursor = None;
        menu_state.customise = false;
        menu_state.overflow = false;
    }
}

/// `F10` opens the first menu; arrows move between menus and items, Enter
/// runs the item, Esc closes.
fn handle_keys(ui_state: &mut FerroSchemUi, ctx: &Context) {
    let schematic = ui_state.session.document.as_schematic().is_some();
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F10)) {
        let menu_state = &mut ui_state.toolbar_menu;
        if menu_state.open.is_some() {
            menu_state.open = None;
            menu_state.cursor = None;
        } else {
            ui_state.toolbar_prefs.collapsed = false;
            menu_state.open = Some(ToolMenu::Document);
            menu_state.cursor = Some(0);
            menu_state.customise = false;
            menu_state.overflow = false;
        }
        return;
    }
    let Some(menu) = ui_state.toolbar_menu.open else {
        if (ui_state.toolbar_menu.customise || ui_state.toolbar_menu.overflow)
            && ctx.input(|i| i.key_pressed(Key::Escape))
        {
            ui_state.toolbar_menu.customise = false;
            ui_state.toolbar_menu.overflow = false;
        }
        return;
    };
    // A list opened inside the menu closes first.
    if ctx.input(|i| i.key_pressed(Key::Escape)) && !ctx.memory(|m| m.any_popup_open()) {
        ui_state.toolbar_menu.open = None;
        ui_state.toolbar_menu.cursor = None;
        return;
    }
    let all = menus(schematic);
    let at = all.iter().position(|m| *m == menu).unwrap_or(0);
    let take = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    if take(Key::ArrowRight) {
        ui_state.toolbar_menu.open = all.get((at + 1) % all.len()).copied();
        ui_state.toolbar_menu.cursor = Some(0);
        return;
    }
    if take(Key::ArrowLeft) {
        ui_state.toolbar_menu.open = all.get((at + all.len() - 1) % all.len()).copied();
        ui_state.toolbar_menu.cursor = Some(0);
        return;
    }
    let list = items(ui_state, menu);
    if list.is_empty() {
        return;
    }
    let last = list.len() - 1;
    if take(Key::ArrowDown) {
        let next = ui_state
            .toolbar_menu
            .cursor
            .map_or(0, |c| (c + 1).min(last));
        ui_state.toolbar_menu.cursor = Some(next);
    }
    if take(Key::ArrowUp) {
        let next = ui_state
            .toolbar_menu
            .cursor
            .map_or(0, |c| c.saturating_sub(1));
        ui_state.toolbar_menu.cursor = Some(next);
    }
    if take(Key::Enter)
        && let Some(t) = ui_state
            .toolbar_menu
            .cursor
            .and_then(|c| list.get(c).copied())
        && enabled(ui_state, t).is_ok()
    {
        pick(ui_state, ctx, t);
    }
}
