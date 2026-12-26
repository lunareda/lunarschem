// SPDX-License-Identifier: GPL-3.0-or-later
//! Independent simulator runs side by side: corners of a deck, testbenches of a workspace.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Most runs at once. One run with a full PDK library takes several hundred megabytes.
const MOST: usize = 8;

thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// `run` over every item, several at once, with the answers in the order of the items.
///
/// A call made from inside `run` works through its items one by one, so nested batches do not
/// multiply.
pub fn run_each<T: Sync, R: Send>(items: &[T], run: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = (cores / 2).clamp(1, MOST).min(items.len());
    if workers <= 1 || INSIDE.get() {
        return items.iter().map(run).collect();
    }
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                INSIDE.set(true);
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else { break };
                    let answer = run(item);
                    done.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push((index, answer));
                }
            });
        }
    });
    let mut done = done
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    done.sort_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, answer)| answer).collect()
}
