// SPDX-License-Identifier: GPL-3.0-or-later
//! The phone's own controls ([the plan](../../../../plan/mobile-browser-layout.md),
//! section 3): the bottom tool dock, the Tools sheet, the selection bar, the
//! round Fit button, and Browser, Inspector, ERC and Find as sheets. Only drawn in the
//! phone size class; every command is the toolbar's own.
//!
//! Held sideways, the phone is short: the dock becomes a rail on the right
//! edge with the same slots, but not Undo, which its top bar has. The selection
//! bar runs down beside it, and sheets open from the right ([`Sheet`] decides
//! that on its own).

use egui::{Align2, Area, Context, Id, Order, Rect, Ui, Vec2};

use crate::app::LunarSchemUi;
use crate::app::types::{ActiveTool, ShellLayoutSnapshot};
use crate::components::button::stacked_button;
use crate::components::panel::{PanelFrame, PanelId, PanelPlacement, spec};
use crate::components::search_box::SearchBox;
use crate::components::sheet::{Sheet, SheetStop};
use crate::shell::panels_ui::panel_content;
use crate::shell::ribbon::{menu_title, menus as tool_menus};
use crate::shell::ribbon_menus::menu_row_sized;
use crate::shell::tool_actions;
use crate::shell::tools::{TOOLS, Tool, menu_tools, tool};
use crate::style::icons::{IconId, paint_icon};
use crate::style::layout::SizeClass;
use crate::style::theme::UiTheme;

/// Height of the bottom tool dock.
pub(crate) const DOCK_HEIGHT: f32 = 60.0;
/// Width of the rail the dock becomes on a phone held sideways.
pub(crate) const RAIL_WIDTH: f32 = 64.0;
/// Slots in the dock, and in the rail, which is short: Undo is in the top bar there.
const DOCK_SLOTS: f32 = 6.0;
const RAIL_SLOTS: f32 = 5.0;
/// One slot of the dock or the selection bar.
const SLOT: Vec2 = Vec2::new(56.0, 48.0);
/// Gap between the canvas edge and what floats over it.
const MARGIN: f32 = 8.0;
/// Size of the round Fit button.
const FIT_SIZE: f32 = 44.0;
/// Height of a row in the Tools sheet.
const SHEET_ROW: f32 = 40.0;

/// Whether the window is in the phone size class.
pub(crate) fn is_phone(ctx: &Context) -> bool {
    SizeClass::of_ctx(ctx) == SizeClass::Phone
}

/// Whether the window `ctx` draws into is a phone held sideways.
pub(crate) fn is_sideways(ctx: &Context) -> bool {
    SizeClass::sideways_ctx(ctx)
}

/// The panels that become sheets on a phone: the side panels, and the two
/// whose results are stepped through on the canvas, which stays in view.
const SIDE_SHEETS: [PanelId; 6] = [
    PanelId::Workspace,
    PanelId::Browser,
    PanelId::Inspector,
    PanelId::Erc,
    PanelId::FindReplace,
    PanelId::History,
];

/// Put a sheet's panel away: the side panels stay open as a collapsed card
/// for a larger window, the others close.
fn put_away(ui_state: &mut LunarSchemUi, id: PanelId) {
    if spec(id).closable {
        ui_state.close_panel(id);
    } else {
        ui_state.set_panel_collapsed(id, true);
    }
}

/// The bottom tool dock: Select, Wire, Part, Undo, Files and Tools. Drawn before
/// the canvas, which takes the space above it. On a phone held sideways the
/// same slots but Undo stand in a rail on the right edge, and the canvas takes the
/// space to its left.
pub(crate) fn show_phone_dock(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
) {
    if is_sideways(ctx) {
        let shown = egui::SidePanel::right("phone_rail")
            .exact_width(RAIL_WIDTH)
            .resizable(false)
            .frame(
                theme
                    .bar_frame()
                    .inner_margin(egui::Margin::symmetric(4, 6)),
            )
            .show(ctx, |ui| {
                let height = (ui.available_height() / RAIL_SLOTS).min(SLOT.y + 8.0);
                let size = Vec2::new(SLOT.x.min(ui.available_width()), height);
                let gap = (ui.available_height() - height * RAIL_SLOTS).max(0.0) * 0.5;
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space(gap);
                    dock_slots(ui_state, ui, ctx, theme, layout, size);
                });
            });
        layout.register_rect("phone.rail", shown.response.rect);
        return;
    }
    egui::TopBottomPanel::bottom("phone_dock")
        .exact_height(DOCK_HEIGHT)
        .frame(theme.bar_frame())
        .show(ctx, |ui| {
            let width = (ui.available_width() / DOCK_SLOTS).min(96.0);
            let size = Vec2::new(width, SLOT.y.min(ui.available_height()));
            let gap = (ui.available_width() - width * DOCK_SLOTS).max(0.0) * 0.5;
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(gap);
                dock_slots(ui_state, ui, ctx, theme, layout, size);
            });
        });
}

/// The slots of the dock or the rail, in the layout `ui` has: a row or a column.
fn dock_slots(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    size: Vec2,
) {
    for id in ["tool.select", "tool.wire"] {
        let Some(tool) = tool(id) else { continue };
        dock_tool(ui_state, ui, ctx, theme, layout, tool, size);
    }
    // Part opens the part picker page; picking a part arms Place.
    let placing = ui_state.active_tool == ActiveTool::Place || ui_state.component_picker.open;
    let has_schematic = ui_state.has_schematic();
    let part = stacked_button(
        ui,
        size,
        IconId::Resistor,
        "Part",
        placing,
        has_schematic,
        theme,
    );
    if part.clicked() {
        open_part_picker(ui_state);
    }
    layout.register_rect("phone.dock.part", part.rect);
    if !is_sideways(ctx) {
        let can_undo = ui_state.step_label(false).is_some();
        let undo = stacked_button(ui, size, IconId::Undo, "Undo", false, can_undo, theme);
        if undo.clicked() {
            ui_state.execute_palette_command("edit.undo");
        }
        layout.register_rect("phone.dock.undo", undo.rect);
    }
    // Files opens the workspace's files, or offers to open a workspace when there is none.
    let files_open = ui_state.panel_open_here(PanelId::Workspace)
        && ui_state
            .panels
            .is_expanded(PanelId::Workspace, has_schematic);
    let files = stacked_button(ui, size, IconId::Folder, "Files", files_open, true, theme);
    if files.clicked() {
        set_tools_open(ui_state, false);
        ui_state.canvas_menu = None;
        if files_open {
            put_away(ui_state, PanelId::Workspace);
        } else {
            ui_state.open_panel(PanelId::Workspace);
        }
    }
    layout.register_rect("phone.dock.files", files.rect);
    let open = ui_state.phone_tools_open;
    let more = stacked_button(ui, size, IconId::LayoutGrid, "Tools", open, true, theme);
    if more.clicked() {
        set_tools_open(ui_state, !open);
    }
    layout.register_rect("phone.dock.tools", more.rect);
}

fn dock_tool(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    ctx: &Context,
    theme: &UiTheme,
    layout: &mut ShellLayoutSnapshot,
    tool: &'static Tool,
    size: Vec2,
) {
    let on = tool_actions::selected(ui_state, tool);
    let enabled = tool_actions::enabled(ui_state, tool).is_ok();
    let icon = tool.icon.unwrap_or(IconId::Select);
    let response = stacked_button(ui, size, icon, tool.label, on, enabled, theme);
    if response.clicked() {
        tool_actions::run(ui_state, ctx, tool);
    }
    layout.register_rect(format!("phone.dock.{}", tool.id), response.rect);
}

/// Open the part picker page, putting away any other sheet.
fn open_part_picker(ui_state: &mut LunarSchemUi) {
    set_tools_open(ui_state, false);
    for id in SIDE_SHEETS {
        if ui_state.panels.is_expanded(id, ui_state.has_schematic()) {
            put_away(ui_state, id);
        }
    }
    ui_state.canvas_menu = None;
    ui_state.open_component_picker();
    // The keyboard would cover half the list; a tap on the search box opens it.
    ui_state.component_picker.focus_search_pending = false;
}

/// Where sheets go: from the top of the canvas down over the dock to the
/// bottom of the screen, or to the top of the phone's keyboard while it shows.
/// Held sideways, they reach over the rail to the right edge of the screen.
pub(crate) fn sheet_bounds(ctx: &Context, canvas: Rect, keyboard_inset: f32) -> Rect {
    let screen = ctx.screen_rect();
    let bottom = (screen.bottom() - keyboard_inset.max(0.0)).max(canvas.top() + 120.0);
    let right = if is_sideways(ctx) {
        screen.right()
    } else {
        canvas.right()
    };
    Rect::from_min_max(
        egui::pos2(canvas.left(), canvas.top()),
        egui::pos2(right, bottom),
    )
}

/// Keep the text field being typed in above the phone's keyboard: when a
/// field inside the scroll area `ui` gains focus, or the keyboard opens over
/// it, scroll it to the middle. Call at the end of the scroll area's body.
pub(crate) fn keep_focused_field_in_view(ui: &mut Ui, visible: Rect) {
    let ctx = ui.ctx().clone();
    let Some(focused) = ctx.memory(|m| m.focused()) else {
        return;
    };
    let Some(field) = ctx.read_response(focused) else {
        return;
    };
    if !ui.clip_rect().intersects(field.rect.expand(1.0)) && !ui.min_rect().intersects(field.rect) {
        return;
    }
    let seen_id = Id::new("phone_focused_field_seen");
    let seen: Option<(Id, i32)> = ctx.data(|d| d.get_temp(seen_id));
    let bottom = visible.bottom().round() as i32;
    if seen == Some((focused, bottom)) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(seen_id, (focused, bottom)));
    if field.rect.top() < visible.top() || field.rect.bottom() > visible.bottom() {
        ui.scroll_to_rect(field.rect, Some(egui::Align::Center));
    }
}

/// Open or close the Tools sheet. Only one sheet shows at a time.
fn set_tools_open(ui_state: &mut LunarSchemUi, open: bool) {
    ui_state.phone_tools_open = open;
    if open {
        ui_state.canvas_menu = None;
        for id in SIDE_SHEETS {
            if ui_state.panels.is_expanded(id, ui_state.has_schematic()) {
                ui_state.set_panel_collapsed(id, true);
            }
        }
    } else {
        ui_state.phone_tools_query.clear();
    }
}

/// What floats over a phone's canvas: the selection bar, the Fit button and
/// the sheets.
pub(crate) fn show_phone_overlays(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    canvas: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let sheet = side_sheet(ui_state);
    // A sheet or quick-open overlay covers the bottom of the canvas, so the bar waits until it closes.
    let bar = if sheet.is_none()
        && !ui_state.phone_tools_open
        && !ui_state.component_picker.open
        && !ui_state.workspace_ui.quick_open.open
    {
        show_selection_bar(ui_state, ctx, theme, canvas, layout)
    } else {
        None
    };
    show_fit_button(ui_state, ctx, theme, canvas, bar, layout);
    let bounds = sheet_bounds(ctx, canvas, ui_state.keyboard_inset);
    if !ui_state.workspace_ui.quick_open.open
        && !ui_state.component_picker.open
        && let Some(id) = sheet
    {
        show_side_sheet(ui_state, ctx, theme, id, bounds, layout);
    }
    if ui_state.phone_tools_open {
        show_tools_sheet(ui_state, ctx, theme, bounds, layout);
    }
}

/// One button of the selection bar.
enum Action {
    Tool(&'static str),
    Properties,
    /// Open the part picker page to place another part.
    Part,
    /// Drop the part waiting on the canvas, and keep placing.
    Drop,
    /// End the wire being drawn and stay in the wire tool.
    Done,
    /// Drop what is under way and go back to Select.
    Cancel,
}

/// What the selection bar offers now, if anything.
fn bar_actions(ui_state: &LunarSchemUi) -> Vec<Action> {
    match ui_state.active_tool {
        ActiveTool::Wire => vec![Action::Done, Action::Cancel],
        ActiveTool::Place => vec![
            Action::Part,
            Action::Tool("edit.rotate"),
            Action::Tool("edit.mirror"),
            Action::Drop,
            Action::Cancel,
        ],
        ActiveTool::Paste | ActiveTool::Move => vec![
            Action::Tool("edit.rotate"),
            Action::Tool("edit.mirror"),
            Action::Cancel,
        ],
        _ if ui_state.session.selection.is_empty() => Vec::new(),
        _ => vec![
            Action::Tool("edit.rotate"),
            Action::Tool("edit.mirror"),
            Action::Tool("edit.move"),
            Action::Tool("edit.copy"),
            Action::Tool("edit.delete"),
            Action::Properties,
        ],
    }
}

/// The row above the dock with what can be done to the selection, or with
/// the wire or part under way; held sideways, a column beside the rail.
/// Returns where it was drawn.
fn show_selection_bar(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    canvas: Rect,
    layout: &mut ShellLayoutSnapshot,
) -> Option<Rect> {
    let actions = bar_actions(ui_state);
    if actions.is_empty() {
        return None;
    }
    let mut chosen = None;
    let mut buttons = |ui: &mut Ui, layout: &mut ShellLayoutSnapshot| {
        for (index, action) in actions.iter().enumerate() {
            let (icon, label, enabled, key) = action_face(ui_state, action);
            let response = stacked_button(ui, SLOT, icon, label, false, enabled, theme);
            if response.clicked() {
                chosen = Some(index);
            }
            layout.register_rect(format!("phone.bar.{key}"), response.rect);
        }
    };
    let shown = if is_sideways(ctx) {
        // Beside the rail, running down the canvas's right edge.
        let max_height = (canvas.height() - MARGIN * 2.0).max(SLOT.y);
        // ui-components: allow: the selection bar is a fixed canvas overlay, like the nav pill
        Area::new(Id::new("phone_selection_bar"))
            .order(Order::Foreground)
            .default_width(SLOT.x + 12.0)
            .pivot(Align2::RIGHT_CENTER)
            .fixed_pos(egui::pos2(canvas.right() - MARGIN, canvas.center().y))
            .show(ctx, |ui| {
                theme.pill_frame().show(ui, |ui| {
                    ui.set_max_height(max_height - 24.0);
                    egui::ScrollArea::vertical()
                        .id_salt("phone_selection_bar_scroll")
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                buttons(ui, layout);
                            });
                        });
                });
            })
    } else {
        let max_width = (canvas.width() - MARGIN * 2.0).max(SLOT.x);
        // ui-components: allow: the selection bar is a fixed canvas overlay, like the nav pill
        Area::new(Id::new("phone_selection_bar"))
            .order(Order::Foreground)
            .default_height(SLOT.y + 12.0)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(canvas.center().x, canvas.bottom() - MARGIN))
            .show(ctx, |ui| {
                theme.pill_frame().show(ui, |ui| {
                    ui.set_max_width(max_width - 24.0);
                    egui::ScrollArea::horizontal()
                        .id_salt("phone_selection_bar_scroll")
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                buttons(ui, layout);
                            });
                        });
                });
            })
    };
    let rect = shown.response.rect;
    layout.register_rect("phone.bar", rect);
    if let Some(action) = chosen.and_then(|i| actions.get(i)) {
        match action {
            Action::Tool(id) => {
                if let Some(tool) = tool(id) {
                    tool_actions::run(ui_state, ctx, tool);
                }
            }
            Action::Properties => ui_state.open_panel(PanelId::Inspector),
            Action::Part => open_part_picker(ui_state),
            Action::Drop => ui_state.drop_touch_ghost(),
            Action::Done => {
                ui_state.wire_draw.start = None;
                ui_state.wire_draw.elbow_locked = false;
            }
            Action::Cancel => {
                ui_state.cancel_canvas_work();
                ui_state.set_tool(ActiveTool::Select);
            }
        }
    }
    Some(rect)
}

/// Icon, label, whether it can be pressed now, and the control id's last part.
fn action_face(
    ui_state: &LunarSchemUi,
    action: &Action,
) -> (IconId, &'static str, bool, &'static str) {
    match action {
        Action::Tool(id) => {
            let Some(tool) = tool(id) else {
                return (IconId::Info, "?", false, "missing");
            };
            let enabled = tool_actions::enabled(ui_state, tool).is_ok();
            let (icon, label) = match tool.id {
                "edit.rotate" => (IconId::RotateCw, "Rotate"),
                "edit.mirror" => (IconId::FlipH, "Mirror"),
                "edit.move" => (IconId::Select, "Move"),
                "edit.copy" => (IconId::Duplicate, "Copy"),
                "edit.delete" => (IconId::Trash, "Delete"),
                _ => (tool.icon.unwrap_or(IconId::Info), tool.label),
            };
            (icon, label, enabled, tool.id)
        }
        Action::Properties => (IconId::Sliders, "Properties", true, "properties"),
        Action::Part => (IconId::Resistor, "Part", true, "part"),
        Action::Drop => (
            IconId::Place,
            "Place",
            ui_state.place_tool.touch_ghost.is_some(),
            "drop",
        ),
        Action::Done => (
            IconId::Wire,
            "Done",
            ui_state.wire_draw.start.is_some(),
            "done",
        ),
        Action::Cancel => (IconId::Close, "Cancel", true, "cancel"),
    }
}

/// The round Fit button at the canvas's bottom right, in place of the zoom pill.
fn show_fit_button(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    canvas: Rect,
    bar: Option<Rect>,
    layout: &mut ShellLayoutSnapshot,
) {
    // Held sideways, the bar runs down the right edge, so Fit moves to its left;
    // upright, it moves up above the bar.
    let corner = match bar {
        Some(bar) if is_sideways(ctx) => egui::pos2(bar.left(), canvas.bottom()),
        Some(bar) => egui::pos2(canvas.right(), bar.top()),
        None => canvas.right_bottom(),
    } - Vec2::splat(MARGIN);
    // ui-components: allow: the Fit button is a fixed canvas overlay, like the nav pill
    let shown = Area::new(Id::new("phone_fit_button"))
        .order(Order::Foreground)
        .pivot(Align2::RIGHT_BOTTOM)
        .fixed_pos(corner)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface_card)
                .stroke(egui::Stroke::new(1.0_f32, theme.border_subtle))
                .corner_radius(egui::CornerRadius::same(255))
                .show(ui, |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(FIT_SIZE), egui::Sense::click());
                    let icon = Rect::from_center_size(rect.center(), Vec2::splat(20.0));
                    paint_icon(ui.painter(), icon, IconId::Maximize, theme.text_primary);
                    response.on_hover_text("Fit [F]")
                })
                .inner
        });
    if shown.inner.clicked() {
        ui_state.fit_to_view();
    }
    layout.register_rect("nav.fit", shown.inner.rect);
    layout.nav_pill_rect = Some(shown.response.rect);
}

/// The side panel to show as a sheet: Browser or Inspector, whichever was
/// opened last. The other collapses, since one sheet shows at a time.
fn side_sheet(ui_state: &mut LunarSchemUi) -> Option<PanelId> {
    let has_schematic = ui_state.has_schematic();
    let open: Vec<PanelId> = SIDE_SHEETS
        .into_iter()
        .filter(|&id| {
            ui_state.panels.placement(id) == PanelPlacement::Floating
                && ui_state.panels.is_expanded(id, has_schematic)
        })
        .collect();
    let shown = match open.as_slice() {
        [] => None,
        [one] => Some(*one),
        // Both open: the one not shown before is the new one.
        _ => {
            let newer = open
                .iter()
                .copied()
                .find(|&id| Some(id) != ui_state.phone_side_sheet)
                .or(open.first().copied());
            for &id in &open {
                if Some(id) != newer {
                    put_away(ui_state, id);
                }
            }
            newer
        }
    };
    if shown.is_some() && ui_state.phone_tools_open {
        // A panel opened from the Tools sheet replaces it.
        ui_state.phone_tools_open = false;
        ui_state.phone_tools_query.clear();
    }
    ui_state.phone_side_sheet = shown;
    shown
}

fn show_side_sheet(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    id: PanelId,
    bounds: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let (spec, view) = panel_content(id, ui_state.has_schematic());
    let slug = match id {
        PanelId::Workspace => "workspace",
        PanelId::Inspector => "inspector",
        PanelId::Erc => "erc",
        PanelId::FindReplace => "find",
        PanelId::History => "history",
        _ => "browser",
    };
    let sheet_id = Id::new("phone_side_sheet").with(slug);
    let shown = Sheet::new(sheet_id, bounds, spec.short_title).show(ctx, theme, |ui| {
        let width = ui.available_width();
        egui::ScrollArea::vertical()
            .id_salt(("phone_side_sheet_scroll", slug))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(width);
                let mut frame = PanelFrame {
                    theme,
                    layout,
                    width,
                };
                if id == PanelId::Erc {
                    // The header's tools, which a sheet has no header for.
                    ui.horizontal(|ui| {
                        (view.header_lead)(ui_state, ui, &mut frame);
                        (view.header_actions)(ui_state, ui, &mut frame);
                    });
                }
                (view.body)(ui_state, ui, &mut frame);
                let visible = ui.clip_rect();
                keep_focused_field_in_view(ui, visible);
            });
    });
    layout.register_rect(format!("phone.sheet.{slug}"), shown.rect);
    layout.register_rect(format!("phone.sheet.{slug}.grip"), shown.grip);
    layout.register_rect(format!("phone.sheet.{slug}.close"), shown.close);
    if shown.closed {
        put_away(ui_state, id);
        ui_state.phone_side_sheet = None;
    }
}

/// The Tools sheet: command search, then the toolbar's five menus as sections.
fn show_tools_sheet(
    ui_state: &mut LunarSchemUi,
    ctx: &Context,
    theme: &UiTheme,
    bounds: Rect,
    layout: &mut ShellLayoutSnapshot,
) {
    let schematic = ui_state.session.document.as_schematic().is_some();
    let mut picked: Option<&'static Tool> = None;
    let mut query = std::mem::take(&mut ui_state.phone_tools_query);
    // A long list, so it opens at full height.
    let shown = Sheet::new(Id::new("phone_tools_sheet"), bounds, "Tools")
        .initial(SheetStop::Full)
        .backdrop(true)
        .show(ctx, theme, |ui| {
            let search = SearchBox::new(&mut query)
                .hint("Search commands")
                .show(ui, theme);
            layout.register_rect("phone.tools.search", search.response.rect);
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("phone_tools_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let needle = query.trim().to_lowercase();
                    let mut row = |ui: &mut Ui, tool: &'static Tool| {
                        let (clicked, rect) =
                            menu_row_sized(ui, ui_state, tool, false, theme, SHEET_ROW);
                        layout.register_rect(format!("phone.tools.{}", tool.id), rect);
                        if clicked {
                            picked = Some(tool);
                        }
                    };
                    if needle.is_empty() {
                        for menu in tool_menus(schematic) {
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(menu_title(menu, schematic))
                                    .small()
                                    .color(theme.text_muted),
                            );
                            for tool in menu_tools(menu, schematic) {
                                row(ui, tool);
                            }
                        }
                    } else {
                        let found: Vec<&'static Tool> = TOOLS
                            .iter()
                            .filter(|t| t.applies(schematic))
                            .filter(|t| t.label.to_lowercase().contains(&needle))
                            .collect();
                        if found.is_empty() {
                            ui.label(
                                egui::RichText::new("No commands match").color(theme.text_muted),
                            );
                        }
                        for tool in found {
                            row(ui, tool);
                        }
                    }
                });
        });
    ui_state.phone_tools_query = query;
    layout.register_rect("phone.tools", shown.rect);
    layout.register_rect("phone.tools.close", shown.close);
    if let Some(tool) = picked {
        set_tools_open(ui_state, false);
        // A collapsed side card still counts as open, so the toolbar's toggle
        // would close it: on a phone the command shows its sheet.
        match tool.id {
            "panel.workspace" => ui_state.open_panel(PanelId::Workspace),
            "panel.browser" => ui_state.open_panel(PanelId::Browser),
            "panel.inspector" => ui_state.open_panel(PanelId::Inspector),
            "panel.history" => ui_state.open_panel(PanelId::History),
            _ => tool_actions::run(ui_state, ctx, tool),
        }
    } else if shown.closed {
        set_tools_open(ui_state, false);
    }
}
