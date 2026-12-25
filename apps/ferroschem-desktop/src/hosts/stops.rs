// SPDX-License-Identifier: GPL-3.0-or-later
//! The stop flags of runs under way on worker threads.
//!
//! A run ends its program when its flag is set. When the app closes, every run is stopped, so that
//! no simulator or layout tool goes on without it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Longest the app waits for its programs to end when it closes.
pub(super) const CLOSE_WAIT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(crate) struct Stops(Mutex<BTreeMap<u64, Arc<AtomicBool>>>);

impl Stops {
    /// The flag of `run_id`, for its worker to hold until its program has ended.
    pub(crate) fn start(&self, run_id: u64) -> Arc<AtomicBool> {
        self.0.lock().map_or_else(
            |_| Arc::default(),
            |mut runs| Arc::clone(runs.entry(run_id).or_default()),
        )
    }

    /// Stop `run_id`, also when its worker has not started yet.
    pub(crate) fn stop(&self, run_id: u64) {
        self.start(run_id).store(true, Ordering::SeqCst);
    }

    /// Forget `run_id`, whose answer arrived. True when it was stopped, so the answer is dropped.
    pub(crate) fn finish(&self, run_id: u64) -> bool {
        self.0
            .lock()
            .ok()
            .and_then(|mut runs| runs.remove(&run_id))
            .is_some_and(|stop| stop.load(Ordering::SeqCst))
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.lock().is_ok_and(|runs| runs.is_empty())
    }
}

impl Drop for Stops {
    fn drop(&mut self) {
        let Ok(runs) = self.0.get_mut() else { return };
        for stop in runs.values() {
            stop.store(true, Ordering::SeqCst);
        }
        let deadline = Instant::now() + CLOSE_WAIT;
        while runs.values().any(|stop| Arc::strong_count(stop) > 1) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
    }
}
