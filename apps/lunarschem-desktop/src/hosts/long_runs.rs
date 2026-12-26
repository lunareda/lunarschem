// SPDX-License-Identifier: GPL-3.0-or-later
//! Commands of the control channel and of the built-in assistant that start a program, such as a
//! simulation, on threads of their own. The window goes on drawing, and other clients are answered.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use lunarschem_engine::{LongDone, LongRun};

use super::stops::CLOSE_WAIT;

struct Running {
    id: u64,
    thread: JoinHandle<()>,
    stop: Arc<AtomicBool>,
}

/// The runs under way, by their ids. `T` says who asked for one. When the app closes, their programs are
/// stopped.
pub(crate) struct LongRuns<T> {
    tx: mpsc::Sender<(u64, T, LongDone)>,
    rx: mpsc::Receiver<(u64, T, LongDone)>,
    running: Vec<Running>,
}

impl<T> Default for LongRuns<T> {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            running: Vec::new(),
        }
    }
}

impl<T: Send + 'static> LongRuns<T> {
    /// Run `run`, and call `wake` when [`Self::finished`] has its results.
    pub(crate) fn start(
        &mut self,
        id: u64,
        asked: T,
        run: LongRun,
        wake: impl FnOnce() + Send + 'static,
    ) {
        let tx = self.tx.clone();
        let stop = run.stop_flag();
        let thread = thread::spawn(move || {
            let _ = tx.send((id, asked, run.run()));
            wake();
        });
        self.running.retain(|run| !run.thread.is_finished());
        self.running.push(Running { id, thread, stop });
    }
}

impl<T> LongRuns<T> {
    /// A run that came to its end, and who asked for it.
    pub(crate) fn finished(&self) -> Option<(u64, T, LongDone)> {
        self.rx.try_recv().ok()
    }

    /// End the programs of run `id`. False when there is no such run.
    pub(crate) fn stop(&self, id: u64) -> bool {
        let run = self.running.iter().find(|run| run.id == id);
        if let Some(run) = run {
            run.stop.store(true, Ordering::SeqCst);
        }
        run.is_some()
    }

    /// End the programs of all runs.
    pub(crate) fn stop_all(&self) {
        for run in &self.running {
            run.stop.store(true, Ordering::SeqCst);
        }
    }
}

impl<T> Drop for LongRuns<T> {
    fn drop(&mut self) {
        self.stop_all();
        let deadline = Instant::now() + CLOSE_WAIT;
        while self.running.iter().any(|run| !run.thread.is_finished()) && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(5));
        }
    }
}
