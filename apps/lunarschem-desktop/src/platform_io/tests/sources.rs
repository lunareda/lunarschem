// SPDX-License-Identifier: GPL-3.0-or-later
//! Verilog and VHDL in their tabs: nothing typed is lost when a tab closes, the app quits or stops,
//! or another program changes the file.

use lunarschem_ui_egui::RecoveryAnswer;
use lunarschem_ui_egui::app::quitting::QuitReason;

use super::super::recovery::RecoveryJournal;
use super::layouts::pump_until;
use super::quitting::frame;
use super::*;

const COUNTER: &str = "module counter; endmodule\n";

fn app() -> LunarSchemUi {
    let mut ui = LunarSchemUi::new();
    ui.set_layout_tool_host(Some(Arc::new(lunarschem_engine::native_tool_host())));
    ui
}

fn edit(ui: &mut LunarSchemUi, text: &str) -> Result<(), String> {
    let file = ui.digital.active_file_mut().ok_or("no source is shown")?;
    file.text.push_str(text);
    Ok(())
}

fn saved(ui: &LunarSchemUi) -> bool {
    ui.unsaved_sources().is_empty()
}

fn asks(ui: &LunarSchemUi, control: &str) -> bool {
    ui.last_layout.registered_controls.contains(control)
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| e.to_string())
}

#[test]
fn closing_and_quitting_ask_about_an_unsaved_source() -> Result<(), String> {
    let dir = scratch_dir("source_close")?;
    let file = dir.join("counter.v");
    let mut ui = app();
    ui.new_hdl_file();
    assert_eq!(ui.unsaved_sources().len(), 1);
    // It has no file yet: Save asks for one, and the tab takes its name.
    ui.request_save();
    pump_until(&mut ui, Some(file.clone()), saved)?;
    assert_eq!(ui.active_file_tab().map(|t| t.name()), Some("counter.v"));
    assert!(read(&file)?.contains("module testbench"));

    edit(&mut ui, "// kept\n")?;
    ui.request_quit(QuitReason::User);
    assert_eq!(ui.settle_quit(false), None, "it asks first");
    frame(&mut ui, None);
    assert!(asks(&ui, "modal.quit.save"));
    frame(&mut ui, Some(egui::Key::Escape));
    assert!(!asks(&ui, "modal.quit.save"));

    // Opened again, as from the file list, it keeps its edits.
    open_files(&mut ui, std::slice::from_ref(&file), &[]);
    assert_eq!(ui.file_tabs().len(), 1);
    assert_eq!(ui.unsaved_sources().len(), 1);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn unsaved_sources_of_an_app_that_stopped_come_back() -> Result<(), String> {
    let dir = scratch_dir("source_recover")?;
    let kept = dir.join("kept");
    let file = dir.join("counter.v");
    fs::write(&file, COUNTER).map_err(|e| e.to_string())?;
    let mut ui = app();
    open_files(&mut ui, std::slice::from_ref(&file), &[]);
    edit(&mut ui, "// one\n")?;
    let mut journal = RecoveryJournal::start(&kept).ok_or("no journal")?;
    let _ = journal.tick(&mut ui, 0.0);
    let _ = journal.tick(&mut ui, 5.0);
    // Typing more is noticed too.
    edit(&mut ui, "// two\n")?;
    let _ = journal.tick(&mut ui, 6.0);
    let _ = journal.tick(&mut ui, 11.0);
    drop(journal);

    let mut journal = RecoveryJournal::start(&kept).ok_or("no journal")?;
    assert_eq!(journal.orphan_names(), ["counter.v"]);
    let mut again = app();
    let errors = journal.settle_orphans(RecoveryAnswer::Recover, &mut again, &[]);
    assert_eq!(errors, Vec::<String>::new());
    let unsaved = again.unsaved_sources();
    assert_eq!(unsaved.len(), 1, "it is still in no file");
    assert!(unsaved.iter().all(|s| s.text.ends_with("// one\n// two\n")));
    assert_eq!(read(&file)?, COUNTER);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// Save used to write over what another program had put into the file.
#[test]
fn a_source_that_another_program_changed_is_not_replaced_unasked() -> Result<(), String> {
    let dir = scratch_dir("source_changed")?;
    let file = dir.join("counter.v");
    fs::write(&file, COUNTER).map_err(|e| e.to_string())?;
    let mut ui = app();
    open_files(&mut ui, std::slice::from_ref(&file), &[]);
    edit(&mut ui, "// mine\n")?;
    let other = "// what the other program wrote\n";
    fs::write(&file, other).map_err(|e| e.to_string())?;
    ui.request_save();
    pump_until(&mut ui, None, |_| true)?;
    frame(&mut ui, None);
    assert!(asks(&ui, "modal.replace_file.replace"));
    assert_eq!(read(&file)?, other);
    assert_eq!(ui.unsaved_sources().len(), 1);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// A testbench opened alone was checked without the module it tests, which was then unknown.
#[test]
fn opening_one_source_reads_the_others_of_its_project() -> Result<(), String> {
    let dir = scratch_dir("source_project")?;
    let write = |name: &str, text: &str| fs::write(dir.join(name), text).map_err(|e| e.to_string());
    write(
        "lunarschem.toml",
        "[project]\nname = \"demo\"\n[digital]\nsources = [\"*.v\"]\n",
    )?;
    write("counter.v", "module counter;\nendmodule\n")?;
    write("tb.v", "module tb;\n  counter dut ();\nendmodule\n")?;
    let mut ui = app();
    super::super::workspace_files::open_workspace(&mut ui, &dir, &[])?;
    open_files(&mut ui, &[dir.join("tb.v")], &[]);
    pump_until(&mut ui, None, |ui| ui.digital.files.len() > 1)?;
    let names: Vec<&str> = ui.digital.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, ["tb.v", "counter.v"], "each is listed once");
    assert_eq!(ui.file_tabs().len(), 1, "only the one opened has a tab");
    assert_eq!(ui.active_file_tab().map(|t| t.name()), Some("tb.v"));
    assert_eq!(
        ui.digital.active_file().map(|f| f.path.as_str()),
        Some("tb.v")
    );
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// A recovered source came back alone, and the project's testbench did not run: its module was unknown.
#[test]
fn recovering_a_source_reads_the_others_of_its_project() -> Result<(), String> {
    let dir = scratch_dir("source_recovered")?;
    let write = |name: &str, text: &str| fs::write(dir.join(name), text).map_err(|e| e.to_string());
    let on_disk = "module counter;\nendmodule\n";
    write("lunarschem.toml", "[digital]\nsources = [\"*.v\"]\n")?;
    write("counter.v", on_disk)?;
    write("tb.v", "module tb;\n  counter dut ();\nendmodule\n")?;
    let mut ui = app();
    open_files(&mut ui, &[dir.join("counter.v")], &[]);
    let edited = "module counter;\n  wire a;\nendmodule\n";
    ui.digital.active_file_mut().ok_or("no source")?.text = edited.to_owned();
    let kept = ui.unsaved_sources().pop().ok_or("nothing is unsaved")?;

    let mut ui = app();
    super::super::workspace_files::open_workspace(&mut ui, &dir, &[])?;
    ui.recover_source(kept, Some(on_disk.to_owned()))?;
    pump_until(&mut ui, None, |ui| ui.digital.files.len() > 1)?;
    assert_eq!(ui.digital.files.len(), 2, "each is listed once");
    let shown = ui.digital.active_file().ok_or("no source is shown")?;
    assert_eq!(
        (shown.path.as_str(), shown.text.as_str()),
        ("counter.v", edited)
    );
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// Closing a workspace let go of its sources, and opening it again did not read them: the testbench
/// then failed on an unknown module.
#[test]
fn a_workspace_opened_again_reads_the_sources_of_its_testbench() -> Result<(), String> {
    let dir = scratch_dir("source_reopened")?;
    let write = |name: &str, text: &str| fs::write(dir.join(name), text).map_err(|e| e.to_string());
    write("lunarschem.toml", "[digital]\nsources = [\"*.v\"]\n")?;
    write("counter.v", "module counter;\nendmodule\n")?;
    write("tb.v", "module tb;\n  counter dut ();\nendmodule\n")?;
    let names = |ui: &LunarSchemUi| {
        let mut names: Vec<String> = ui.digital.files.iter().map(|f| f.path.clone()).collect();
        names.sort();
        names
    };
    let mut ui = app();
    super::super::workspace_files::open_workspace(&mut ui, &dir, &[])?;
    open_files(&mut ui, &[dir.join("tb.v")], &[]);
    pump_until(&mut ui, None, |ui| ui.digital.files.len() > 1)?;

    // The testbench's tab stays when the workspace is closed.
    ui.close_window_workspace();
    assert_eq!(names(&ui), ["tb.v"]);
    super::super::workspace_files::open_workspace(&mut ui, &dir, &[])?;
    pump_until(&mut ui, None, |ui| ui.digital.files.len() > 1)?;
    assert_eq!(names(&ui), ["counter.v", "tb.v"]);
    assert_eq!(ui.active_file_tab().map(|t| t.name()), Some("tb.v"));

    // With the tab closed too, the next one that opens reads them.
    let tab = ui.active_file_tab().ok_or("no source is shown")?.id();
    ui.close_file_tab(tab);
    ui.close_window_workspace();
    assert!(ui.digital.files.is_empty());
    super::super::workspace_files::open_workspace(&mut ui, &dir, &[])?;
    open_files(&mut ui, &[dir.join("tb.v")], &[]);
    pump_until(&mut ui, None, |ui| ui.digital.files.len() > 1)?;
    assert_eq!(names(&ui), ["counter.v", "tb.v"]);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// The file list stops in a very deep or large folder, and a refresh took the sources beyond for deleted.
#[test]
fn a_refresh_keeps_a_source_that_the_file_list_leaves_out() -> Result<(), String> {
    let dir = scratch_dir("source_deep")?;
    let below = ["ip"; 12].join("/");
    let deep = dir.join(&below);
    fs::create_dir_all(&deep).map_err(|e| e.to_string())?;
    let write = |path: PathBuf, text: &str| fs::write(path, text).map_err(|e| e.to_string());
    write(
        dir.join("lunarschem.toml"),
        &format!("[digital]\nsources = [\"*.v\", \"{below}/*.v\"]\n"),
    )?;
    write(deep.join("counter.v"), "module counter;\nendmodule\n")?;
    write(
        dir.join("tb.v"),
        "module tb;\n  counter dut ();\nendmodule\n",
    )?;
    let mut ui = app();
    super::super::workspace_files::open_workspace(&mut ui, &dir, &[])?;
    open_files(&mut ui, &[dir.join("tb.v")], &[]);
    pump_until(&mut ui, None, |ui| ui.digital.files.len() > 1)?;
    super::super::workspace_files::refresh_workspace_files(&mut ui, None);
    assert_eq!(ui.digital.files.len(), 2);

    fs::remove_file(deep.join("counter.v")).map_err(|e| e.to_string())?;
    super::super::workspace_files::refresh_workspace_files(&mut ui, None);
    assert_eq!(ui.digital.files.len(), 1, "a deleted one goes");
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// Two projects can each have an `rtl/pwm.v`. Saving the one closed the other's tab, with its unsaved edits.
#[test]
fn saving_a_source_keeps_the_edits_of_another_projects_file_of_that_name() -> Result<(), String> {
    let dir = scratch_dir("source_two_projects")?;
    for project in ["a", "b"] {
        let rtl = dir.join(project).join("rtl");
        fs::create_dir_all(&rtl).map_err(|e| e.to_string())?;
        let settings = dir.join(project).join("lunarschem.toml");
        fs::write(settings, "[digital]\nsources = [\"rtl/*.v\"]\n").map_err(|e| e.to_string())?;
        fs::write(rtl.join("pwm.v"), "module pwm; endmodule\n").map_err(|e| e.to_string())?;
    }
    let source = |project: &str| dir.join(project).join("rtl").join("pwm.v");
    let mut ui = app();
    let open = |ui: &mut LunarSchemUi, project: &str| -> Result<(), String> {
        super::super::workspace_files::open_workspace(ui, &dir.join(project), &[])?;
        open_files(ui, &[source(project)], &[]);
        pump_until(ui, None, |ui| !ui.digital.files.is_empty())?;
        edit(ui, &format!("// {project}\n"))
    };
    open(&mut ui, "a")?;
    open(&mut ui, "b")?;
    // The project in use has the plain name: its `[digital]` patterns pick what a run takes.
    let names: Vec<String> = ui.unsaved_sources().into_iter().map(|s| s.path).collect();
    assert_eq!(names, ["a/rtl/pwm.v", "rtl/pwm.v"]);

    ui.request_save();
    pump_until(&mut ui, None, |ui| ui.unsaved_sources().len() < 2)?;
    assert!(read(&source("b"))?.ends_with("// b\n"));
    let kept = ui.unsaved_sources().pop().ok_or("the edit is lost")?;
    assert!(kept.text.ends_with("// a\n"));
    assert_eq!(kept.path, "a/rtl/pwm.v");
    assert_eq!(ui.file_tabs().len(), 2);

    // Saved too, it stays out of the project in use.
    let tab = ui.file_tabs().first().map(|tab| tab.id()).ok_or("no tab")?;
    ui.show_file_tab(tab);
    for _ in 0..2 {
        edit(&mut ui, "// a, saved\n")?;
        ui.request_save();
        pump_until(&mut ui, None, |ui| ui.unsaved_sources().is_empty())?;
    }
    assert!(read(&source("a"))?.ends_with("// a, saved\n"));
    let mut names: Vec<&str> = ui.digital.files.iter().map(|f| f.path.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["pwm.v", "rtl/pwm.v"]);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
