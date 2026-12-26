// SPDX-License-Identifier: GPL-3.0-or-later
//! Independent simulator runs side by side: corners of a deck, testbenches of a workspace.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::Scope;

/// Most runs at once. One run with a full PDK library takes several hundred megabytes.
const MOST: usize = 8;

thread_local! {
    /// Whether this thread already counts as one of the runs under way.
    static COUNTED: Cell<bool> = const { Cell::new(false) };
}

/// Runs under way in this process.
static BUSY: Mutex<usize> = Mutex::new(0);

/// How many simulator runs this computer takes side by side.
pub fn runs_at_once() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (cores / 2).clamp(1, MOST)
}

/// Places among the runs under way, given back when dropped.
struct Places(usize);

impl Places {
    /// Up to `wanted` of the places that are free.
    fn take(wanted: usize) -> Self {
        let most = runs_at_once();
        let mut busy = BUSY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let taken = wanted.min(most.saturating_sub(*busy));
        *busy += taken;
        Self(taken)
    }
}

impl Drop for Places {
    fn drop(&mut self) {
        *BUSY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) -= self.0;
    }
}

/// `run` over every item, several at once, with the answers in the order of the items.
///
/// A call made from inside `run` shares the same places, so testbenches and their corners
/// together never exceed [`runs_at_once`]. A batch takes up places as they come free.
pub fn run_each<T: Sync, R: Send>(items: &[T], run: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let counted = COUNTED.get();
    let own = Places::take(usize::from(!counted));
    let batch = Batch {
        items,
        run,
        next: AtomicUsize::new(0),
        done: Mutex::new(Vec::with_capacity(items.len())),
    };
    std::thread::scope(|scope| work(scope, &batch));
    COUNTED.set(counted);
    drop(own);
    let mut done = batch
        .done
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    done.sort_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, answer)| answer).collect()
}

struct Batch<'a, T, R, F> {
    items: &'a [T],
    run: F,
    next: AtomicUsize,
    done: Mutex<Vec<(usize, R)>>,
}

/// Run items of `batch` until none is left, with another thread beside it for each free place.
fn work<'scope, T: Sync, R: Send, F: Fn(&T) -> R + Sync>(
    scope: &'scope Scope<'scope, '_>,
    batch: &'scope Batch<'_, T, R, F>,
) {
    COUNTED.set(true);
    loop {
        let index = batch.next.fetch_add(1, Ordering::Relaxed);
        let Some(item) = batch.items.get(index) else {
            break;
        };
        if index + 1 < batch.items.len() {
            let place = Places::take(1);
            if place.0 > 0 {
                scope.spawn(move || {
                    let _place = place;
                    work(scope, batch);
                });
            }
        }
        let answer = (batch.run)(item);
        batch
            .done
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((index, answer));
    }
}
