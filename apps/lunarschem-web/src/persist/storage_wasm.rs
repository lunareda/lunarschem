// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure-Rust `web-sys` `IndexedDB` backend for [`crate::storage`] (M7 Phase 2, ADR 0008).
//!
//! Uses only stable `web-sys` `Idb*` APIs (`IdbFactory`, `IdbOpenDbRequest`, `IdbDatabase`,
//! `IdbTransaction`, `IdbObjectStore`, `IdbRequest`) and scopes `Closure::once` handlers
//! across `JsFuture::from(promise).await` so every event listener is cleared and dropped
//! cleanly with zero leaked JS closures.

use std::collections::BTreeMap;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::JsValue;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Event, IdbDatabase, IdbObjectStore, IdbRequest, IdbTransaction, IdbTransactionMode,
    IdbVersionChangeEvent,
};

use crate::persist::layouts_web::{LAYOUT_PREFIX, page_of};
use crate::persist::page_locks;
use crate::storage::{
    KEY_LIBRARIES, KEY_PREFS, KEY_SYMBOLS, KEY_WORKSPACE, WebStorageBackend, WebStorageChannel,
    WebStorageEvent, doc_storage_key,
};

const DB_NAME: &str = "lunarschem_ide";
const DB_VERSION: u32 = 1;
const STORE_NAME: &str = "kv";

/// Browser `IndexedDB` persistence backend (`lunarschem_ide` v1, `"kv"` object store).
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
                Err(message) => channel.push_event(WebStorageEvent::WriteFailed { key, message }),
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

    fn claim_layouts(&self, page: String, channel: WebStorageChannel) {
        spawn_local(async move {
            // Held first, so that a page starting now cannot take what this one is about to write.
            page_locks::hold(&page).await;
            let keys = match run_list_keys(LAYOUT_PREFIX).await {
                Ok(keys) => keys,
                Err(err) => {
                    let text = format!("unsaved layouts could not be looked up: {err}");
                    channel.push_event(WebStorageEvent::Error(text));
                    return;
                }
            };
            let mut pages: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for key in keys {
                if let Some(owner) = page_of(&key).map(str::to_owned) {
                    pages.entry(owner).or_default().push(key);
                }
            }
            let mut left = Vec::new();
            for (owner, keys) in pages {
                if page_locks::hold(&owner).await {
                    left.extend(keys);
                }
            }
            channel.push_event(WebStorageEvent::LayoutsLeft { keys: left });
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

/// Wait until everything done in `tx` is stored, or undone with the error returned.
async fn await_transaction(tx: &IdbTransaction) -> Result<(), String> {
    let mut settle: Option<(js_sys::Function, js_sys::Function)> = None;
    let promise = js_sys::Promise::new(&mut |resolve, reject| settle = Some((resolve, reject)));
    let Some((resolve, reject)) = settle else {
        return Err("failed to initialize the IndexedDB transaction handlers".to_owned());
    };
    let on_complete = Closure::once(move |_ev: Event| {
        let _ = resolve.call0(&JsValue::NULL);
    });
    let aborted = tx.clone();
    let on_abort = Closure::once(move |_ev: Event| {
        let reason = aborted.error().map_or_else(
            || "the browser stopped the write".to_owned(),
            |err| match err.name().as_str() {
                "QuotaExceededError" => "the browser's storage is full".to_owned(),
                _ => err.message(),
            },
        );
        let _ = reject.call1(&JsValue::NULL, &JsValue::from_str(&reason));
    });
    tx.set_oncomplete(Some(on_complete.as_ref().unchecked_ref()));
    tx.set_onabort(Some(on_abort.as_ref().unchecked_ref()));
    let result = JsFuture::from(promise).await;
    tx.set_oncomplete(None);
    tx.set_onabort(None);
    result.map(|_| ()).map_err(|e| js_err(&e))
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

async fn run_list_keys(prefix: &str) -> Result<Vec<String>, String> {
    let db = open_database().await?;
    let keys = async {
        let store = open_store(&db, IdbTransactionMode::Readonly)?;
        let req = store.get_all_keys().map_err(|e| js_err(&e))?;
        await_idb_request(&req).await
    }
    .await;
    db.close();
    Ok(js_sys::Array::from(&keys?)
        .iter()
        .filter_map(|key| key.as_string())
        .filter(|key| key.starts_with(prefix))
        .collect())
}

async fn run_put(key: &str, value: &str) -> Result<(), String> {
    let db = open_database().await?;
    let outcome = async {
        let tx = db
            .transaction_with_str_and_mode(STORE_NAME, IdbTransactionMode::Readwrite)
            .map_err(|e| js_err(&e))?;
        tx.object_store(STORE_NAME)
            .and_then(|store| {
                store.put_with_key(&JsValue::from_str(value), &JsValue::from_str(key))
            })
            .map_err(|e| js_err(&e))?;
        // Only then is it stored: a full disk can still undo a request that was answered.
        await_transaction(&tx).await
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

/// A name for this run of the app that no other browser tab has.
pub(crate) fn new_page() -> String {
    let random = (js_sys::Math::random() * f64::from(u32::MAX)) as u32;
    format!("{}-{random:08x}", js_sys::Date::now() as u64)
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
