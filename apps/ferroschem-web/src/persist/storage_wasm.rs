// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust `web-sys` `IndexedDB` backend for [`crate::storage`] (M7 Phase 2, ADR 0008).
//!
//! Uses only stable `web-sys` `Idb*` APIs (`IdbFactory`, `IdbOpenDbRequest`, `IdbDatabase`,
//! `IdbTransaction`, `IdbObjectStore`, `IdbRequest`) and scopes `Closure::once` handlers
//! across `JsFuture::from(promise).await` so every event listener is cleared and dropped
//! cleanly with zero leaked JS closures.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::JsValue;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Event, IdbDatabase, IdbObjectStore, IdbRequest, IdbTransactionMode, IdbVersionChangeEvent,
};

use crate::storage::{
    KEY_LIBRARIES, KEY_PREFS, KEY_SYMBOLS, KEY_WORKSPACE, WebStorageBackend, WebStorageChannel,
    WebStorageEvent, doc_storage_key,
};

const DB_NAME: &str = "ferroschem_ide";
const DB_VERSION: u32 = 1;
const STORE_NAME: &str = "kv";

/// Browser `IndexedDB` persistence backend (`ferroschem_ide` v1, `"kv"` object store).
#[derive(Debug, Default)]
pub struct IndexedDbBackend;

impl IndexedDbBackend {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl WebStorageBackend for IndexedDbBackend {
    fn load_bootstrap(&self, channel: WebStorageChannel) {
        spawn_local(async move {
            match run_load_bootstrap().await {
                Ok((prefs_json, workspace_json, symbols_json, libraries_json)) => {
                    channel.push_event(WebStorageEvent::BootstrapLoaded {
                        prefs_json,
                        workspace_json,
                        symbols_json,
                        libraries_json,
                    });
                }
                Err(err) => {
                    // Always unblock bootstrap so auto-save still works in restricted modes.
                    channel.push_event(WebStorageEvent::BootstrapLoaded {
                        prefs_json: None,
                        workspace_json: None,
                        symbols_json: None,
                        libraries_json: None,
                    });
                    channel.push_event(WebStorageEvent::Error(format!(
                        "offline storage unavailable: {err}"
                    )));
                }
            }
        });
    }

    fn put_json(&self, key: String, value: String, channel: WebStorageChannel) {
        spawn_local(async move {
            match run_put(&key, &value).await {
                Ok(()) => channel.push_event(WebStorageEvent::WriteComplete { key }),
                Err(err) => channel.push_event(WebStorageEvent::Error(format!(
                    "offline storage write `{key}` failed: {err}"
                ))),
            }
        });
    }

    fn load_document(&self, doc_id: String, channel: WebStorageChannel) {
        spawn_local(async move {
            let key = doc_storage_key(&doc_id);
            match run_get(&key).await {
                Ok(json) => channel.push_event(WebStorageEvent::DocumentLoaded { doc_id, json }),
                Err(err) => {
                    channel.push_event(WebStorageEvent::DocumentLoaded { doc_id, json: None });
                    channel.push_event(WebStorageEvent::Error(format!(
                        "offline document load failed: {err}"
                    )));
                }
            }
        });
    }

    fn delete_key(&self, key: String, channel: WebStorageChannel) {
        spawn_local(async move {
            if let Err(err) = run_delete(&key).await {
                channel.push_event(WebStorageEvent::Error(format!(
                    "offline storage delete `{key}` failed: {err}"
                )));
            }
        });
    }

    fn load_key(&self, key: String, channel: WebStorageChannel) {
        spawn_local(async move {
            match run_get(&key).await {
                Ok(value) => channel.push_event(WebStorageEvent::KeyLoaded { key, value }),
                Err(err) => {
                    // Answered all the same, so nothing waits on it for ever.
                    channel.push_event(WebStorageEvent::KeyLoaded {
                        key: key.clone(),
                        value: None,
                    });
                    channel.push_event(WebStorageEvent::Error(format!(
                        "offline storage read `{key}` failed: {err}"
                    )));
                }
            }
        });
    }
}

async fn open_database() -> Result<IdbDatabase, String> {
    let window = web_sys::window().ok_or_else(|| "missing browser Window".to_owned())?;
    let factory = window
        .indexed_db()
        .map_err(|e| js_err(&e))?
        .ok_or_else(|| "IndexedDB is not exposed by this browser".to_owned())?;

    let open_req = factory
        .open_with_u32(DB_NAME, DB_VERSION)
        .map_err(|e| js_err(&e))?;

    let upgrade_req = open_req.clone();
    let on_upgrade = Closure::once(move |_ev: IdbVersionChangeEvent| {
        if let Ok(val) = upgrade_req.result()
            && let Ok(db) = val.dyn_into::<IdbDatabase>()
            && !db.object_store_names().contains(STORE_NAME)
        {
            let _ = db.create_object_store(STORE_NAME);
        }
    });
    open_req.set_onupgradeneeded(Some(on_upgrade.as_ref().unchecked_ref()));

    let outcome = await_idb_request(open_req.as_ref()).await;
    open_req.set_onupgradeneeded(None);
    drop(on_upgrade);

    let db_val = outcome?;
    db_val
        .dyn_into::<IdbDatabase>()
        .map_err(|_| "IndexedDB open did not return an IdbDatabase".to_owned())
}

async fn await_idb_request(req: &IdbRequest) -> Result<JsValue, String> {
    let mut resolve_fn: Option<js_sys::Function> = None;
    let mut reject_fn: Option<js_sys::Function> = None;
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        resolve_fn = Some(resolve);
        reject_fn = Some(reject);
    });
    let Some(resolve) = resolve_fn else {
        return Err("failed to initialize IndexedDB Promise resolve handler".to_owned());
    };
    let Some(reject) = reject_fn else {
        return Err("failed to initialize IndexedDB Promise reject handler".to_owned());
    };

    let reject_ok = reject.clone();
    let req_ok = req.clone();
    let on_success = Closure::once(move |_ev: Event| match req_ok.result() {
        Ok(val) => {
            let _ = resolve.call1(&JsValue::NULL, &val);
        }
        Err(err) => {
            let _ = reject_ok.call1(&JsValue::NULL, &err);
        }
    });

    let req_err = req.clone();
    let on_error = Closure::once(move |_ev: Event| {
        let msg = req_err
            .error()
            .ok()
            .flatten()
            .map(|dom_err| dom_err.message())
            .unwrap_or_else(|| "IndexedDB request failed".to_owned());
        let _ = reject.call1(&JsValue::NULL, &JsValue::from_str(&msg));
    });

    req.set_onsuccess(Some(on_success.as_ref().unchecked_ref()));
    req.set_onerror(Some(on_error.as_ref().unchecked_ref()));

    let result = JsFuture::from(promise).await;
    req.set_onsuccess(None);
    req.set_onerror(None);
    drop(on_success);
    drop(on_error);

    result.map_err(|e| js_err(&e))
}

fn open_store(db: &IdbDatabase, mode: IdbTransactionMode) -> Result<IdbObjectStore, String> {
    let tx = db
        .transaction_with_str_and_mode(STORE_NAME, mode)
        .map_err(|e| js_err(&e))?;
    tx.object_store(STORE_NAME).map_err(|e| js_err(&e))
}

async fn get_from_store(db: &IdbDatabase, key: &str) -> Result<Option<String>, String> {
    let store = open_store(db, IdbTransactionMode::Readonly)?;
    let req = store.get(&JsValue::from_str(key)).map_err(|e| js_err(&e))?;
    let val = await_idb_request(&req).await?;
    if val.is_undefined() || val.is_null() {
        return Ok(None);
    }
    Ok(val.as_string())
}

type BootstrapTuple = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

async fn run_load_bootstrap() -> Result<BootstrapTuple, String> {
    let db = open_database().await?;
    let prefs = get_from_store(&db, KEY_PREFS).await;
    let workspace = get_from_store(&db, KEY_WORKSPACE).await;
    let symbols = get_from_store(&db, KEY_SYMBOLS).await;
    let libraries = get_from_store(&db, KEY_LIBRARIES).await;
    db.close();
    Ok((prefs?, workspace?, symbols?, libraries?))
}

async fn run_get(key: &str) -> Result<Option<String>, String> {
    let db = open_database().await?;
    let val = get_from_store(&db, key).await;
    db.close();
    val
}

async fn run_put(key: &str, value: &str) -> Result<(), String> {
    let db = open_database().await?;
    let outcome = async {
        let store = open_store(&db, IdbTransactionMode::Readwrite)?;
        let req = store
            .put_with_key(&JsValue::from_str(value), &JsValue::from_str(key))
            .map_err(|e| js_err(&e))?;
        await_idb_request(&req).await?;
        Ok(())
    }
    .await;
    db.close();
    outcome
}

async fn run_delete(key: &str) -> Result<(), String> {
    let db = open_database().await?;
    let outcome = async {
        let store = open_store(&db, IdbTransactionMode::Readwrite)?;
        let req = store
            .delete(&JsValue::from_str(key))
            .map_err(|e| js_err(&e))?;
        await_idb_request(&req).await?;
        Ok(())
    }
    .await;
    db.close();
    outcome
}

fn js_err(err: &JsValue) -> String {
    if let Some(text) = err.as_string() {
        return text;
    }
    if let Some(js_err) = err.dyn_ref::<js_sys::Error>() {
        return js_err.message().into();
    }
    js_sys::JSON::stringify(err)
        .ok()
        .and_then(|s| s.as_string())
        .unwrap_or_else(|| "unknown IndexedDB error".to_owned())
}
