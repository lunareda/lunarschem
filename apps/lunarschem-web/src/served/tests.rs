// SPDX-License-Identifier: GPL-3.0-or-later
//! The app with the files of the computer that serves it. `Computer` stands in for `serve`.

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::library_web::WebLibraryHost;

const TOP: &str = "v {xschem version=3.4.5 file_version=1.2}\nN 0 0 100 0 {lab=a}\n";

type Asked = Rc<RefCell<Vec<(String, Value, Ask, AnswerBox)>>>;

struct Page {
    ui: LunarSchemUi,
    library: WebLibraryHost,
    host: ServedHost,
    asked: Asked,
}

impl Page {
    fn open() -> Self {
        let asked: Asked = Rc::default();
        let sent = Rc::clone(&asked);
        let send = move |op: &str, body: Value, ask: Ask, answers: AnswerBox| {
            sent.borrow_mut().push((op.to_owned(), body, ask, answers));
        };
        let mut ui = LunarSchemUi::new();
        ui.env_status = lunarschem_ui_egui::HostEnvironmentStatus::web_initial();
        ui.enable_web_sim();
        let mut page = Self {
            ui,
            library: WebLibraryHost::new(),
            host: ServedHost::new("http://pc:1".to_owned(), "key".to_owned(), Box::new(send)),
            asked,
        };
        page.host.start(&mut page.ui, Vec::new());
        let folder = json!({ "root": "/work", "files": ["top.sch"], "dirs": [], "settings": {} });
        page.answer("open", folder);
        page.answer(
            "library",
            json!({ "libraries": [], "pdk": { "vars": {}, "model_dirs": [] } }),
        );
        page
    }

    /// Hand the app's requests to the host, answer the question `op`, and return what it asked.
    fn answer(&mut self, op: &str, answer: Value) -> Value {
        for request in self.ui.drain_platform_requests() {
            let _ = self.host.take(&mut self.ui, request);
        }
        let mut asked = self.asked.borrow_mut();
        let at = asked.iter().position(|(name, ..)| name == op);
        assert!(at.is_some(), "`{op}` was not asked");
        let Some((_, body, ask, answers)) = at.map(|at| asked.remove(at)) else {
            return Value::Null;
        };
        drop(asked);
        answers.put(ask, Ok(answer));
        self.host.pump(&mut self.ui, &mut self.library);
        body
    }
}

#[test]
fn a_design_opens_from_the_computer_and_saves_back_there() -> Result<(), String> {
    let mut page = Page::open();
    page.ui.request_open_workspace_file("/work", "top.sch");
    page.ui
        .drain_platform_requests()
        .into_iter()
        .for_each(|request| {
            let _ = page.host.take(&mut page.ui, request);
        });
    // The browser must not store its tabs without the one that is on its way.
    assert!(page.host.is_opening());
    let design = json!({ "stamp": "s1", "text": TOP, "symbols": [], "sheets": [] });
    page.answer("design", design);
    assert!(!page.host.is_opening());
    let tab = page.ui.tab_summaries().into_iter().find(|t| t.active);
    let tab = tab.ok_or("no tab")?;
    assert_eq!(tab.source_path.as_deref(), Some("/work/top.sch"));

    let wire = json!({ "a": { "x": 0.0, "y": 50.0 }, "b": { "x": 100.0, "y": 50.0 } });
    page.ui
        .session
        .execute("sch.wire.add", &wire)
        .map_err(|e| e.to_string())?;
    page.ui.request_save();
    // Someone changed the file on the computer meanwhile: the app asks, and stays unsaved.
    let changed = json!({ "changed": [{ "path": "/work/top.sch", "stamp": "s2" }] });
    let sent = page.answer("write", changed);
    assert_eq!(sent["files"][0]["known"], "s1");
    assert!(page.ui.is_active_dirty());
    assert!(page.ui.asks_to_replace());

    page.ui.request_save();
    let written = json!({ "stamps": { "/work/top.sch": "s3" }, "files": ["top.sch"], "dirs": [] });
    page.answer("write", written);
    assert!(!page.ui.is_active_dirty());
    Ok(())
}

/// The page cannot read the Verilog of a block itself. It asks the computer, then runs.
#[test]
fn a_run_reads_the_sources_of_its_blocks_from_the_computer() -> Result<(), String> {
    let mut page = Page::open();
    page.ui.request_open_workspace_file("/work", "tb.lsch");
    let symbol = r#"(lunarschem_sym (version 1)
  (prop "type" "hdl") (prop "template" "name=U1") (prop "hdl_module" "inv")
  (prop "hdl_language" "verilog") (prop "hdl_sources" "rtl/inv.v")
  (pin "a" (dir in) (at -20 0) (size 5 5)) (pin "y" (dir out) (at 20 0) (size 5 5)))"#;
    let text = r#"(lunarschem_sch (version 1)
  (instance "inv.lsym" (at 0 0) (rot 0) (flip false) (prop "name" "U1"))
  (instance "devices/code_shown.sym" (at 0 100) (rot 0) (flip false) (prop "name" "S")
    (prop "value" ".tran 1n 10n")))"#;
    let symbols = json!([{ "name": "inv.lsym", "text": symbol }]);
    page.answer(
        "design",
        json!({ "stamp": "s1", "text": text, "symbols": symbols, "sheets": [] }),
    );
    let runs = |page: &mut Page| {
        let requests = page.ui.drain_platform_requests();
        requests
            .iter()
            .filter(|r| matches!(r, PlatformRequest::RunSimulation { cosim: Some(_), .. }))
            .count()
    };

    page.ui.trigger_run_sim();
    let file = json!({ "name": "rtl/inv.v", "path": "/work/rtl/inv.v", "stamp": "v1",
        "text": "module inv(input a, output y); assign y = ~a; endmodule" });
    let asked = page.answer("sources", json!({ "files": [file] }));
    assert_eq!(asked["sources"], json!(["rtl/inv.v"]));
    assert_eq!(runs(&mut page), 1, "{:?}", page.ui.last_error());

    // One that is not there is asked for once, and the run says so.
    page.ui.digital.files.clear();
    page.ui.session.lend_sources(Vec::new());
    page.ui.trigger_run_sim();
    page.answer("sources", json!({ "files": [] }));
    assert_eq!(runs(&mut page), 0);
    assert!(page.asked.borrow().is_empty());
    assert!(page.ui.last_error().is_some());
    Ok(())
}

/// A new design has no file, and the browser's own dialog would save it to the wrong device.
#[test]
fn a_new_design_asks_for_a_name_in_the_served_folder() {
    let mut page = Page::open();
    page.ui.open_new_tab();
    page.ui.request_save();
    for request in page.ui.drain_platform_requests() {
        assert!(page.host.take(&mut page.ui, request).is_none());
    }
    assert!(page.ui.workspace_ui.dialog.is_some());
}

/// Files of the device itself still open and save as in the web app on its own.
#[test]
fn what_is_not_in_the_served_folder_stays_with_the_browser() {
    let mut page = Page::open();
    let elsewhere = PlatformRequest::OpenRecent {
        id: "/workshop/amp.sch".to_owned(),
    };
    assert!(page.host.take(&mut page.ui, elsewhere).is_some());
    let dialog = PlatformRequest::OpenFileDialog;
    assert!(page.host.take(&mut page.ui, dialog).is_some());
}
