// SPDX-License-Identifier: GPL-3.0-or-later
//! `wasm32` browser DOM / File System Access API bindings for [`crate::file_io`].
//!
//! Uses a small `#[wasm_bindgen(inline_js = "...")]` ES module so we get progressive
//! enhancement (`window.showOpenFilePicker` / `window.showSaveFilePicker` with automatic
//! fallback to `<input type="file" multiple>` and `Blob` + `<a download>`) without
//! requiring unstable `web-sys` API flags.

use std::collections::{HashSet, VecDeque};

use lunarschem_engine::placed_magic_cells;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use lunarschem_ui_egui::workspace::WorkspaceFileKind;

use crate::file_io::{
    MAX_OPEN_BATCH_FILES, MAX_WEB_FILE_BYTES, MAX_WEB_LAYOUT_BYTES, MAX_WEB_SCRIPT_BYTES,
    WebFileAction, WebFileChannel, WebFileEvent, WebOpenSource, WebPickedFile, is_symbol_filename,
};
use crate::files::folder_layouts::{FolderFile, MagicCells, lefs_for};
use crate::files::workspace_web::{FolderFileUse, workspace_file_use};
use crate::library_web::{
    MAX_WEB_LIB_FILE_BYTES, MAX_WEB_LIB_MODELS, MAX_WEB_LIB_SYMBOLS, WebLibraryChannel,
    WebLibraryEvent, is_model_filename,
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
  a.download = filename || "Untitled.lsch";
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

const DESIGN_FILES = [".lsch", ".lsym", ".sch", ".sym", ".fsch", ".fsym"];
const OTHER_FILES = [
  ".gds", ".gds2", ".gdsii", ".gz", ".mag", ".def", ".lef", ".tlef", ".raw", ".vcd", ".fst", ".v", ".sv", ".vh", ".svh",
  ".vhd", ".vhdl", ".lib", ".mod", ".model", ".sub", ".cir", ".sp", ".spi", ".spice", ".ckt",
  ".inc", ".lua", ".tcl",
];

function openWithInputElement(maxFiles, maxBytes) {
  return new Promise((resolve, reject) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.accept = [...DESIGN_FILES, ...OTHER_FILES].join(",");
    input.style.display = "none";
    document.body.appendChild(input);

    let settled = false;
    let focusTimer = null;
    const onFocus = () => {
      if (settled || focusTimer !== null) return;
      focusTimer = setTimeout(() => {
        if (settled) return;
        settled = true;
        cleanup();
        resolve({ cancelled: true });
      }, 500);
    };
    const cleanup = () => {
      if (focusTimer !== null) {
        clearTimeout(focusTimer);
        focusTimer = null;
      }
      window.removeEventListener("focus", onFocus);
      if (input.parentNode) {
        input.parentNode.removeChild(input);
      }
    };

    window.addEventListener("focus", onFocus);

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

export async function lunarschem_fs_open(maxFiles, maxBytes) {
  if (typeof window.showOpenFilePicker === "function") {
    try {
      const handles = await window.showOpenFilePicker({
        multiple: true,
        types: [
          {
            description: "All LunarSchem files",
            accept: { "text/plain": DESIGN_FILES, "application/octet-stream": OTHER_FILES },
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

export async function lunarschem_fs_save_handle(handleId, fallbackName, text) {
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

export function lunarschem_fs_download_text(filename, text) {
  triggerDownload(filename, text);
}

export function lunarschem_fs_download_bytes(filename, mime, bytes) {
  const blob = new Blob([bytes], { type: mime || "application/octet-stream" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename || "waveform.raw";
  a.style.display = "none";
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function lunarschem_fs_open_raw(maxBytes) {
  return openSingleFileInput(".raw,.vcd,.fst", maxBytes);
}

export function lunarschem_fs_open_script(maxBytes) {
  return openSingleFileInput(".lua,.tcl", maxBytes);
}

export function lunarschem_fs_open_hdl(maxBytes) {
  return openSingleFileInput(".v,.sv,.vh,.svh,.vhd,.vhdl", maxBytes);
}

export function lunarschem_fs_open_model(maxBytes) {
  return openSingleFileInput(".lib,.mod,.model,.cir,.sub,.sp,.spi,.spice,.inc,.ckt,.txt,.zip", maxBytes);
}

export function lunarschem_fs_open_layouts(maxFiles, maxBytes) {
  // A cell to place comes from one GDSII file.
  const others = maxFiles > 1 ? ",.mag,.def,.lef,.tlef" : "";
  return openFileInput(".gds,.gds2,.gdsii,.gz" + others, maxFiles, maxBytes);
}

export function lunarschem_fs_open_waveforms(maxFiles, maxBytes) {
  return openFileInput(".raw,.vcd,.fst", maxFiles, maxBytes);
}

async function openSingleFileInput(acceptExt, maxBytes) {
  const picked = await openFileInput(acceptExt, 1, maxBytes);
  return picked.cancelled ? picked : { cancelled: false, file: picked.files[0] };
}

function openFileInput(acceptExt, maxFiles, maxBytes) {
  return new Promise((resolve, reject) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = maxFiles > 1;
    input.accept = acceptExt;
    input.style.display = "none";
    document.body.appendChild(input);

    let settled = false;
    let focusTimer = null;
    const onFocus = () => {
      if (settled || focusTimer !== null) return;
      focusTimer = setTimeout(() => {
        if (settled) return;
        settled = true;
        cleanup();
        resolve({ cancelled: true });
      }, 500);
    };
    const cleanup = () => {
      if (focusTimer !== null) {
        clearTimeout(focusTimer);
        focusTimer = null;
      }
      window.removeEventListener("focus", onFocus);
      if (input.parentNode) {
        input.parentNode.removeChild(input);
      }
    };

    window.addEventListener("focus", onFocus);

    input.addEventListener("change", async () => {
      if (settled) return;
      settled = true;
      try {
        const picked = Array.from(input.files || []);
        if (picked.length === 0) {
          cleanup();
          resolve({ cancelled: true });
          return;
        }
        if (picked.length > maxFiles) {
          throw new Error(`cannot open more than ${maxFiles} files at once`);
        }
        const files = [];
        for (const f of picked) {
          files.push(await readBrowserFile(f, maxBytes, null));
        }
        cleanup();
        resolve({ cancelled: false, files });
      } catch (err) {
        cleanup();
        reject(err);
      }
    }, { once: true });

    input.addEventListener("cancel", () => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve({ cancelled: true });
    }, { once: true });

    input.click();
  });
}

export async function lunarschem_fs_save_as(suggestedName, isSymbol, nativeText, xschemText) {
  const pickTextForName = (name) => /\.(sch|sym)$/i.test(name || "") ? xschemText : nativeText;
  const hasUserActivation = !navigator.userActivation || navigator.userActivation.isActive;
  if (hasUserActivation && typeof window.showSaveFilePicker === "function") {
    try {
      const types = isSymbol
        ? [
            { description: "LunarSchem Symbol (*.lsym)", accept: { "text/plain": [".lsym"] } },
            { description: "xschem Symbol (*.sym)", accept: { "text/plain": [".sym"] } },
          ]
        : [
            { description: "LunarSchem Schematic (*.lsch)", accept: { "text/plain": [".lsch"] } },
            { description: "xschem Schematic (*.sch)", accept: { "text/plain": [".sch"] } },
          ];
      const handle = await window.showSaveFilePicker({
        suggestedName: suggestedName || (isSymbol ? "Untitled.lsym" : "Untitled.lsch"),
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

// Whether this browser lets a page write files. Not all do.
export function lunarschem_fs_can_write() {
  return typeof window.showSaveFilePicker === "function";
}

export function lunarschem_fs_forget_handle(handleId) {
  fileHandles.delete(handleId);
}

// What `fileUse(path)` answers for a file of a picked folder.
const USE_READ = 1;
const USE_LIST = 2;
const MAX_LISTED_FILES = 4000;

// The files of the folders opened as workspaces, by folder name, to read one when it is opened.
const workspaceFolders = new Map();

function keepWorkspaceFolder(bundleName, sources) {
  workspaceFolders.set(bundleName.trim(), sources);
}

// Take one file of a picked folder: read it, or only list it. `source` is a handle or a File.
async function takeFolderFile(rel, source, pick) {
  const use = pick.fileUse(rel);
  if (use !== USE_READ && use !== USE_LIST) return;
  if (pick.workspace && pick.sources.size < MAX_LISTED_FILES) {
    pick.sources.set(rel, source);
  }
  if (use === USE_READ && pick.readCount < pick.maxFiles) {
    pick.readCount += 1;
    const file = typeof source.getFile === "function" ? await source.getFile() : source;
    const read = await readBrowserFile(file, pick.maxBytes, null);
    read.name = rel;
    pick.out.push(read);
  } else if (pick.workspace && pick.out.length < pick.maxFiles + MAX_LISTED_FILES) {
    pick.out.push({ name: rel, bytes: new Uint8Array(0) });
  }
}

async function collectDirHandle(dirHandle, prefix, depth, pick) {
  if (depth > (pick.workspace ? 10 : 6)) return;
  for await (const [entryName, handle] of dirHandle.entries()) {
    if (!pick.workspace && pick.readCount >= pick.maxFiles) break;
    if (!entryName || entryName.startsWith(".")) continue;
    const rel = prefix ? `${prefix}/${entryName}` : entryName;
    if (handle.kind === "directory") {
      await collectDirHandle(handle, rel, depth + 1, pick);
    } else if (handle.kind === "file") {
      await takeFolderFile(rel, handle, pick);
    }
  }
}

// Every file of the opened folders, as [folder, path in it].
export function lunarschem_fs_folder_files() {
  const out = [];
  for (const [folder, sources] of workspaceFolders) {
    for (const rel of sources.keys()) out.push([folder, rel]);
  }
  return out;
}

export async function lunarschem_fs_open_folder_file(folder, rel, maxBytes) {
  const source = workspaceFolders.get(folder)?.get(rel);
  if (!source) {
    throw new Error("open the folder again, the browser no longer has access to it");
  }
  const file = typeof source.getFile === "function" ? await source.getFile() : source;
  return await readBrowserFile(file, maxBytes, null);
}

function importFolderWithInput(pick) {
  return new Promise((resolve, reject) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.setAttribute("webkitdirectory", "");
    input.setAttribute("directory", "");
    input.style.display = "none";
    document.body.appendChild(input);

    let settled = false;
    let focusTimer = null;
    const onFocus = () => {
      if (settled || focusTimer !== null) return;
      focusTimer = setTimeout(() => {
        if (settled) return;
        settled = true;
        cleanup();
        resolve({ cancelled: true });
      }, 500);
    };
    const cleanup = () => {
      if (focusTimer !== null) {
        clearTimeout(focusTimer);
        focusTimer = null;
      }
      window.removeEventListener("focus", onFocus);
      if (input.parentNode) {
        input.parentNode.removeChild(input);
      }
    };

    window.addEventListener("focus", onFocus);

    input.addEventListener("change", async () => {
      if (settled) return;
      settled = true;
      try {
        const list = Array.from(input.files || []);
        let bundleName = "imported_library";
        for (const f of list) {
          const relRaw = (f.webkitRelativePath || f.name || "").replace(/\\/g, "/");
          const parts = relRaw.split("/").filter(Boolean);
          let rel = relRaw;
          if (parts.length > 1) {
            if (bundleName === "imported_library") {
              bundleName = parts[0];
            }
            rel = parts.slice(1).join("/");
          }
          if (rel.split("/").some((part) => part.startsWith("."))) continue;
          await takeFolderFile(rel, f, pick);
        }
        cleanup();
        if (pick.workspace) keepWorkspaceFolder(bundleName, pick.sources);
        resolve({ cancelled: list.length === 0, bundle_name: bundleName, files: pick.out });
      } catch (err) {
        cleanup();
        reject(err);
      }
    }, { once: true });

    input.addEventListener("cancel", () => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve({ cancelled: true, bundle_name: "", files: [] });
    }, { once: true });

    input.click();
  });
}

export async function lunarschem_fs_import_folder(maxFiles, maxBytes, workspace, fileUse) {
  const newPick = () => (
    { maxFiles, maxBytes, workspace, fileUse, readCount: 0, out: [], sources: new Map() }
  );
  if (typeof window.showDirectoryPicker === "function") {
    try {
      const dirHandle = await window.showDirectoryPicker({ mode: "read" });
      const pick = newPick();
      await collectDirHandle(dirHandle, "", 0, pick);
      if (workspace) keepWorkspaceFolder(dirHandle.name || "imported_library", pick.sources);
      return {
        cancelled: false,
        bundle_name: dirHandle.name || "imported_library",
        files: pick.out,
      };
    } catch (err) {
      if (isAbortError(err)) {
        return { cancelled: true, bundle_name: "", files: [] };
      }
      if (!isPickerUnsupportedError(err)) {
        throw err;
      }
    }
  }
  return importFolderWithInput(newPick());
}
"#)]
extern "C" {
    fn lunarschem_fs_open(max_files: u32, max_bytes: u32) -> js_sys::Promise;
    fn lunarschem_fs_import_folder(
        max_files: u32,
        max_bytes: u32,
        workspace: bool,
        file_use: &Closure<dyn Fn(String) -> u32>,
    ) -> js_sys::Promise;
    fn lunarschem_fs_folder_files() -> js_sys::Array;
    fn lunarschem_fs_open_folder_file(folder: &str, rel: &str, max_bytes: u32) -> js_sys::Promise;
    fn lunarschem_fs_save_handle(
        handle_id: u32,
        fallback_name: &str,
        text: &str,
    ) -> js_sys::Promise;
    fn lunarschem_fs_download_text(filename: &str, text: &str);
    fn lunarschem_fs_download_bytes(filename: &str, mime: &str, bytes: &[u8]);
    fn lunarschem_fs_open_raw(max_bytes: u32) -> js_sys::Promise;
    fn lunarschem_fs_open_script(max_bytes: u32) -> js_sys::Promise;
    fn lunarschem_fs_open_hdl(max_bytes: u32) -> js_sys::Promise;
    fn lunarschem_fs_open_layouts(max_files: u32, max_bytes: u32) -> js_sys::Promise;
    fn lunarschem_fs_open_waveforms(max_files: u32, max_bytes: u32) -> js_sys::Promise;
    fn lunarschem_fs_open_model(max_bytes: u32) -> js_sys::Promise;
    fn lunarschem_fs_save_as(
        suggested_name: &str,
        is_symbol: bool,
        native_text: &str,
        xschem_text: &str,
    ) -> js_sys::Promise;
    fn lunarschem_fs_forget_handle(handle_id: u32);
    fn lunarschem_fs_can_write() -> bool;
}

/// Whether this browser lets a page write files.
pub(crate) fn can_write_files() -> bool {
    lunarschem_fs_can_write()
}

pub(crate) fn forget_handle(handle_id: u32) {
    lunarschem_fs_forget_handle(handle_id);
}

/// Pick a folder; `workspace` also takes its schematics, settings files and scripts.
pub(crate) fn trigger_import_library_folder(channel: WebLibraryChannel, workspace: bool) {
    spawn_local(async move {
        let event = run_import_folder(workspace).await;
        channel.push_event(event);
    });
}

async fn run_import_folder(workspace: bool) -> WebLibraryEvent {
    let max_files = (MAX_WEB_LIB_SYMBOLS + MAX_WEB_LIB_MODELS) as u32;
    // Kept until the picker is done, which calls it for every file.
    let file_use = Closure::<dyn Fn(String) -> u32>::new(move |rel: String| {
        if workspace {
            workspace_file_use(&rel) as u32
        } else if is_symbol_filename(&rel) || is_model_filename(&rel) {
            FolderFileUse::Read as u32
        } else {
            FolderFileUse::Skip as u32
        }
    });
    let promise = lunarschem_fs_import_folder(
        max_files,
        MAX_WEB_LIB_FILE_BYTES as u32,
        workspace,
        &file_use,
    );
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => {
            return WebLibraryEvent::Error(format!("folder import failed: {}", js_err(&err)));
        }
    };
    if prop_bool(&val, "cancelled").unwrap_or(false) {
        return WebLibraryEvent::Cancelled;
    }
    let bundle_name =
        prop_string(&val, "bundle_name").unwrap_or_else(|| "imported_library".to_owned());
    let Ok(files_val) = js_sys::Reflect::get(&val, &JsValue::from_str("files")) else {
        return WebLibraryEvent::Error("folder picker returned invalid payload".to_owned());
    };
    let files_arr = js_sys::Array::from(&files_val);
    let mut files = Vec::with_capacity(files_arr.length() as usize);
    for item in files_arr.iter() {
        let name = prop_string(&item, "name").unwrap_or_default();
        let too_large = prop_bool(&item, "too_large").unwrap_or(false);
        let declared_size_bytes = if too_large {
            prop_f64(&item, "size").map(|n| n.max(0.0) as u64)
        } else {
            None
        };
        let bytes = js_sys::Reflect::get(&item, &JsValue::from_str("bytes"))
            .ok()
            .and_then(|v| v.dyn_into::<js_sys::Uint8Array>().ok())
            .map(|arr| arr.to_vec())
            .unwrap_or_default();
        files.push(WebPickedFile {
            name,
            bytes,
            handle_id: None,
            declared_size_bytes,
        });
    }
    WebLibraryEvent::Imported { bundle_name, files }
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
            save_id,
            handle_id,
            fallback_name,
            text,
        } => {
            spawn_local(async move {
                let event =
                    run_save_handle(tab_id, save_id, handle_id, &fallback_name, &text).await;
                channel.push_event(event);
            });
        }
        WebFileAction::DownloadSave {
            tab_id,
            save_id,
            filename,
            text,
        } => {
            lunarschem_fs_download_text(&filename, &text);
            channel.push_event(WebFileEvent::Saved {
                tab_id,
                save_id,
                saved_name: filename,
                handle_id: None,
            });
        }
        WebFileAction::SaveAsDialog {
            tab_id,
            save_id,
            suggested_name,
            is_symbol,
            native_text,
            xschem_text,
        } => {
            spawn_local(async move {
                let event = run_save_as(
                    tab_id,
                    save_id,
                    &suggested_name,
                    is_symbol,
                    &native_text,
                    &xschem_text,
                )
                .await;
                channel.push_event(event);
            });
        }
        WebFileAction::ExportNetlist {
            format,
            suggested_name,
            content,
        } => {
            let filename = if suggested_name.trim().is_empty() {
                format!("design.{}", format.extension())
            } else {
                suggested_name
            };
            lunarschem_fs_download_text(&filename, &content);
            channel.push_event(WebFileEvent::ExportedNetlist {
                format,
                saved_name: filename,
            });
        }
        WebFileAction::OpenRawDialog { tab_id, append } => {
            spawn_local(async move {
                let event = run_open_raw_dialog(tab_id, append).await;
                channel.push_event(event);
            });
        }
        WebFileAction::OpenScriptDialog => {
            spawn_local(async move {
                let event = run_open_script_dialog().await;
                channel.push_event(event);
            });
        }
        WebFileAction::OpenHdlDialog => {
            spawn_local(async move {
                let event = run_open_hdl_dialog().await;
                channel.push_event(event);
            });
        }
        WebFileAction::OpenLayoutDialog => {
            spawn_local(async move {
                let event = run_open_layouts_dialog().await;
                channel.push_event(event);
            });
        }
        WebFileAction::OpenCellFileDialog { tab_id } => {
            spawn_local(async move {
                let event = run_open_cell_file_dialog(tab_id).await;
                channel.push_event(event);
            });
        }
        WebFileAction::OpenWaveformsDialog => {
            spawn_local(async move {
                let event = run_open_waveforms_dialog().await;
                channel.push_event(event);
            });
        }
        WebFileAction::OpenModelDialog => {
            spawn_local(async move {
                let event = run_open_model_dialog().await;
                channel.push_event(event);
            });
        }
        WebFileAction::OpenFolderFile { folder, rel_path } => {
            spawn_local(async move {
                let event = run_open_folder_file(&folder, rel_path).await;
                channel.push_event(event);
            });
        }
        WebFileAction::DownloadBytes {
            filename,
            mime,
            bytes,
        } => {
            lunarschem_fs_download_bytes(&filename, &mime, &bytes);
            channel.push_event(WebFileEvent::ExportedBytes {
                saved_name: filename,
            });
        }
    }
}

async fn run_open_raw_dialog(tab_id: u64, append: bool) -> WebFileEvent {
    let promise = lunarschem_fs_open_raw(MAX_WEB_FILE_BYTES as u32);
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => {
            return WebFileEvent::Error(format!("open waveform file failed: {}", js_err(&err)));
        }
    };
    if prop_bool(&val, "cancelled").unwrap_or(false) {
        return WebFileEvent::Cancelled;
    }
    let Ok(item) = js_sys::Reflect::get(&val, &JsValue::from_str("file")) else {
        return WebFileEvent::Error("open waveform file returned invalid payload".to_owned());
    };
    let name = prop_string(&item, "name").unwrap_or_else(|| "sim.raw".to_owned());
    if prop_bool(&item, "too_large").unwrap_or(false) {
        return WebFileEvent::Error(format!("file `{name}` exceeds 16 MiB limit"));
    }
    let bytes = js_sys::Reflect::get(&item, &JsValue::from_str("bytes"))
        .ok()
        .and_then(|v| v.dyn_into::<js_sys::Uint8Array>().ok())
        .map(|arr| arr.to_vec())
        .unwrap_or_default();
    WebFileEvent::RawImported {
        tab_id,
        file_name: name,
        bytes,
        append,
    }
}

async fn run_open_script_dialog() -> WebFileEvent {
    let promise = lunarschem_fs_open_script(MAX_WEB_SCRIPT_BYTES as u32);
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => return WebFileEvent::Error(format!("open script failed: {}", js_err(&err))),
    };
    if prop_bool(&val, "cancelled").unwrap_or(false) {
        return WebFileEvent::Cancelled;
    }
    let Ok(item) = js_sys::Reflect::get(&val, &JsValue::from_str("file")) else {
        return WebFileEvent::Error("open script returned invalid payload".to_owned());
    };
    let name = prop_string(&item, "name").unwrap_or_else(|| "script.lua".to_owned());
    let too_large = prop_bool(&item, "too_large").unwrap_or(false);
    let declared_size_bytes = if too_large {
        prop_f64(&item, "size").map(|n| n.max(0.0) as u64)
    } else {
        None
    };
    let bytes = js_sys::Reflect::get(&item, &JsValue::from_str("bytes"))
        .ok()
        .and_then(|v| v.dyn_into::<js_sys::Uint8Array>().ok())
        .map(|arr| arr.to_vec())
        .unwrap_or_default();
    WebFileEvent::ScriptOpened {
        file: WebPickedFile {
            name,
            bytes,
            handle_id: None,
            declared_size_bytes,
        },
    }
}

async fn run_open_hdl_dialog() -> WebFileEvent {
    let promise = lunarschem_fs_open_hdl(MAX_WEB_FILE_BYTES as u32);
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => return WebFileEvent::Error(format!("open source failed: {}", js_err(&err))),
    };
    if prop_bool(&val, "cancelled").unwrap_or(false) {
        return WebFileEvent::Cancelled;
    }
    let Ok(item) = js_sys::Reflect::get(&val, &JsValue::from_str("file")) else {
        return WebFileEvent::Error("open source returned invalid payload".to_owned());
    };
    let name = prop_string(&item, "name").unwrap_or_else(|| "source.v".to_owned());
    if prop_bool(&item, "too_large").unwrap_or(false) {
        return WebFileEvent::Error(format!("file `{name}` exceeds 16 MiB limit"));
    }
    let bytes = js_sys::Reflect::get(&item, &JsValue::from_str("bytes"))
        .ok()
        .and_then(|v| v.dyn_into::<js_sys::Uint8Array>().ok())
        .map(|arr| arr.to_vec())
        .unwrap_or_default();
    WebFileEvent::HdlOpened {
        file: WebPickedFile {
            name,
            bytes,
            handle_id: None,
            declared_size_bytes: None,
        },
    }
}

/// The files of a multi-file picker, or the event that says why there are none.
async fn picked_files(
    promise: js_sys::Promise,
    limit_bytes: usize,
) -> Result<Vec<WebPickedFile>, WebFileEvent> {
    let val = JsFuture::from(promise)
        .await
        .map_err(|err| WebFileEvent::Error(format!("open failed: {}", js_err(&err))))?;
    if prop_bool(&val, "cancelled").unwrap_or(false) {
        return Err(WebFileEvent::Cancelled);
    }
    let files = js_sys::Reflect::get(&val, &JsValue::from_str("files"))
        .map_err(|_| WebFileEvent::Error("open dialog returned invalid payload".to_owned()))?;
    let mut picked = Vec::new();
    for item in js_sys::Array::from(&files).iter() {
        let name = prop_string(&item, "name").unwrap_or_default();
        if prop_bool(&item, "too_large").unwrap_or(false) {
            return Err(WebFileEvent::Error(format!(
                "file `{name}` exceeds {} MiB limit",
                limit_bytes / (1024 * 1024)
            )));
        }
        let bytes = js_sys::Reflect::get(&item, &JsValue::from_str("bytes"))
            .ok()
            .and_then(|v| v.dyn_into::<js_sys::Uint8Array>().ok())
            .map(|arr| arr.to_vec())
            .unwrap_or_default();
        picked.push(WebPickedFile::from_bytes(name, bytes, None));
    }
    Ok(picked)
}

async fn run_open_layouts_dialog() -> WebFileEvent {
    let promise =
        lunarschem_fs_open_layouts(MAX_OPEN_BATCH_FILES as u32, MAX_WEB_LAYOUT_BYTES as u32);
    match picked_files(promise, MAX_WEB_LAYOUT_BYTES).await {
        Ok(files) => WebFileEvent::LayoutsOpened { files },
        Err(event) => event,
    }
}

async fn run_open_cell_file_dialog(tab_id: u64) -> WebFileEvent {
    let promise = lunarschem_fs_open_layouts(1, MAX_WEB_LAYOUT_BYTES as u32);
    match picked_files(promise, MAX_WEB_LAYOUT_BYTES).await {
        Ok(files) => files
            .into_iter()
            .next()
            .map_or(WebFileEvent::Cancelled, |file| {
                WebFileEvent::CellFileOpened { tab_id, file }
            }),
        Err(event) => event,
    }
}

async fn run_open_waveforms_dialog() -> WebFileEvent {
    let promise =
        lunarschem_fs_open_waveforms(MAX_OPEN_BATCH_FILES as u32, MAX_WEB_FILE_BYTES as u32);
    match picked_files(promise, MAX_WEB_FILE_BYTES).await {
        Ok(files) => WebFileEvent::WaveformsOpened { files },
        Err(event) => event,
    }
}

async fn run_open_model_dialog() -> WebFileEvent {
    let max = u32::try_from(lunarschem_ui_egui::MAX_MODEL_PICK_BYTES).unwrap_or(u32::MAX);
    let promise = lunarschem_fs_open_model(max);
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => {
            return WebFileEvent::Error(format!("open model file failed: {}", js_err(&err)));
        }
    };
    if prop_bool(&val, "cancelled").unwrap_or(false) {
        return WebFileEvent::Cancelled;
    }
    let Ok(item) = js_sys::Reflect::get(&val, &JsValue::from_str("file")) else {
        return WebFileEvent::Error("open model file returned invalid payload".to_owned());
    };
    let name = prop_string(&item, "name").unwrap_or_else(|| "model.lib".to_owned());
    if prop_bool(&item, "too_large").unwrap_or(false) {
        return WebFileEvent::Error(format!("file `{name}` exceeds 32 MiB limit"));
    }
    let bytes = js_sys::Reflect::get(&item, &JsValue::from_str("bytes"))
        .ok()
        .and_then(|v| v.dyn_into::<js_sys::Uint8Array>().ok())
        .map(|arr| arr.to_vec())
        .unwrap_or_default();
    WebFileEvent::ModelOpened {
        file: WebPickedFile {
            name,
            bytes,
            handle_id: None,
            declared_size_bytes: None,
        },
    }
}

async fn run_open_folder_file(folder: &str, rel_path: String) -> WebFileEvent {
    let limit = if WorkspaceFileKind::classify(&rel_path) == WorkspaceFileKind::Layout {
        MAX_WEB_LAYOUT_BYTES
    } else {
        MAX_WEB_FILE_BYTES
    };
    let source = FolderFile::new(folder, rel_path);
    match read_folder_file(&source, limit).await {
        Ok(file) => WebFileEvent::FolderFileOpened {
            beside: layout_companions(&source, &file).await,
            file,
        },
        Err(err) => WebFileEvent::Error(format!("cannot open {}: {err}", source.rel_path)),
    }
}

/// One file of an opened folder. One over `limit` has its size and no contents.
async fn read_folder_file(source: &FolderFile, limit: usize) -> Result<WebPickedFile, String> {
    let promise = lunarschem_fs_open_folder_file(&source.folder, &source.rel_path, limit as u32);
    let item = JsFuture::from(promise).await.map_err(|err| js_err(&err))?;
    let bytes = js_sys::Reflect::get(&item, &JsValue::from_str("bytes"))
        .ok()
        .and_then(|v| v.dyn_into::<js_sys::Uint8Array>().ok())
        .map(|arr| arr.to_vec())
        .unwrap_or_default();
    Ok(WebPickedFile {
        name: source.rel_path.clone(),
        bytes,
        handle_id: None,
        declared_size_bytes: prop_f64(&item, "size").map(|n| n.max(0.0) as u64),
    })
}

/// The files the Magic or DEF layout `file` needs, from all opened folders, up to
/// [`MAX_WEB_LAYOUT_BYTES`] together. What is left out is a warning on the layout.
async fn layout_companions(source: &FolderFile, file: &WebPickedFile) -> Vec<(String, Vec<u8>)> {
    let lower = source.name().to_ascii_lowercase();
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    if !(lower.ends_with(".def") || lower.ends_with(".mag")) {
        return out;
    }
    let all: Vec<FolderFile> = lunarschem_fs_folder_files()
        .iter()
        .filter_map(|pair| {
            let pair = js_sys::Array::from(&pair);
            Some(FolderFile::new(
                pair.get(0).as_string()?,
                pair.get(1).as_string()?,
            ))
        })
        .collect();
    let mut left = MAX_WEB_LAYOUT_BYTES;
    if lower.ends_with(".def") {
        for (name, lef) in lefs_for(source, &all) {
            if let Ok(read) = read_folder_file(&lef, left).await
                && !read.bytes.is_empty()
            {
                left = left.saturating_sub(read.bytes.len());
                out.push((name, read.bytes));
            }
        }
        return out;
    }
    let cells = MagicCells::new(source, &all);
    let placed = |bytes: &[u8]| placed_magic_cells(&String::from_utf8_lossy(bytes));
    let mut queue = VecDeque::from(placed(&file.bytes));
    let mut asked = HashSet::new();
    while let Some((cell, hint)) = queue.pop_front() {
        if !asked.insert(cell.clone()) {
            continue;
        }
        let Some(found) = cells.find(&cell, hint.as_deref()) else {
            continue;
        };
        if let Ok(read) = read_folder_file(found, left).await
            && !read.bytes.is_empty()
        {
            left = left.saturating_sub(read.bytes.len());
            queue.extend(placed(&read.bytes));
            out.push((format!("{cell}.mag"), read.bytes));
        }
    }
    out
}

async fn run_open_dialog() -> WebFileEvent {
    let promise = lunarschem_fs_open(MAX_OPEN_BATCH_FILES as u32, MAX_WEB_LAYOUT_BYTES as u32);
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
    save_id: u64,
    handle_id: u32,
    fallback_name: &str,
    text: &str,
) -> WebFileEvent {
    let promise = lunarschem_fs_save_handle(handle_id, fallback_name, text);
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => {
            return WebFileEvent::SaveFailed {
                tab_id,
                save_id,
                message: format!("save failed: {}", js_err(&err)),
            };
        }
    };
    let saved_name = prop_string(&val, "name").unwrap_or_else(|| fallback_name.to_owned());
    let returned_handle = prop_handle_id(&val);
    WebFileEvent::Saved {
        tab_id,
        save_id,
        saved_name,
        handle_id: returned_handle,
    }
}

async fn run_save_as(
    tab_id: u64,
    save_id: u64,
    suggested_name: &str,
    is_symbol: bool,
    native_text: &str,
    xschem_text: &str,
) -> WebFileEvent {
    let promise = lunarschem_fs_save_as(suggested_name, is_symbol, native_text, xschem_text);
    let val = match JsFuture::from(promise).await {
        Ok(v) => v,
        Err(err) => {
            return WebFileEvent::SaveFailed {
                tab_id,
                save_id,
                message: format!("save as failed: {}", js_err(&err)),
            };
        }
    };
    if prop_bool(&val, "cancelled").unwrap_or(false) {
        return WebFileEvent::SaveCancelled { tab_id, save_id };
    }
    let saved_name = prop_string(&val, "name").unwrap_or_else(|| suggested_name.to_owned());
    let handle_id = prop_handle_id(&val);
    WebFileEvent::Saved {
        tab_id,
        save_id,
        saved_name,
        handle_id,
    }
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
