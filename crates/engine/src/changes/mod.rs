// SPDX-License-Identifier: GPL-3.0-or-later
//! Keeping track of changes: undo history, staged proposals for review, and document diffs.

pub(crate) mod assistant;
pub mod diff;
pub(crate) mod history;
pub mod review;
