// SPDX-License-Identifier: GPL-3.0-or-later
//! Save in a browser that lets no page write a file: the design goes into the browser's storage.

use std::cell::RefCell;
use std::rc::Rc;

use lunarschem_core::Point;
use lunarschem_ui_egui::{FileHost, LunarSchemUi, WireElbowMode};
use lunarschem_web::bridge::{WebHosts, handle_web_platform_requests};
use lunarschem_web::file_io::{WebFileAction, WebFileIoHost};
use lunarschem_web::storage::{MemoryStorageBackend, WebStorageHost};

const TOP: &str = "v {xschem version=3.4.8}\nC {subcell.sym} 100 100 0 0 {name=x1}\n";
const CHILD: &str = "v {xschem version=3.4.8}\nN 0 0 40 0 {lab=SUB}\n";
const KEY: &str = "design:top.sch";

/// The app in a browser tab.
struct Page {
    ui: LunarSchemUi,
    hosts: WebHosts,
    /// The names of what was downloaded.
    downloads: Rc<RefCell<Vec<String>>>,
}

impl Page {
    fn open(backend: &MemoryStorageBackend) -> Self {
        let downloads = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&downloads);
        let file = WebFileIoHost::with_dispatcher(move |action, _| {
            if let WebFileAction::DownloadBytes { filename, .. }
            | WebFileAction::DownloadSave { filename, .. } = action
            {
                seen.borrow_mut().push(filename);
            }
        });
        let hosts = WebHosts {
            storage: WebStorageHost::with_backend(Box::new(backend.clone())),
            file,
            ..WebHosts::new()
        };
        let mut ui = LunarSchemUi::new();
        ui.file_host = FileHost::BrowserStorage;
        hosts_ready(Self {
            ui,
            hosts,
            downloads,
        })
    }

    /// Let the host answer until nothing is left to do.
    fn settle(&mut self) {
        for _ in 0..4 {
            handle_web_platform_requests(&mut self.ui, &mut self.hosts);
            let hosts = &mut self.hosts;
            let _ = hosts
                .storage
                .pump_events(&mut self.ui, &mut hosts.file, &mut hosts.library);
        }
    }

    fn save(&mut self) {
        self.ui.request_save();
        self.settle();
    }

    fn open_top(&mut self) -> Result<(), String> {
        let ui = &mut self.ui;
        ui.open_document("top.sch", TOP, Some("top.sch".to_owned()))?;
        ui.register_schematic_text("subcell.sch", CHILD)
    }

    /// Add a wire to the subcircuit, and go back up.
    fn edit_child(&mut self, y: f64) -> Result<(), String> {
        self.ui.descend_hierarchy("x1")?;
        self.ui.commit_wire(
            Point::new(0.0, y),
            Point::new(40.0, y),
            WireElbowMode::HorizontalFirst,
        );
        self.ui.ascend_hierarchy()
    }

    /// How many wires the subcircuit has, and whether anything is unsaved.
    fn child(&self) -> (usize, bool) {
        let id = self.ui.active_tab_id();
        let sheets = self.ui.sheets_of_tab(id);
        let child = sheets.iter().find(|s| s.name == "subcell.sch");
        let wires = child.map_or(0, |s| s.text.matches("\nN ").count());
        (wires, self.ui.is_active_dirty())
    }
}

fn hosts_ready(mut page: Page) -> Page {
    page.hosts.storage.request_bootstrap(&page.ui);
    page.settle();
    page
}

#[test]
fn save_keeps_the_design_and_its_sheets_in_the_browser_without_a_download() -> Result<(), String> {
    let backend = MemoryStorageBackend::new();
    let mut page = Page::open(&backend);
    page.open_top()?;
    page.edit_child(200.0)?;
    assert_eq!(page.child(), (2, true));
    page.save();
    assert_eq!(page.child(), (2, false), "{:?}", page.ui.last_error());
    assert!(page.downloads.borrow().is_empty());

    // After a reload, saved is still saved, down to the subcircuit.
    let mut page = Page::open(&backend);
    assert_eq!(page.child(), (2, false));
    page.edit_child(300.0)?;
    page.save();
    assert!(!page.ui.asks_to_replace(), "it is the same design");
    assert_eq!(page.child(), (3, false));

    // Changes given up with the tab are not in what Recent opens.
    page.edit_child(400.0)?;
    page.hosts
        .storage
        .flush_now(&mut page.ui, &page.hosts.file, &page.hosts.library);
    page.settle();
    let index = page.ui.active_tab_index();
    page.ui.close_tab(index);
    page.ui.request_open_recent("top.sch".to_owned());
    page.settle();
    assert_eq!(page.ui.source_path.as_deref(), Some("top.sch"));
    assert_eq!(page.child(), (3, false));

    // Deleted there, the open tab is the only one that has it.
    page.hosts.storage.delete_design(&mut page.ui, "top.sch");
    assert!(page.ui.is_active_dirty());
    assert!(page.ui.recent_docs.iter().all(|e| e.id != "top.sch"));
    assert!(!backend.snapshot().contains_key(KEY));
    Ok(())
}

#[test]
fn another_design_of_the_same_name_is_not_replaced_without_asking() -> Result<(), String> {
    let backend = MemoryStorageBackend::new();
    let mut page = Page::open(&backend);
    page.open_top()?;
    page.edit_child(200.0)?;
    page.save();
    let stored = backend.snapshot().get(KEY).cloned();
    assert!(stored.is_some());

    // Another file called top.sch, opened from disk in another browser tab.
    backend.insert_raw("workspace_v1", "{}");
    let mut page = Page::open(&backend);
    page.open_top()?;
    page.save();
    assert!(page.ui.asks_to_replace());
    assert_eq!(backend.snapshot().get(KEY), stored.as_ref());
    Ok(())
}

#[test]
fn a_design_the_browser_has_no_room_for_stays_unsaved_and_can_be_downloaded() -> Result<(), String>
{
    let backend = MemoryStorageBackend::new();
    let mut page = Page::open(&backend);
    page.open_top()?;
    page.edit_child(200.0)?;
    backend.refuse_writes(Some("the storage is full"));
    page.save();
    assert!(page.ui.is_active_dirty());
    let error = page.ui.last_error().unwrap_or_default().to_owned();
    assert!(error.contains("the storage is full"), "{error}");
    assert!(error.contains("Download a Copy"), "{error}");

    page.ui.download_copy();
    page.settle();
    assert_eq!(*page.downloads.borrow(), ["top.zip"]);
    assert!(page.ui.is_active_dirty(), "a copy is no save");
    Ok(())
}
