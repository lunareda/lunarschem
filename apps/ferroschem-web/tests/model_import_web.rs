// SPDX-License-Identifier: GPL-3.0-or-later
//! Imported model files are kept in browser storage and come back next visit.

use ferroschem_ui_egui::FerroSchemUi;
use ferroschem_web::bridge::{WebHosts, handle_web_platform_requests};
use ferroschem_web::storage::{MemoryStorageBackend, WebStorageHost};
use serde_json::Value;

const DIODES: &str = include_str!("../../../crates/sim/tests/fixtures/extmodel/diode_bjt.mod");

fn downloaded(ui: &mut FerroSchemUi) -> Result<Vec<String>, String> {
    let found = ui
        .session
        .execute("model.list", &Value::Null)
        .map_err(|e| e.to_string())?;
    Ok(found["imports"]
        .as_array()
        .map(|m| {
            m.iter()
                .filter_map(|r| r["id"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

#[test]
fn imported_models_survive_a_reload() -> Result<(), String> {
    let backend = MemoryStorageBackend::new();
    let mut hosts = WebHosts {
        storage: WebStorageHost::with_backend(Box::new(backend.clone())),
        ..WebHosts::new()
    };
    let mut ui = FerroSchemUi::new();
    hosts.storage.request_bootstrap(&ui);
    let _ = hosts
        .storage
        .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

    ui.deliver_model_file("diode_bjt.mod", DIODES.as_bytes().to_vec());
    ui.preview_model_import();
    ui.apply_model_import();
    let before = downloaded(&mut ui)?;
    assert!(!before.is_empty(), "nothing imported");
    handle_web_platform_requests(&mut ui, &mut hosts);
    let _ = hosts
        .storage
        .pump_events(&mut ui, &mut hosts.file, &mut hosts.library);

    // Next visit.
    let mut hosts2 = WebHosts {
        storage: WebStorageHost::with_backend(Box::new(backend)),
        ..WebHosts::new()
    };
    let mut ui2 = FerroSchemUi::new();
    hosts2.storage.request_bootstrap(&ui2);
    for _ in 0..3 {
        let _ = hosts2
            .storage
            .pump_events(&mut ui2, &mut hosts2.file, &mut hosts2.library);
    }
    assert_eq!(downloaded(&mut ui2)?, before);
    assert_eq!(ui2.downloaded_models().len(), 1);
    Ok(())
}
