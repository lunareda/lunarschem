// SPDX-License-Identifier: GPL-3.0-or-later
//! File dialogs answered on a later frame.
//!
//! The native dialogs ([`super::NativeFileDialogs`]) are asynchronous: on macOS a panel opens as
//! a sheet and reports back through a completion handler, so no nested event loop runs inside the
//! event handler (a modal panel there aborted the app, issue #22). The request loop is
//! synchronous, so [`DeferredDialogs`] bridges the two: the first time a request asks for a
//! dialog it starts the dialog on a worker thread that waits for the answer, returns "no answer
//! yet" and parks the request. When the user answers, the parked request is handled again and
//! this time gets the answer. The app keeps drawing while the dialog is open.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use lunarschem_ui_egui::{NetlistExportFormat, PlatformRequest};

use super::FileDialogProvider;

/// What a dialog returned: one path, several, or nothing when cancelled.
type Answer = Vec<PathBuf>;

/// A dialog that is open: the request waiting for it and where its answer arrives.
struct InFlight {
    request: Option<PlatformRequest>,
    answer: Receiver<Answer>,
}

/// Runs the dialogs of `P` on a worker thread and replays the asking request (module docs).
pub(crate) struct DeferredDialogs<P> {
    inner: Arc<P>,
    repaint: Option<Arc<dyn Fn() + Send + Sync>>,
    in_flight: RefCell<Option<InFlight>>,
    /// The answer for the request being replayed in this batch, if any.
    ready: RefCell<Option<Answer>>,
    /// Set when the current request started a dialog and must be parked.
    started: RefCell<bool>,
}

impl<P: FileDialogProvider + Send + Sync + 'static> DeferredDialogs<P> {
    /// `repaint` wakes the app when an answer arrives.
    pub(crate) fn new(inner: P, repaint: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        Self {
            inner: Arc::new(inner),
            repaint,
            in_flight: RefCell::new(None),
            ready: RefCell::new(None),
            started: RefCell::new(false),
        }
    }

    /// The provider whose dialogs run on the worker thread.
    pub(crate) fn inner(&self) -> &P {
        &self.inner
    }

    /// Wakes the app when a dialog answers.
    pub(crate) fn set_wake(&mut self, repaint: Arc<dyn Fn() + Send + Sync>) {
        self.repaint = Some(repaint);
    }

    /// Whether a dialog is on the screen; another one cannot open until it is answered.
    pub(crate) fn is_open(&self) -> bool {
        self.in_flight.borrow().is_some()
    }

    fn run(&self, pick: impl FnOnce(&P) -> Answer + Send + 'static) -> Answer {
        if let Some(answer) = self.ready.borrow_mut().take() {
            return answer;
        }
        if self.in_flight.borrow().is_some() {
            // One dialog at a time; a second request while one is open is dropped.
            return Vec::new();
        }
        let (tx, rx) = mpsc::channel();
        let inner = Arc::clone(&self.inner);
        let repaint = self.repaint.clone();
        let spawned = std::thread::Builder::new()
            .name("file-dialog".into())
            .spawn(move || {
                let _ = tx.send(pick(&inner));
                if let Some(repaint) = repaint {
                    repaint();
                }
            });
        if spawned.is_ok() {
            *self.in_flight.borrow_mut() = Some(InFlight {
                request: None,
                answer: rx,
            });
            *self.started.borrow_mut() = true;
        }
        Vec::new()
    }

    fn one(&self, pick: impl FnOnce(&P) -> Option<PathBuf> + Send + 'static) -> Option<PathBuf> {
        self.run(move |p| pick(p).into_iter().collect())
            .into_iter()
            .next()
    }
}

fn owned(dir: Option<&Path>) -> Option<PathBuf> {
    dir.map(Path::to_path_buf)
}

impl<P: FileDialogProvider + Send + Sync + 'static> FileDialogProvider for DeferredDialogs<P> {
    fn take_answered(&self) -> Option<PlatformRequest> {
        let mut in_flight = self.in_flight.borrow_mut();
        let answer = match in_flight.as_ref().map(|f| f.answer.try_recv()) {
            Some(Ok(answer)) => answer,
            Some(Err(TryRecvError::Disconnected)) => Vec::new(),
            Some(Err(TryRecvError::Empty)) | None => return None,
        };
        let request = in_flight.take().and_then(|f| f.request);
        if request.is_some() {
            *self.ready.borrow_mut() = Some(answer);
        }
        request
    }

    fn is_waiting(&self) -> bool {
        *self.started.borrow()
    }

    fn park_if_started(&self, request: &PlatformRequest) {
        if std::mem::take(&mut *self.started.borrow_mut())
            && let Some(flight) = self.in_flight.borrow_mut().as_mut()
        {
            flight.request = Some(request.clone());
        }
    }

    fn end_batch(&self) {
        self.ready.borrow_mut().take();
    }

    fn pick_open_file(&self) -> Option<PathBuf> {
        self.one(|p| p.pick_open_file())
    }
    fn pick_library_folder(&self) -> Option<PathBuf> {
        self.one(|p| p.pick_library_folder())
    }
    fn pick_save_file(&self, suggested_name: &str, is_symbol: bool) -> Option<PathBuf> {
        let name = suggested_name.to_owned();
        self.one(move |p| p.pick_save_file(&name, is_symbol))
    }
    fn pick_export_netlist(
        &self,
        format: NetlistExportFormat,
        suggested_name: &str,
    ) -> Option<PathBuf> {
        let name = suggested_name.to_owned();
        self.one(move |p| p.pick_export_netlist(format, &name))
    }
    fn pick_open_raw(&self) -> Option<PathBuf> {
        self.one(|p| p.pick_open_raw())
    }
    fn pick_save_raw(&self, suggested_name: &str) -> Option<PathBuf> {
        let name = suggested_name.to_owned();
        self.one(move |p| p.pick_save_raw(&name))
    }
    fn pick_save_plot(&self, suggested_name: &str, mime: &str) -> Option<PathBuf> {
        let (name, mime) = (suggested_name.to_owned(), mime.to_owned());
        self.one(move |p| p.pick_save_plot(&name, &mime))
    }
    fn pick_open_script_file(&self) -> Option<PathBuf> {
        self.one(|p| p.pick_open_script_file())
    }
    fn pick_open_python_script(&self) -> Option<PathBuf> {
        self.one(|p| p.pick_open_python_script())
    }
    fn pick_open_hdl_files(&self) -> Vec<PathBuf> {
        self.run(|p| p.pick_open_hdl_files())
    }
    fn pick_save_hdl(&self, suggested_name: &str) -> Option<PathBuf> {
        let name = suggested_name.to_owned();
        self.one(move |p| p.pick_save_hdl(&name))
    }
    fn pick_open_waveforms(&self) -> Vec<PathBuf> {
        self.run(|p| p.pick_open_waveforms())
    }
    fn pick_open_layouts(&self) -> Vec<PathBuf> {
        self.run(|p| p.pick_open_layouts())
    }
    fn pick_open_model_file(&self) -> Option<PathBuf> {
        self.one(|p| p.pick_open_model_file())
    }
    fn pick_workspace_folder(&self) -> Option<PathBuf> {
        self.one(|p| p.pick_workspace_folder())
    }
    fn pick_export_folder(&self, default_dir: Option<&Path>) -> Option<PathBuf> {
        let dir = default_dir.map(Path::to_path_buf);
        self.one(move |p| p.pick_export_folder(dir.as_deref()))
    }
    fn pick_tool_path(&self, tool: lunarschem_toolpaths::Tool) -> Option<PathBuf> {
        self.one(move |p| p.pick_tool_path(tool))
    }
    fn pick_save_markdown(&self, suggested_name: &str) -> Option<PathBuf> {
        let name = suggested_name.to_owned();
        self.one(move |p| p.pick_save_markdown(&name))
    }
    fn pick_open_file_in(&self, default_dir: Option<&Path>) -> Option<PathBuf> {
        let dir = owned(default_dir);
        self.one(move |p| p.pick_open_file_in(dir.as_deref()))
    }
    fn pick_save_file_in(
        &self,
        suggested_name: &str,
        is_symbol: bool,
        default_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        let (name, dir) = (suggested_name.to_owned(), owned(default_dir));
        self.one(move |p| p.pick_save_file_in(&name, is_symbol, dir.as_deref()))
    }
    fn pick_export_netlist_in(
        &self,
        format: NetlistExportFormat,
        suggested_name: &str,
        default_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        let (name, dir) = (suggested_name.to_owned(), owned(default_dir));
        self.one(move |p| p.pick_export_netlist_in(format, &name, dir.as_deref()))
    }
    fn pick_open_layouts_in(&self, default_dir: Option<&Path>) -> Vec<PathBuf> {
        let dir = owned(default_dir);
        self.run(move |p| p.pick_open_layouts_in(dir.as_deref()))
    }
    fn pick_cell_file_in(&self, default_dir: Option<&Path>) -> Option<PathBuf> {
        let dir = owned(default_dir);
        self.one(move |p| p.pick_cell_file_in(dir.as_deref()))
    }
    fn pick_save_layout_in(
        &self,
        suggested_name: &str,
        default_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        let (name, dir) = (suggested_name.to_owned(), owned(default_dir));
        self.one(move |p| p.pick_save_layout_in(&name, dir.as_deref()))
    }
    fn pick_open_hdl_files_in(&self, default_dir: Option<&Path>) -> Vec<PathBuf> {
        let dir = owned(default_dir);
        self.run(move |p| p.pick_open_hdl_files_in(dir.as_deref()))
    }
}
