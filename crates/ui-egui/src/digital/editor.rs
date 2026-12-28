// SPDX-License-Identifier: GPL-3.0-or-later
//! A Verilog or VHDL file in its tab: its tools, find and replace, and the text itself.
//!
//! On a phone the text is shown read-only.

use egui::{Event, Id, Key, Layout, Modifiers, RichText, TextEdit, Ui};
use lunarschem_hdl::SymbolKind;

use crate::app::LunarSchemUi;
use crate::app::host_keys::with_keys;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::code_view::CodeView;
use crate::components::menu::mark_menu_open;
use crate::components::overlay::Overlay;
use crate::components::panel::{PanelFrame, PanelId, PanelView};
use crate::components::select::Select;
use crate::components::select_list::{ListRow, list_row};
use crate::components::text_access::{AcceptSetValue, select_text};
use crate::digital::assist::{char_index, comment_mark, complete, line_column};
use crate::digital::highlight::highlight_hdl;
use crate::digital::typing;
use crate::layout_checks::editing::SaveTo;
use crate::shell::phone::is_phone;
use crate::style::icons::IconId;
use crate::style::text_roles::code_font_id;

pub(crate) const VIEW: PanelView<LunarSchemUi> = PanelView {
    document: |_| String::new(),
    caption: |_| String::new(),
    header_lead: |_, _, _| {},
    header_actions: |_, _, _| {},
    body,
};

/// Something to do with the name at a character of a source.
type AtName = fn(&mut LunarSchemUi, u64, usize);

/// The text field of source file `file`.
fn field_id(file: u64) -> Id {
    Id::new(("source_editor", file))
}

fn body(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let Some(tab) = ui_state.front_source() else {
        return;
    };
    ui_state.refresh_hdl_modules();
    ui_state.digital.refresh_outlines();
    if ui_state
        .source_file(tab)
        .is_some_and(|f| f.disk_path.is_some())
    {
        // The desktop looks for changes on disk when a frame is drawn.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(2));
    }
    let phone = is_phone(ui.ctx());
    toolbar(ui_state, ui, frame, tab, phone);
    disk_note(ui_state, ui, frame, tab);
    if ui_state.digital.find_open {
        find_row(ui_state, ui, frame, phone);
    }
    rename_row(ui_state, ui, frame, tab);
    text(ui_state, ui, frame, tab, phone);
}

fn toolbar(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    tab: u64,
    phone: bool,
) {
    let theme = frame.theme;
    let modified = ui_state.source_file(tab).is_some_and(|f| f.is_dirty());
    let runs = ui_state.digital.runs_available && !ui_state.digital.is_running();
    // A SPICE netlist or another text is only shown and edited.
    let source = ui_state.source_file(tab).is_some_and(|f| f.is_source());
    let desktop = !phone && ui_state.web_sim.is_none();
    ui.horizontal_wrapped(|ui| {
        if !phone {
            let save = UiButton::new()
                .icon(IconId::Save)
                .label("Save")
                .enabled(modified)
                .show(ui, theme);
            frame.layout.register_rect("source.save", save.rect);
            if save.clicked() {
                ui_state.save_source(tab, false, SaveTo::Its);
            }
        }
        let find = UiButton::new()
            .icon(IconId::Search)
            .label("Find")
            .selected(ui_state.digital.find_open)
            .show(ui, theme);
        frame.layout.register_rect("source.find_toggle", find.rect);
        if find.clicked() {
            ui_state.toggle_source_find();
        }
        if ui_state.workspace_ui.root.is_some() {
            let files = UiButton::new()
                .icon(IconId::Folder)
                .label("Find in Files")
                .tooltip(&with_keys(
                    "Search all files of the workspace",
                    "Ctrl/Cmd+Shift+F",
                ))
                .show(ui, theme);
            frame.layout.register_rect("source.find_files", files.rect);
            if files.clicked() {
                ui_state.open_workspace_search();
            }
        }
        // A browser cannot start the formatter.
        if source && desktop {
            let format = UiButton::new()
                .icon(IconId::Sparkles)
                .label("Format")
                .tooltip("Lay the text out with Verible")
                .show(ui, theme);
            frame.layout.register_rect("source.format", format.rect);
            if format.clicked() {
                ui_state.format_source(tab);
            }
        }
        if source && !phone {
            let make = UiButton::new()
                .icon(IconId::EditSymbol)
                .label("Make Symbol")
                .tooltip("Make a schematic symbol of the module at the cursor, and place it")
                .show(ui, theme);
            frame.layout.register_rect("source.make_symbol", make.rect);
            if make.clicked() {
                ui_state.make_symbol_of_source(tab);
            }
        }
        if source && desktop {
            let draw = UiButton::new()
                .icon(IconId::Place)
                .label("Schematic")
                .tooltip("Draw the module at the cursor as a schematic, with Yosys")
                .show(ui, theme);
            frame.layout.register_rect("source.draw", draw.rect);
            if draw.clicked() {
                ui_state.draw_source(tab);
            }
        }
        if !phone {
            let on = ui_state.beside() == Some(tab);
            let beside = UiButton::new()
                .icon(IconId::SplitRight)
                .label("Beside")
                .selected(on)
                .tooltip("Show this file on the right, beside another tab or the schematic")
                .show(ui, theme);
            frame.layout.register_rect("source.beside", beside.rect);
            if beside.clicked() {
                ui_state.toggle_beside(tab, !on);
            }
        }
        if !source {
            return;
        }
        let check = UiButton::new()
            .icon(IconId::Eye)
            .label("Check")
            .tooltip("Compile the sources and list the problems")
            .enabled(runs)
            .show(ui, theme);
        frame.layout.register_rect("source.check", check.rect);
        if check.clicked() {
            ui_state.run_hdl(true);
            ui_state.open_panel(PanelId::Digital);
        }
        let run = UiButton::new()
            .icon(IconId::Play)
            .label("Run")
            .variant(ButtonVariant::Primary)
            .tooltip(&with_keys("Run the testbench and show its waveform", "F5"))
            .enabled(runs)
            .show(ui, theme);
        frame.layout.register_rect("source.run", run.rect);
        if run.clicked() {
            ui_state.run_testbench_in_front();
        }
    });
}

/// Another program changed the file while it has unsaved edits here.
fn disk_note(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>, tab: u64) {
    if ui_state
        .source_file(tab)
        .is_none_or(|f| f.disk_text.is_none())
    {
        return;
    }
    let theme = frame.theme;
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Another program changed this file. Your edits are kept.")
                .color(theme.warning),
        );
        let reload = UiButton::new()
            .icon(IconId::Refresh)
            .label("Reload from Disk")
            .tooltip("Take the file as it is on disk. This drops your edits")
            .show(ui, theme);
        frame.layout.register_rect("source.reload", reload.rect);
        if reload.clicked() {
            ui_state.reload_source(tab);
        }
    });
}

fn find_row(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>, phone: bool) {
    let theme = frame.theme;
    ui.horizontal_wrapped(|ui| {
        let digital = &mut ui_state.digital;
        let field = ui
            .add(
                TextEdit::singleline(&mut digital.find)
                    .hint_text("Find in file")
                    .desired_width(180.0),
            )
            .accept_set_value(ui, &mut digital.find);
        frame.layout.register_rect("source.find", field.rect);
        if std::mem::take(&mut digital.find_focus) {
            field.request_focus();
        }
        if field.changed() {
            digital.find_at = None;
        }
        let some = !digital.find.is_empty();
        let next = UiButton::new()
            .icon(IconId::ChevronDown)
            .label("Next")
            .enabled(some)
            .show(ui, theme);
        frame.layout.register_rect("source.find_next", next.rect);
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if next.clicked() || enter {
            digital.find_next();
        }
        if phone {
            return;
        }
        let with = ui
            .add(
                TextEdit::singleline(&mut digital.replace)
                    .hint_text("Replace with")
                    .desired_width(180.0),
            )
            .accept_set_value(ui, &mut digital.replace);
        frame.layout.register_rect("source.replace", with.rect);
        let one = UiButton::new()
            .label("Replace")
            .tooltip("Replace the match that is selected, and find the next")
            .enabled(some)
            .show(ui, theme);
        frame.layout.register_rect("source.replace_one", one.rect);
        if one.clicked() {
            digital.replace_match();
        }
        let all = UiButton::new()
            .label("Replace All")
            .enabled(some)
            .show(ui, theme);
        frame.layout.register_rect("source.replace_all", all.rect);
        if all.clicked() {
            let count = digital.replace_all();
            let ending = if count == 1 { "" } else { "es" };
            digital.find_note = format!("{count} match{ending} replaced");
        }
        if !digital.find_note.is_empty() {
            ui.label(RichText::new(&digital.find_note).color(theme.text_muted));
        }
    });
}

/// Give the source `tab` a new name for the word at the cursor.
fn rename_row(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>, tab: u64) {
    let theme = frame.theme;
    let (mut done, mut cancel) = (false, false);
    let Some(draft) = &mut ui_state.digital.rename else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("Rename {} to", draft.old)).color(theme.text_muted));
        let field = ui
            .add(TextEdit::singleline(&mut draft.new).desired_width(180.0))
            .accept_set_value(ui, &mut draft.new);
        frame.layout.register_rect("source.rename", field.rect);
        if std::mem::take(&mut draft.focus) {
            field.request_focus();
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let rename = UiButton::new()
            .label("Rename Everywhere")
            .variant(ButtonVariant::Primary)
            .tooltip("Change it in every source. Nothing is saved until you save")
            .show(ui, theme);
        frame.layout.register_rect("source.rename_all", rename.rect);
        done = rename.clicked() || enter;
        let close = UiButton::new().label("Cancel").show(ui, theme);
        frame
            .layout
            .register_rect("source.rename_cancel", close.rect);
        cancel = close.clicked();
        if let Some(problem) = &draft.problem {
            ui.label(RichText::new(problem).color(theme.danger));
        }
    });
    if done {
        ui_state.finish_rename(tab);
    } else if cancel {
        ui_state.digital.rename = None;
        ui_state.digital.refocus = true;
    }
}

/// Let the text field `id` go back to the text `before`. By itself it keeps only the steps made while
/// it has the focus.
fn keep_undo_step(ctx: &egui::Context, id: Id, before: String) {
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    let mut undoer = state.undoer();
    undoer.add_undo(&(state.cursor.char_range().unwrap_or_default(), before));
    state.set_undoer(undoer);
    state.store(ctx, id);
}

/// Whether undo or redo was pressed in the text, taken from the field, which has other steps
/// ([`LunarSchemUi::undo_step`]). Not when typing came with it: the field keeps the order.
fn undo_keys(ctx: &egui::Context) -> Option<bool> {
    ctx.input_mut(|i| {
        if i.events
            .iter()
            .any(|e| matches!(e, Event::Text(_) | Event::Paste(_)))
        {
            return None;
        }
        let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
            || i.consume_key(Modifiers::COMMAND, Key::Y);
        (redo || i.consume_key(Modifiers::COMMAND, Key::Z)).then_some(redo)
    })
}

/// Keep what was typed in its order when a slow frame brings several keys at once.
/// [`editing_keys`] takes Enter and Tab before the field sees the text of the frame, so a frame ends
/// before an Enter or Tab that follows other typing. The rest waits in `later` for the next frame.
fn hold_later_keys(later: &mut Vec<Event>, ctx: &egui::Context) {
    let typing = |event: &Event| {
        matches!(
            event,
            Event::Text(_)
                | Event::Paste(_)
                | Event::Cut
                | Event::Copy
                | Event::Ime(_)
                | Event::Key { .. }
        )
    };
    ctx.input_mut(|i| {
        i.events.splice(0..0, later.drain(..));
        let mut typed = false;
        let cut = i.events.iter().position(|event| match event {
            Event::Key {
                key: Key::Enter | Key::Tab,
                pressed: true,
                ..
            } if typed => true,
            Event::Key { pressed: false, .. } => false,
            event => {
                typed |= typing(event);
                false
            }
        });
        if let Some(cut) = cut {
            let (held, others) = i.events.split_off(cut).into_iter().partition(typing);
            *later = held;
            i.events.extend::<Vec<Event>>(others);
        }
    });
    if !later.is_empty() {
        ctx.request_repaint();
    }
}

/// The keys the text takes before its field sees them. Returns the selection they leave.
fn editing_keys(ui_state: &mut LunarSchemUi, ui: &Ui, tab: u64) -> Option<std::ops::Range<usize>> {
    let pressed =
        |modifiers: Modifiers, key: Key| ui.ctx().input_mut(|i| i.consume_key(modifiers, key));
    let selected = ui_state.digital.selected.clone();
    if let Some(completion) = &mut ui_state.digital.completion {
        let up = pressed(Modifiers::NONE, Key::ArrowUp);
        if up || pressed(Modifiers::NONE, Key::ArrowDown) {
            completion.step(!up);
            return None;
        }
        let accept = pressed(Modifiers::NONE, Key::Tab)
            || (completion.takes_enter() && pressed(Modifiers::NONE, Key::Enter));
        if accept {
            return ui_state.accept_completion(tab).map(|at| at..at);
        }
    }
    if pressed(Modifiers::CTRL, Key::Space) {
        ui_state.offer_names(tab, true);
        return None;
    }
    if pressed(Modifiers::NONE, Key::F12) {
        ui_state.go_to_definition(tab, selected.start);
        return None;
    }
    if pressed(Modifiers::NONE, Key::F2) {
        ui_state.begin_rename(tab, selected.start);
        return None;
    }
    let file = ui_state.source_file_mut(tab)?;
    let mark = comment_mark(file.syntax());
    let text = &mut file.text;
    if pressed(Modifiers::COMMAND, Key::Slash) {
        return Some(typing::toggle_comment(text, &selected, mark));
    }
    if pressed(Modifiers::SHIFT, Key::Tab) {
        return Some(typing::indent(text, &selected, true));
    }
    if pressed(Modifiers::NONE, Key::Tab) {
        if !selected.is_empty() {
            return Some(typing::indent(text, &selected, false));
        }
        let at = typing::insert(text, &selected, typing::indent_unit(text));
        return Some(at..at);
    }
    if pressed(Modifiers::NONE, Key::Enter) {
        let at = typing::new_line(text, &selected);
        return Some(at..at);
    }
    None
}

fn text(
    ui_state: &mut LunarSchemUi,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    tab: u64,
    phone: bool,
) {
    let theme = *frame.theme;
    let font = code_font_id(ui);
    let Some(id) = ui_state.source_file(tab).map(|file| field_id(file.id)) else {
        return;
    };
    let now = ui.input(|i| i.time);
    if let Some(before) = ui_state
        .source_file_mut(tab)
        .and_then(|file| file.undo_to.take())
    {
        keep_undo_step(ui.ctx(), id, before);
    }
    if ui.memory(|m| m.has_focus(id))
        && let Some(redo) = undo_keys(ui.ctx())
    {
        ui_state.digital.step = Some(redo);
    }
    let mut edited = ui_state.undo_step(ui.ctx(), tab, id);
    if phone || !ui.memory(|m| m.has_focus(id)) {
        ui_state.digital.later_keys.clear();
    } else {
        hold_later_keys(&mut ui_state.digital.later_keys, ui.ctx());
        let before = ui_state.source_file(tab).map(|file| file.text.len());
        if let Some(range) = editing_keys(ui_state, ui, tab) {
            select_text(ui.ctx(), id, range.start, range.end);
            edited = true;
        }
        // A rename or a jump can have brought another file to the front.
        if ui_state.front_source() != Some(tab) {
            return;
        }
        edited |= before != ui_state.source_file(tab).map(|file| file.text.len());
    }
    // Room for the status line, and for the frame around the text.
    let row = ui.spacing().interact_size.y + 2.0 * ui.spacing().item_spacing.y;
    let edge = CodeView::FRAME_HEIGHT;
    let height = (ui.available_height() - row - edge).max(40.0);
    let digital = &mut ui_state.digital;
    let select = digital.select.take();
    let refocus = std::mem::take(&mut digital.refocus);
    let marks = digital.line_marks(digital.active);
    let Some(file) = ui_state.source_file_mut(tab) else {
        return;
    };
    let syntax = file.syntax();
    let reveal = select.map(|(start, _)| start);
    let view = CodeView::new(("source_text", file.id), font.clone())
        .height(height)
        .keep_tab()
        .reveal(reveal);
    if phone {
        let job = highlight_hdl(syntax, &file.text, &marks, f32::INFINITY, font, &theme);
        let shown = view.show_read_only(ui, &theme, &file.text, Some(job));
        frame
            .layout
            .register_rect("source.text", shown.visible_rect);
        return;
    }
    if let Some((start, end)) = select {
        select_text(ui.ctx(), id, start, end);
    }
    let mut layouter = |ui: &Ui, text: &str, wrap_width: f32| {
        let job = highlight_hdl(syntax, text, &marks, wrap_width, font.clone(), &theme);
        ui.fonts(|f| f.layout_job(job))
    };
    let shown = view.show_editable(ui, &theme, &mut file.text, id, Some(&mut layouter));
    if reveal.is_some() || refocus {
        shown.response.request_focus();
    }
    frame
        .layout
        .register_rect("source.text", shown.visible_rect);

    let typed = shown.response.changed();
    let mut anchor = None;
    if let Some((range, at)) = shown.cursor {
        let moved = ui_state.digital.selected != range;
        ui_state.digital.selected = range.clone();
        anchor = Some(at);
        if typed {
            ui_state.offer_names(tab, false);
        } else if moved && !edited {
            ui_state.digital.completion = None;
        }
        if shown.response.clicked() {
            ui_state.digital.editor_note.clear();
        }
        if shown.response.clicked() && ui.input(|i| i.modifiers.command) {
            ui_state.go_to_definition(tab, range.start);
        }
    }
    if let Some(index) = shown.right_clicked {
        ui_state.digital.menu_at = index;
    }
    let mut chosen: Option<AtName> = None;
    let source = ui_state.source_file(tab).is_some_and(|f| f.is_source());
    if source {
        shown.response.context_menu(|ui| {
            mark_menu_open(ui.ctx());
            let items: [(&str, AtName); 5] = [
                ("Go to Definition [F12]", LunarSchemUi::go_to_definition),
                ("Rename... [F2]", LunarSchemUi::begin_rename),
                ("Show in Waveforms", LunarSchemUi::show_name_in_waveforms),
                ("Show in Layout", LunarSchemUi::show_name_in_layout),
                ("Make Symbol", |ui, tab, _| ui.make_symbol_of_source(tab)),
            ];
            for (label, act) in items {
                if ui.button(label).clicked() {
                    chosen = Some(act);
                    ui.close_menu();
                }
            }
        });
    }
    if let Some(act) = chosen {
        ui_state.digital.editor_note.clear();
        act(ui_state, tab, ui_state.digital.menu_at);
        if ui_state.front_source() != Some(tab) {
            return;
        }
    }
    if typed || edited {
        ui_state.digital.typed_at = Some(now);
        ui_state.digital.editor_note.clear();
    }
    if !shown.response.has_focus() {
        ui_state.digital.completion = None;
    }
    if let Some(anchor) = anchor {
        offers(ui_state, ui, frame, tab, id, anchor);
    }
    status_row(ui_state, ui, frame, tab);
    ui_state.check_what_was_typed(ui.ctx(), now);
}

/// The names offered, in a list at the cursor.
fn offers(
    ui_state: &mut LunarSchemUi,
    ui: &Ui,
    frame: &mut PanelFrame<'_>,
    tab: u64,
    id: Id,
    anchor: egui::Rect,
) {
    let theme = frame.theme;
    let Some(completion) = &ui_state.digital.completion else {
        return;
    };
    let bounds = ui.ctx().screen_rect();
    let mut taken = None;
    let list = Overlay::at(Id::new("source_offers"), bounds, anchor.expand(2.0));
    let shown = list.show(ui.ctx(), theme, |ui| {
        ui.set_width(300.0);
        egui::ScrollArea::vertical()
            .max_height(200.0)
            .show(ui, |ui| {
                for (index, offer) in completion.offers.iter().enumerate() {
                    let row = ListRow::new(&offer.name).trailing(offer.note);
                    let chosen = index == completion.chosen;
                    let row = list_row(ui, &row, chosen, theme);
                    if chosen {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        taken = Some(index);
                    }
                }
            });
    });
    frame.layout.register_rect("source.offers", shown.rect);
    if let Some(index) = taken {
        if let Some(completion) = &mut ui_state.digital.completion {
            completion.chosen = index;
        }
        if let Some(at) = ui_state.accept_completion(tab) {
            select_text(ui.ctx(), id, at, at);
            ui_state.digital.refocus = true;
        }
    }
}

/// Under the text: the place of the cursor, what is wrong in its line, and the names of the file.
fn status_row(ui_state: &mut LunarSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>, tab: u64) {
    let theme = frame.theme;
    let Some(file) = ui_state.source_file(tab) else {
        return;
    };
    let (line, column) = line_column(&file.text, ui_state.digital.selected.end);
    let message = ui_state.digital.diagnostics.iter().find(|d| {
        d.line.is_some_and(|l| usize::try_from(l) == Ok(line))
            && ui_state
                .digital
                .diagnostic_target(d)
                .is_some_and(|(index, _)| index == ui_state.digital.active)
    });
    let note = &ui_state.digital.editor_note;
    let (text, color) = match message {
        Some(message) if note.is_empty() => (message.message.clone(), theme.danger),
        _ => (note.clone(), theme.text_muted),
    };
    let help = ui_state.docs.link_for(note);
    let names: Vec<(Option<usize>, String)> = file
        .outline
        .symbols
        .iter()
        .filter(|s| !matches!(s.kind, SymbolKind::Port | SymbolKind::Parameter))
        .map(|s| {
            let inside = if s.scope.is_empty() { "" } else { "    " };
            let of = s.of.as_deref().map(|of| format!(" : {of}"));
            let label = format!("{inside}{}{}", s.name, of.unwrap_or_default());
            (Some(s.start), label)
        })
        .collect();
    let mut live = !ui_state.digital.no_live_check;
    let mut jump: Option<usize> = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Line {line}, column {column}")).color(theme.text_muted));
        if !names.is_empty() {
            let pick = Select::new("source.names", &mut jump)
                .fallback_text("Go to...")
                .options(names)
                .width(160.0)
                .show(ui);
            frame
                .layout
                .register_rect("source.names", pick.response.rect);
        }
        if ui_state.digital.runs_available && file.is_source() {
            let check = ui.checkbox(&mut live, "Check while typing");
            frame.layout.register_rect("source.live", check.rect);
        }
        // From the right end, so that a long message leaves the link its room.
        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(link) = &help {
                let link = link.show(ui, theme);
                frame.layout.register_rect("source.docs", link.rect);
            }
            ui.with_layout(Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
            });
        });
    });
    if live == ui_state.digital.no_live_check {
        ui_state.digital.no_live_check = !live;
        ui_state.digital.typed_at = live.then_some(0.0);
    }
    if let Some(at) = jump
        && let Some(file) = ui_state.source_file(tab)
    {
        let at = char_index(&file.text, at);
        ui_state.digital.select = Some((at, at));
    }
}

impl LunarSchemUi {
    /// Show or hide find and replace in the source in front.
    pub(crate) fn toggle_source_find(&mut self) {
        let digital = &mut self.digital;
        digital.find_open = !digital.find_open;
        digital.find_focus = digital.find_open;
        digital.find_note.clear();
    }

    fn offer_names(&mut self, tab: u64, asked: bool) {
        self.digital.refresh_outlines();
        let index = self.digital.selected.end;
        let found = self
            .source_file(tab)
            .and_then(|file| complete(&self.digital.files, file, index, asked));
        self.digital.completion = found;
    }

    /// Take the undo or redo step that a press outside the text asked for. The text field keeps
    /// the steps. Whether the text changed.
    fn undo_step(&mut self, ctx: &egui::Context, tab: u64, id: Id) -> bool {
        let Some(redo) = self.digital.step.take() else {
            return false;
        };
        let Some(mut state) = TextEdit::load_state(ctx, id) else {
            return false;
        };
        let Some(file) = self.source_file_mut(tab) else {
            return false;
        };
        let cursor = state.cursor.char_range().unwrap_or_default();
        let mut now = (cursor, file.text.clone());
        let mut undoer = state.undoer();
        // The field counts a moved cursor as a step too, which nobody would see happen.
        while now.1 == file.text {
            let step = if redo {
                undoer.redo(&now)
            } else {
                undoer.undo(&now)
            };
            let Some(step) = step.cloned() else {
                return false;
            };
            now = step;
        }
        let (cursor, text) = now;
        file.text = text;
        state.set_undoer(undoer);
        state.cursor.set_char_range(Some(cursor));
        state.store(ctx, id);
        true
    }

    /// Check the sources once typing pauses, so that a mistake is marked where it is made.
    fn check_what_was_typed(&mut self, ctx: &egui::Context, now: f64) {
        /// Seconds without a change before the check starts.
        const PAUSE: f64 = 0.8;
        let digital = &self.digital;
        let Some(at) = digital.typed_at else {
            return;
        };
        if digital.no_live_check || !digital.runs_available || digital.is_running() {
            return;
        }
        let left = at + PAUSE - now;
        if left > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
            return;
        }
        self.digital.typed_at = None;
        let source = self.front_source().and_then(|tab| self.source_file(tab));
        if source.is_some_and(|file| file.is_source() && !file.elsewhere) {
            self.start_hdl(true, true);
        }
    }
}
