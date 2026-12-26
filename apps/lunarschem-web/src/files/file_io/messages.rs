// SPDX-License-Identifier: GPL-3.0-or-later
//! What the browser file host asks of the page, and what comes back.

use std::sync::{Arc, Mutex};

use lunarschem_ui_egui::NetlistExportFormat;

use super::{MAX_PENDING_FILE_EVENTS, WebOpenSource, WebPickedFile};

/// Outgoing browser file I/O action dispatched by [`WebFileIoHost`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebFileAction {
    OpenDialog,
    SaveHandle {
        tab_id: u64,
        save_id: u64,
        handle_id: u32,
        fallback_name: String,
        text: String,
    },
    DownloadSave {
        tab_id: u64,
        save_id: u64,
        filename: String,
        text: String,
    },
    SaveAsDialog {
        tab_id: u64,
        save_id: u64,
        suggested_name: String,
        is_symbol: bool,
        native_text: String,
        xschem_text: String,
    },
    ExportNetlist {
        format: NetlistExportFormat,
        suggested_name: String,
        content: String,
    },
    OpenRawDialog {
        tab_id: u64,
        append: bool,
    },
    OpenScriptDialog,
    /// A Verilog or VHDL file for the Digital panel.
    OpenHdlDialog,
    /// GDSII layouts, each for a tab of its own.
    OpenLayoutDialog,
    /// A GDSII file for the Cell tool of layout tab `tab_id`.
    OpenCellFileDialog {
        tab_id: u64,
    },
    /// Waveform files, each for a tab of its own.
    OpenWaveformsDialog,
    /// A component model file (text or zip) to import.
    OpenModelDialog,
    /// A file of an opened folder that was only listed: `<folder name>/<path in it>`.
    OpenFolderFile {
        folder: String,
        rel_path: String,
    },
    DownloadBytes {
        filename: String,
        mime: String,
        bytes: Vec<u8>,
    },
}

/// Completed asynchronous browser file I/O event delivered back to `WebApp::update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebFileEvent {
    Opened {
        source: WebOpenSource,
        files: Vec<WebPickedFile>,
    },
    RawImported {
        tab_id: u64,
        file_name: String,
        bytes: Vec<u8>,
        append: bool,
    },
    ScriptOpened {
        file: WebPickedFile,
    },
    HdlOpened {
        file: WebPickedFile,
    },
    LayoutsOpened {
        files: Vec<WebPickedFile>,
    },
    CellFileOpened {
        tab_id: u64,
        file: WebPickedFile,
    },
    WaveformsOpened {
        files: Vec<WebPickedFile>,
    },
    ModelOpened {
        file: WebPickedFile,
    },
    /// A file of an opened folder, read when it was clicked, and the files a layout needs with it.
    FolderFileOpened {
        file: WebPickedFile,
        beside: Vec<(String, Vec<u8>)>,
    },
    /// `handle_id` is `None` when the file was downloaded, not written.
    Saved {
        tab_id: u64,
        save_id: u64,
        saved_name: String,
        handle_id: Option<u32>,
    },
    SaveCancelled {
        tab_id: u64,
        save_id: u64,
    },
    SaveFailed {
        tab_id: u64,
        save_id: u64,
        message: String,
    },
    ExportedNetlist {
        format: NetlistExportFormat,
        saved_name: String,
    },
    ExportedBytes {
        saved_name: String,
    },
    Cancelled,
    Error(String),
}

#[derive(Debug, Default)]
struct FileChannelInner {
    events: Vec<WebFileEvent>,
    egui_ctx: Option<egui::Context>,
}

/// Frame-safe event channel waking `egui::Context` when browser file promises settle.
#[derive(Debug, Clone, Default)]
pub struct WebFileChannel {
    inner: Arc<Mutex<FileChannelInner>>,
}

impl WebFileChannel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.egui_ctx = Some(ctx);
        }
    }

    pub fn push_event(&self, event: WebFileEvent) {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.events.len() >= MAX_PENDING_FILE_EVENTS {
                guard.events.remove(0);
            }
            guard.events.push(event);
            if let Some(ctx) = guard.egui_ctx.as_ref() {
                ctx.request_repaint();
            }
        }
    }

    #[must_use]
    pub fn drain_events(&self) -> Vec<WebFileEvent> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut guard.events)
    }
}
