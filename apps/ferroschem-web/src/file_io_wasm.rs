// SPDX-License-Identifier: GPL-3.0-or-later
//! `wasm32` browser DOM / File System Access API bindings for [`crate::file_io`].
//!
//! Uses a small `#[wasm_bindgen(inline_js = "...")]` ES module so we get progressive
//! enhancement (`window.showOpenFilePicker` / `window.showSaveFilePicker` with automatic
//! fallback to `<input type="file" multiple>` and `Blob` + `<a download>`) without
//! requiring unstable `web-sys` API flags.

use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::file_io::{
    MAX_OPEN_BATCH_FILES, MAX_WEB_FILE_BYTES, WebFileAction, WebFileChannel, WebFileEvent,
    WebOpenSource, WebPickedFile,
};

#[wasm_bindgen(inline_js = r#"
const fileHandles = new Map();
let nextHandleId = 1;

function isAbortError(err) {
  return Boolean(err && (err.name === "AbortError" || err.code === 20));
}

function isPickerUnsupportedError(err) {
  return Boolean(err && (err.name === "SecurityError" || err.name === "TypeError" || err.name === "NotAllowedError"));
}

function triggerDownload(filename, text) {
  const blob = new Blob([text], { type: "text/plain;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename || "Untitled.fsch";
  a.style.display = "none";
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

async function readBrowserFile(file, maxBytes, handleId) {
  const name = file.name || "Untitled.sch";
  if (file.size > maxBytes) {
    return { name, too_large: true, size: file.size, bytes: new Uint8Array(0), handle_id: handleId };
  }
  const buf = await file.arrayBuffer();
  return { name, too_large: false, size: file.size, bytes: new Uint8Array(buf), handle_id: handleId };
}

function openWithInputElement(maxFiles, maxBytes) {
  return new Promise((resolve, reject) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.accept = ".fsch,.fsym,.sch,.sym";
    input.style.display = "none";
    document.body.appendChild(input);

    let settled = false;
    const cleanup = () => {
      if (input.parentNode) {
        input.parentNode.removeChild(input);
      }
    };

    input.addEventListener("change", async () => {
      if (settled) return;
      settled = true;
      try {
        const list = Array.from(input.files || []).slice(0, maxFiles);
        const out = [];
        for (const f of list) {
          out.push(await readBrowserFile(f, maxBytes, null));
        }
        cleanup();
        resolve({ cancelled: out.length === 0, files: out });
      } catch (err) {
        cleanup();
        reject(err);
      }
    }, { once: true });

    input.addEventListener("cancel", () => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve({ cancelled: true, files: [] });
    }, { once: true });

    input.click();
  });
}

export async function ferroschem_fs_open(maxFiles, maxBytes) {
  if (typeof window.showOpenFilePicker === "function") {
    try {
      const handles = await window.showOpenFilePicker({
        multiple: true,
        types: [
          {
            description: "FerroSchem & xschem files",
            accept: { "text/plain": [".fsch", ".fsym", ".sch", ".sym"] },
          },
        ],
      });
      const slice = Array.from(handles || []).slice(0, maxFiles);
      const out = [];
      for (const handle of slice) {
        const file = await handle.getFile();
        const hid = nextHandleId++;
        fileHandles.set(hid, handle);
        out.push(await readBrowserFile(file, maxBytes, hid));
      }
      return { cancelled: false, files: out };
    } catch (err) {
      if (isAbortError(err)) {
        return { cancelled: true, files: [] };
      }
      if (!isPickerUnsupportedError(err)) {
        throw err;
      }
    }
  }
  return openWithInputElement(maxFiles, maxBytes);
}

export async function ferroschem_fs_save_handle(handleId, fallbackName, text) {
  const handle = fileHandles.get(handleId);
  if (!handle) {
    triggerDownload(fallbackName, text);
    return { saved: true, name: fallbackName, handle_id: null };
  }
  const writable = await handle.createWritable();
  try {
    await writable.write(text);
    await writable.close();
  } catch (err) {
    try { await writable.abort(); } catch (_) {}
    throw err;
  }
  return { saved: true, name: handle.name || fallbackName, handle_id: handleId };
}

export function ferroschem_fs_download_text(filename, text) {
  triggerDownload(filename, text);
}

export async function ferroschem_fs_save_as(suggestedName, isSymbol, nativeText, xschemText) {
  const pickTextForName = (name) => /\.(sch|sym)$/i.test(name || "") ? xschemText : nativeText;
  if (typeof window.showSaveFilePicker === "function") {
    try {
      const types = isSymbol
        ? [
            { description: "FerroSchem Symbol (*.fsym)", accept: { "text/plain": [".fsym"] } },
            { description: "xschem Symbol (*.sym)", accept: { "text/plain": [".sym"] } },
          ]
        : [
            { description: "FerroSchem Schematic (*.fsch)", accept: { "text/plain": [".fsch"] } },
            { description: "xschem Schematic (*.sch)", accept: { "text/plain": [".sch"] } },
          ];
      const handle = await window.showSaveFilePicker({
        suggestedName: suggestedName || (isSymbol ? "Untitled.fsym" : "Untitled.fsch"),
        types,
      });
      const chosenName = handle.name || suggestedName;
      const writable = await handle.createWritable();
      try {
        await writable.write(pickTextForName(chosenName));
        await writable.close();
      } catch (err) {
        try { await writable.abort(); } catch (_) {}
        throw err;
      }
      const hid = nextHandleId++;
      fileHandles.set(hid, handle);
      return { cancelled: false, name: chosenName, handle_id: hid };
    } catch (err) {
      if (isAbortError(err)) {
        return { cancelled: true, name: "", handle_id: null };
      }
      if (!isPickerUnsupportedError(err)) {
        throw err;
      }
    }
  }
  triggerDownload(suggestedName, pickTextForName(suggestedName));
  return { cancelled: false, name: suggestedName, handle_id: null };
}

export async function ferroschem_fs_export_spice(suggestedName, spice) {
  if (typeof window.showSaveFilePicker === "function") {
    try {
      const handle = await window.showSaveFilePicker({
        suggestedName: suggestedName || "design.cir",
        types: [
          { description: "SPICE Netlist", accept: { "text/plain": [".cir", ".spice", ".sp", ".net"] } },
        ],
      });
      const writable = await handle.createWritable();
      try {
        await writable.write(spice);
        await writable.close();
      } catch (err) {
        try { await writable.abort(); } catch (_) {}
        throw err;
      }
      return { cancelled: false, name: handle.name || suggestedName };
    } catch (err) {
      if (isAbortError(err)) {
        return { cancelled: true, name: "" };
      }
      if (!isPickerUnsupportedError(err)) {
        throw err;
      }
    }
  }
  triggerDownload(suggestedName || "design.cir", spice);
  return { cancelled: false, name: suggestedName || "design.cir" };
}

export function ferroschem_fs_forget_handle(handleId) {
  fileHandles.delete(handleId);
}
"#)]
extern "C" {
    fn ferroschem_fs_open(max_files: u32, max_bytes: u32) -> js_sys::Promise;
    fn ferroschem_fs_save_handle(
        handle_id: u32,
        fallback_name: &str,
        text: &str,
    ) -> js_sys::Promise;
    fn ferroschem_fs_download_text(filename: &str, text: &str);
    fn ferroschem_fs_save_as(
        suggested_name: &str,
        is_symbol: bool,
        native_text: &str,
        xschem_text: &str,
    ) -> js_sys::Promise;
    fn ferroschem_fs_export_spice(suggested_name: &str, spice: &str) -> js_sys::Promise;
    fn ferroschem_fs_forget_handle(handle_id: u32);
}

pub(crate) fn forget_handle(handle_id: u32) {
    ferroschem_fs_forget_handle(handle_id);
}

pub(crate) fn dispatch(action: WebFileAction, channel: WebFileChannel) {
    match action {
        WebFileAction::OpenDialog => {
            spawn_local(async move {
                let event = run_open_dialog().await;
                channel.push_event(event);
            });
        }
        WebFileAction::SaveHandle {
            tab_id,
            handle_id,
            fallback_name,
            text,
        } => {
            spawn_local(async move {
                let event = run_save_handle(tab_id, handle_id, &fallback_name, &text).await;
                channel.push_event(event);
            });
        }
        WebFileAction::DownloadSave {
            tab_id,
            filename,
            text,
        } => {
            ferroschem_fs_download_text(&filename, &text);
            channel.push_event(WebFileEvent::Saved {
                tab_id,
                saved_name: filename,
                handle_id: None,
            });
        }
        WebFileAction::SaveAsDialog {
            tab_id,
            suggested_name,
            is_symbol,
            native_text,
            xschem_text,
        } => {
            spawn_local(async move {
                let event = run_save_as(
                    tab_id,
                    &suggested_name,
                    is_symbol,
                    &native_text,
                    &xschem_text,
                )
                .await;
                channel.push_event(event);
            });
        }
        WebFileAction::ExportSpice {
            suggested_name,
            spice,
        } => {
            spawn_local(async move {
                let event = run_export_spice(&suggested_name, &spice).await;
                channel.push_event(event);
            });
        }
    }
}

async fn run_open_dialog() -> WebFileEvent {
    let promise = ferroschem_fs_open(MAX_OPEN_BATCH_FILES as u32, MAX_WEB_FILE_BYTES as u32);
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => return WebFileEvent::Error(format!("open failed: {}", js_err(&err))),
    };
    if prop_bool(&val, "cancelled").unwrap_or(false) {
        return WebFileEvent::Cancelled;
    }
    let Ok(files_val) = js_sys::Reflect::get(&val, &JsValue::from_str("files")) else {
        return WebFileEvent::Error("open dialog returned invalid payload".to_owned());
    };
    let files_arr = js_sys::Array::from(&files_val);
    let mut files = Vec::with_capacity(files_arr.length() as usize);
    for item in files_arr.iter() {
        let name = prop_string(&item, "name").unwrap_or_else(|| "Untitled.sch".to_owned());
        let too_large = prop_bool(&item, "too_large").unwrap_or(false);
        let declared_size_bytes = if too_large {
            prop_f64(&item, "size").map(|n| n.max(0.0) as u64)
        } else {
            None
        };
        let handle_id = prop_handle_id(&item);
        let bytes = js_sys::Reflect::get(&item, &JsValue::from_str("bytes"))
            .ok()
            .and_then(|v| v.dyn_into::<js_sys::Uint8Array>().ok())
            .map(|arr| arr.to_vec())
            .unwrap_or_default();
        files.push(WebPickedFile {
            name,
            bytes,
            handle_id,
            declared_size_bytes,
        });
    }
    WebFileEvent::Opened {
        source: WebOpenSource::FilePicker,
        files,
    }
}

async fn run_save_handle(
    tab_id: u64,
    handle_id: u32,
    fallback_name: &str,
    text: &str,
) -> WebFileEvent {
    let promise = ferroschem_fs_save_handle(handle_id, fallback_name, text);
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => return WebFileEvent::Error(format!("save failed: {}", js_err(&err))),
    };
    let saved_name = prop_string(&val, "name").unwrap_or_else(|| fallback_name.to_owned());
    let returned_handle = prop_handle_id(&val);
    WebFileEvent::Saved {
        tab_id,
        saved_name,
        handle_id: returned_handle,
    }
}

async fn run_save_as(
    tab_id: u64,
    suggested_name: &str,
    is_symbol: bool,
    native_text: &str,
    xschem_text: &str,
) -> WebFileEvent {
    let promise = ferroschem_fs_save_as(suggested_name, is_symbol, native_text, xschem_text);
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => return WebFileEvent::Error(format!("save as failed: {}", js_err(&err))),
    };
    if prop_bool(&val, "cancelled").unwrap_or(false) {
        return WebFileEvent::Cancelled;
    }
    let saved_name = prop_string(&val, "name").unwrap_or_else(|| suggested_name.to_owned());
    let handle_id = prop_handle_id(&val);
    WebFileEvent::Saved {
        tab_id,
        saved_name,
        handle_id,
    }
}

async fn run_export_spice(suggested_name: &str, spice: &str) -> WebFileEvent {
    let promise = ferroschem_fs_export_spice(suggested_name, spice);
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => return WebFileEvent::Error(format!("SPICE export failed: {}", js_err(&err))),
    };
    if prop_bool(&val, "cancelled").unwrap_or(false) {
        return WebFileEvent::Cancelled;
    }
    let saved_name = prop_string(&val, "name").unwrap_or_else(|| suggested_name.to_owned());
    WebFileEvent::ExportedSpice { saved_name }
}

fn prop_handle_id(obj: &JsValue) -> Option<u32> {
    prop_f64(obj, "handle_id").and_then(|n| {
        if n.is_finite() && n >= 1.0 && n <= f64::from(u32::MAX) {
            Some(n as u32)
        } else {
            None
        }
    })
}

fn prop_string(obj: &JsValue, key: &str) -> Option<String> {
    js_sys::Reflect::get(obj, &JsValue::from_str(key))
        .ok()
        .and_then(|v| v.as_string())
}

fn prop_bool(obj: &JsValue, key: &str) -> Option<bool> {
    js_sys::Reflect::get(obj, &JsValue::from_str(key))
        .ok()
        .and_then(|v| v.as_bool())
}

fn prop_f64(obj: &JsValue, key: &str) -> Option<f64> {
    js_sys::Reflect::get(obj, &JsValue::from_str(key))
        .ok()
        .and_then(|v| v.as_f64())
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
        .unwrap_or_else(|| "unknown browser error".to_owned())
}
