// SPDX-License-Identifier: GPL-3.0-or-later
//! Reusable UI patterns (ADR 0011).
//!
//! Components receive inputs, draw, and return events. They never call
//! `Session::execute` and never name a feature module.

pub mod button;
pub mod dialog;
pub(crate) mod menu;
pub mod overlay;
pub mod panel;
pub mod toast;
