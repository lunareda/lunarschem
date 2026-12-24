// SPDX-License-Identifier: GPL-3.0-or-later
//! Content of the Digital panel: the Verilog and VHDL files a run compiles, the run
//! settings, Check, Run and Stop, and the simulator's messages. A file and a message
//! open in the file's own tab ([`crate::digital::editor`]).

use egui::{RichText, TextEdit, Ui};
use ferroschem_hdl::{DumpFormat, Severity};

use crate::app::FerroSchemUi;
use crate::components::button::{ButtonVariant, UiButton};
use crate::components::code_view::CodeView;
use crate::components::panel::{PanelFrame, PanelView};
use crate::components::segmented::Segmented;
use crate::components::select::Select;
use crate::components::text_access::AcceptSetValue;
use crate::digital::actions::RUNS_NEED_HOST;
use crate::digital::browser::source_rows;
use crate::digital::state::{DigitalRunStatus, DigitalSimChoice};
use crate::digital::{layout_section, tests};
use crate::shell::phone::is_phone;
use crate::style::icons::IconId;
use crate::style::text_roles::small_mono_font_id;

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
    show: Option<usize>,
    check: bool,
    run: bool,
    stop: bool,
    jump: Option<usize>,
    make_symbol: Option<String>,
}

fn body(ui_state: &mut FerroSchemUi, ui: &mut Ui, frame: &mut PanelFrame<'_>) {
    ui_state.refresh_hdl_modules();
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
        // The rest of the panel stays in reach below a long list.
        egui::ScrollArea::vertical()
            .id_salt("digital_files")
            .auto_shrink([false, true])
            .max_height((ui.available_height() * 0.35).max(60.0))
            .show(ui, |ui| {
                pressed.show = source_rows(ui_state, ui, theme, frame.layout, "digital.file");
            });
    }
    setup_rows(ui_state, ui, frame);
    block_row(ui_state, ui, frame, blocks, &mut pressed);
    run_row(ui_state, ui, frame, &mut pressed);
    tests::show(ui_state, ui, frame);
    layout_section::show(ui_state, ui, frame);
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
        for path in &digital.tests.python {
            let name = path.rsplit('/').next().unwrap_or(path);
            tops.push((Some(path.clone()), format!("{name} (Python test)")));
        }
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
    if pressed.new_file {
        ui_state.new_hdl_file();
    }
    if let Some(index) = pressed.show {
        ui_state.open_source(index);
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
        && ui_state.digital.jump_to(&diagnostic)
    {
        ui_state.open_source(ui_state.digital.active);
    }
    if let Some(module) = pressed.make_symbol {
        ui_state.make_hdl_symbol(&module);
    }
}
