// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the Digital panel: the open Verilog and VHDL files, the run
//! settings, Check, Run and Stop, and the simulator's messages, each of which
//! jumps to its line.
//!
//! On a phone the source is shown read-only.

use egui::text::{CCursor, CCursorRange};
use egui::{Id, RichText, TextEdit, Ui};
use ferroschem_hdl::{DumpFormat, Severity};

use crate::app::FerroSchemUi;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::code_view::CodeView;
use crate::components::panel::{PanelFrame, PanelView};
use crate::components::segmented::Segmented;
use crate::components::select::Select;
use crate::components::text_access::AcceptSetValue;
use crate::digital::actions::RUNS_NEED_HOST;
use crate::digital::highlight::{HdlSyntax, highlight_hdl};
use crate::digital::state::{DigitalRunStatus, DigitalSimChoice};
use crate::shell::phone::is_phone;
use crate::style::icons::IconId;
use crate::style::text_roles::{code_font_id, small_mono_font_id};

pub(crate) const VIEW: PanelView<FerroSchemUi> = PanelView {
    document: |_| String::new(),
    caption,
    header_lead: |_, _, _| {},
    header_actions: |_, _, _| {},
    body,
};

fn caption(ui_state: &FerroSchemUi) -> String {
    let digital = &ui_state.digital;
    match &digital.status {
        DigitalRunStatus::Running { lint: true, .. } => "Checking".to_owned(),
        DigitalRunStatus::Running { .. } => "Running".to_owned(),
        _ => match digital.files.len() {
            0 => "No sources".to_owned(),
            1 => "1 file".to_owned(),
            n => format!("{n} files"),
        },
    }
}

/// What the user pressed this frame, done after drawing.
#[derive(Default)]
struct Pressed {
    open: bool,
    load_project: bool,
    new_file: bool,
    save: bool,
    reload: bool,
    close: Option<usize>,
    check: bool,
    run: bool,
    stop: bool,
    jump: Option<usize>,
    find_next: bool,
    make_symbol: Option<String>,
}

fn body(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    ui_state.refresh_hdl_modules();
    if ui_state.digital.files.iter().any(|f| f.disk_path.is_some()) {
        // The desktop looks for changes on disk when a frame is drawn.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(2));
    }
    let theme = frame.theme;
    let phone = is_phone(ui.ctx());
    let mut pressed = Pressed::default();

    file_toolbar(ui_state, ui, frame, phone, &mut pressed);
    let blocks = !ui_state.hdl_blocks().is_empty();
    if ui_state.digital.files.is_empty() {
        ui.add_space(8.0);
        let text = if blocks {
            "The schematic's blocks can run as they are. Open a testbench, or a module to make a symbol from."
        } else {
            "Open Verilog or VHDL files, or start a new testbench."
        };
        let hint = ui.add(egui::Label::new(RichText::new(text).color(theme.text_muted)).wrap());
        frame.layout.register_rect("digital.empty", hint.rect);
        if !blocks {
            apply(ui_state, pressed);
            return;
        }
    } else {
        file_tabs(ui_state, ui, frame);
    }
    setup_rows(ui_state, ui, frame);
    block_row(ui_state, ui, frame, blocks, &mut pressed);
    run_row(ui_state, ui, frame, &mut pressed);
    find_row(ui_state, ui, frame, &mut pressed);

    let messages = ui_state.digital.diagnostics.len().min(200);
    let rows = if ui_state.digital.show_log {
        10.0
    } else {
        messages.min(6) as f32
    };
    let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
    let reserved = (rows * row_h + 2.0 * row_h).max(row_h * 2.0);
    let editor_h = (ui.available_height() - reserved).max(80.0);
    editor(ui_state, ui, frame, phone, editor_h);
    message_list(ui_state, ui, frame, &mut pressed);
    apply(ui_state, pressed);
}

fn file_toolbar(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    phone: bool,
    pressed: &mut Pressed,
) {
    let theme = frame.theme;
    let has_project = ui_state.project_folder().is_some()
        && !ui_state.session.project_config().digital.sources.is_empty();
    let dirty = ui_state
        .digital
        .active_file()
        .is_some_and(crate::digital::state::DigitalFile::is_dirty);
    ui.horizontal_wrapped(|ui| {
        let open = UiButton::new()
            .icon(IconId::Upload)
            .label("Open...")
            .tooltip("Open .v, .sv, .vh, .vhd or .vhdl files")
            .show(ui, theme);
        pressed.open = open.clicked();
        frame.layout.register_rect("digital.open", open.rect);
        if has_project && ui_state.web_sim.is_none() {
            let load = UiButton::new()
                .icon(IconId::FileText)
                .label("Project Sources")
                .tooltip("Open the files the project's [digital] sources name")
                .show(ui, theme);
            pressed.load_project = load.clicked();
            frame
                .layout
                .register_rect("digital.load_project", load.rect);
        }
        if !phone {
            let new = UiButton::new()
                .icon(IconId::Plus)
                .label("New")
                .tooltip("Start a new Verilog testbench")
                .show(ui, theme);
            pressed.new_file = new.clicked();
            frame.layout.register_rect("digital.new", new.rect);
        }
        if ui_state.digital.active_file().is_some() {
            if !phone {
                let save = UiButton::new()
                    .icon(IconId::Save)
                    .label("Save")
                    .enabled(dirty)
                    .show(ui, theme);
                pressed.save = save.clicked();
                frame.layout.register_rect("digital.save", save.rect);
            }
            if ui_state
                .digital
                .active_file()
                .is_some_and(|f| f.disk_text.is_some())
            {
                let reload = UiButton::new()
                    .icon(IconId::Refresh)
                    .label("Reload from Disk")
                    .tooltip("The file changed on disk; this drops your edits")
                    .show(ui, theme);
                pressed.reload = reload.clicked();
                frame.layout.register_rect("digital.reload", reload.rect);
            }
            let close = UiButton::new()
                .icon(IconId::Close)
                .label("Close File")
                .show(ui, theme);
            if close.clicked() {
                pressed.close = Some(ui_state.digital.active);
            }
            frame.layout.register_rect("digital.close_file", close.rect);
        }
    });
}

fn file_tabs(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let labels: Vec<(usize, String)> = ui_state
        .digital
        .files
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let mark = if f.is_dirty() { " *" } else { "" };
            (i, format!("{}{mark}", f.file_name()))
        })
        .collect();
    ui.horizontal_wrapped(|ui| {
        let tabs = Segmented::new(Some(ui_state.digital.active))
            .options(labels)
            .show(ui, frame.theme);
        if let Some(&index) = tabs.picked.as_ref() {
            ui_state.digital.active = index;
            ui_state.digital.find_at = None;
        }
        for (index, response) in &tabs.options {
            frame
                .layout
                .register_rect(format!("digital.file.{index}"), response.rect);
        }
    });
}

fn setup_rows(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    let theme = frame.theme;
    let include_schematic = ui_state.hdl_includes_schematic();
    let schematic_module = ui_state.session.schematic_module_name();
    let digital = &mut ui_state.digital;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Simulator").color(theme.text_muted));
        let sim = Select::new("digital.simulator", &mut digital.simulator)
            .options(DigitalSimChoice::ALL.map(|s| (s, s.label())))
            .show(ui);
        frame
            .layout
            .register_rect("digital.simulator", sim.response.rect);

        ui.label(RichText::new("Top").color(theme.text_muted));
        let mut tops: Vec<(Option<String>, String)> = vec![(None, "Testbench (found)".to_owned())];
        tops.extend(digital.modules.iter().map(|m| {
            let label = if m.testbench {
                format!("{} (testbench)", m.name)
            } else {
                m.name.clone()
            };
            (Some(m.name.clone()), label)
        }));
        if include_schematic {
            let name = schematic_module;
            tops.push((Some(name.clone()), format!("{name} (schematic)")));
        }
        let top = Select::new("digital.top", &mut digital.top)
            .options(tops)
            .show(ui);
        frame.layout.register_rect("digital.top", top.response.rect);
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Waveform").color(theme.text_muted));
        let dump = Segmented::new(Some(digital.dump))
            .single_line()
            .options([(DumpFormat::Fst, "FST"), (DumpFormat::Vcd, "VCD")])
            .show(ui, theme);
        if let Some(&format) = dump.picked.as_ref() {
            digital.dump = format;
        }
        for (format, response) in &dump.options {
            frame
                .layout
                .register_rect(format!("digital.dump.{}", format.id()), response.rect);
        }
        ui.label(RichText::new("Run for").color(theme.text_muted));
        let time = ui
            .add(
                TextEdit::singleline(&mut digital.end_time)
                    .hint_text("until $finish")
                    .desired_width(90.0),
            )
            .accept_set_value(ui, &mut digital.end_time);
        frame.layout.register_rect("digital.end_time", time.rect);
        let trusted = ui
            .checkbox(&mut digital.trusted, "Trust this design")
            .on_hover_text(
                "Let the design start programs, call C code and reach files outside the project",
            );
        frame.layout.register_rect("digital.trusted", trusted.rect);
    });
    if let Some(error) = &digital.modules_error {
        ui.label(RichText::new(error).small().color(theme.warning));
    }
}

/// Make a symbol from a module, and choose whether runs compile the schematic.
fn block_row(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    blocks: bool,
    pressed: &mut Pressed,
) {
    let theme = frame.theme;
    let mut chosen = ui_state.hdl_symbol_module();
    let modules: Vec<(Option<String>, String)> = ui_state
        .digital
        .modules
        .iter()
        .filter(|m| !m.testbench)
        .map(|m| (Some(m.name.clone()), m.name.clone()))
        .collect();
    let mut include = ui_state.hdl_includes_schematic();
    let schematic_open = ui_state.session.document.as_schematic().is_some();
    if modules.is_empty() && !blocks {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        if !modules.is_empty() {
            ui.label(RichText::new("Block").color(theme.text_muted));
            let pick = Select::new("digital.symbol_module", &mut chosen)
                .options(modules)
                .show(ui);
            frame
                .layout
                .register_rect("digital.symbol_module", pick.response.rect);
            let make = UiButton::new()
                .icon(IconId::Plus)
                .label("Make Symbol")
                .tooltip("Make a schematic symbol from this module's ports and place it")
                .show(ui, theme);
            if make.clicked() {
                pressed.make_symbol.clone_from(&chosen);
            }
            frame.layout.register_rect("digital.make_symbol", make.rect);
        }
        if schematic_open && blocks {
            let check = ui
                .checkbox(&mut include, "Include the schematic")
                .on_hover_text("Compile the schematic's wiring of its blocks with these files");
            frame
                .layout
                .register_rect("digital.include_schematic", check.rect);
        }
    });
    ui_state.digital.symbol_module = chosen;
    if blocks && include != ui_state.hdl_includes_schematic() {
        ui_state.digital.include_schematic = Some(include);
    }
}

fn run_row(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
) {
    let theme = frame.theme;
    let digital = &ui_state.digital;
    let available = digital.runs_available;
    ui.horizontal_wrapped(|ui| {
        if digital.is_running() {
            let stop = UiButton::new()
                .icon(IconId::Stop)
                .label("Stop")
                .variant(ButtonVariant::Danger)
                .show(ui, theme);
            pressed.stop = stop.clicked();
            frame.layout.register_rect("digital.stop", stop.rect);
        } else {
            let check = UiButton::new()
                .icon(IconId::Search)
                .label("Check")
                .tooltip("Compile the sources and list the problems")
                .enabled(available)
                .show(ui, theme);
            pressed.check = check.clicked();
            frame.layout.register_rect("digital.check", check.rect);
            let run = UiButton::new()
                .icon(IconId::Play)
                .label("Run")
                .variant(ButtonVariant::Primary)
                .tooltip("Run the testbench and show its waveform")
                .enabled(available)
                .show(ui, theme);
            pressed.run = run.clicked();
            frame.layout.register_rect("digital.run", run.rect);
        }
        let (text, color) = match &digital.status {
            DigitalRunStatus::Idle if !available => (RUNS_NEED_HOST.to_owned(), theme.text_muted),
            DigitalRunStatus::Idle => (String::new(), theme.text_muted),
            DigitalRunStatus::Running { lint, .. } => (
                if *lint { "Checking..." } else { "Running..." }.to_owned(),
                theme.accent,
            ),
            DigitalRunStatus::Finished { summary, ok } => (
                summary.clone(),
                if *ok { theme.success } else { theme.danger },
            ),
            DigitalRunStatus::Failed(message) => (message.clone(), theme.danger),
        };
        if !text.is_empty() {
            let status = ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            frame.layout.register_rect("digital.status", status.rect);
        }
    });
}

fn find_row(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
) {
    let theme = frame.theme;
    ui.horizontal(|ui| {
        let field = ui
            .add(
                TextEdit::singleline(&mut ui_state.digital.find)
                    .hint_text("Find in file")
                    .desired_width(160.0),
            )
            .accept_set_value(ui, &mut ui_state.digital.find);
        frame.layout.register_rect("digital.find", field.rect);
        if field.changed() {
            ui_state.digital.find_at = None;
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let next = UiButton::new()
            .icon(IconId::ChevronDown)
            .label("Next")
            .enabled(!ui_state.digital.find.is_empty())
            .show(ui, theme);
        frame.layout.register_rect("digital.find_next", next.rect);
        pressed.find_next = next.clicked() || enter;
    });
}

fn editor_id(path: &str) -> Id {
    Id::new(("digital_editor", path))
}

fn editor(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    phone: bool,
    height: f32,
) {
    let theme = *frame.theme;
    let font = code_font_id(ui);
    let digital = &mut ui_state.digital;
    let select = digital.select.take();
    let marks = digital.line_marks(digital.active);
    let Some(file) = digital.files.get_mut(digital.active) else {
        return;
    };
    let syntax = HdlSyntax::for_path(&file.path);
    let id = editor_id(&file.path);
    let reveal = select.map(|(start, _)| start);
    if phone {
        let job = highlight_hdl(
            syntax,
            &file.text,
            &marks,
            f32::INFINITY,
            font.clone(),
            &theme,
        );
        let view = CodeView::new(("digital_source", &file.path), font)
            .height(height)
            .reveal(reveal)
            .show_read_only(ui, &theme, &file.text, Some(job));
        frame
            .layout
            .register_rect("digital.editor", view.visible_rect);
        return;
    }
    if let Some((start, end)) = select {
        set_selection(ui.ctx(), id, start, end);
    }
    let mut layouter = |ui: &Ui, text: &str, wrap_width: f32| {
        let job = highlight_hdl(syntax, text, &marks, wrap_width, font.clone(), &theme);
        ui.fonts(|f| f.layout_job(job))
    };
    let view = CodeView::new(("digital_source", &file.path), code_font_id(ui))
        .height(height)
        .reveal(reveal)
        .show_editable(ui, &theme, &mut file.text, id, Some(&mut layouter));
    if reveal.is_some() {
        view.response.request_focus();
    }
    frame
        .layout
        .register_rect("digital.editor", view.visible_rect);
}

/// Put the cursor (or a selection) in the editor `id`.
fn set_selection(ctx: &egui::Context, id: Id, start: usize, end: usize) {
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(start),
        CCursor::new(end),
    )));
    state.store(ctx, id);
}

fn message_list(
    ui_state: &mut FerroSchemUi,
    ui: &mut Ui,
    frame: &mut PanelFrame<'_>,
    pressed: &mut Pressed,
) {
    let theme = frame.theme;
    let digital = &mut ui_state.digital;
    let (errors, warnings) = digital.counts();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("Messages: {errors} errors, {warnings} warnings"))
                .color(theme.text_muted),
        );
        if !digital.log.is_empty() {
            let label = if digital.show_log {
                "Hide Log"
            } else {
                "Show Log"
            };
            let toggle = UiButton::new().label(label).show(ui, theme);
            if toggle.clicked() {
                digital.show_log = !digital.show_log;
            }
            frame
                .layout
                .register_rect("digital.log_toggle", toggle.rect);
        }
    });
    if digital.show_log {
        let log = CodeView::new("digital_log", small_mono_font_id(ui))
            .height(ui.available_height().max(60.0))
            .show_read_only(ui, theme, &digital.log, None);
        frame.layout.register_rect("digital.log", log.visible_rect);
        return;
    }
    let font = small_mono_font_id(ui);
    egui::ScrollArea::vertical()
        .id_salt("digital_messages")
        .auto_shrink([false, true])
        .max_height(ui.available_height().max(24.0))
        .show(ui, |ui| {
            for (index, diagnostic) in digital.diagnostics.iter().enumerate().take(200) {
                let color = match diagnostic.severity {
                    Severity::Error => theme.danger,
                    Severity::Warning => theme.warning,
                    Severity::Note => theme.text_muted,
                };
                let place = match (&diagnostic.file, diagnostic.line) {
                    (Some(file), Some(line)) => format!("{file}:{line}  "),
                    (Some(file), None) => format!("{file}  "),
                    _ => String::new(),
                };
                let kind = match diagnostic.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                    Severity::Note => "note",
                };
                let text = RichText::new(format!("{kind}  {place}{}", diagnostic.message))
                    .font(font.clone())
                    .color(color);
                let row = ui.add(egui::Label::new(text).wrap().sense(egui::Sense::click()));
                let row = if diagnostic.line.is_some() {
                    row.on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Show this line")
                } else {
                    row
                };
                if row.clicked() {
                    pressed.jump = Some(index);
                }
                frame
                    .layout
                    .register_rect(format!("digital.diag.{index}"), row.rect);
            }
        });
}

fn apply(ui_state: &mut FerroSchemUi, pressed: Pressed) {
    if pressed.open {
        ui_state.request_open_hdl_files();
    }
    if pressed.load_project {
        ui_state.request_load_project_hdl();
    }
    if pressed.new_file
        && let Err(e) = ui_state.digital.new_file()
    {
        ui_state.report_error(e);
    }
    if pressed.save {
        ui_state.request_save_hdl_file();
    }
    if pressed.reload {
        ui_state.digital.reload_from_disk();
    }
    if let Some(index) = pressed.close {
        ui_state.digital.close_file(index);
    }
    if pressed.check {
        ui_state.run_hdl(true);
    }
    if pressed.run {
        ui_state.run_hdl(false);
    }
    if pressed.stop {
        ui_state.stop_hdl();
    }
    if let Some(index) = pressed.jump
        && let Some(diagnostic) = ui_state.digital.diagnostics.get(index).cloned()
    {
        ui_state.digital.jump_to(&diagnostic);
    }
    if pressed.find_next {
        ui_state.digital.find_next();
    }
    if let Some(module) = pressed.make_symbol {
        ui_state.make_hdl_symbol(&module);
    }
}
