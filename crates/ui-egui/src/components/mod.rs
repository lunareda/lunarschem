// SPDX-License-Identifier: GPL-3.0-or-later
//! Reusable UI patterns (ADR 0011).
//!
//! Components receive inputs, draw, and return events. They never call
//! `Session::execute` and never name a feature module.

pub mod button;
pub mod card_header;
pub mod code_view;
pub mod dialog;
pub mod docs_link;
pub mod form;
pub(crate) mod menu;
pub mod overlay;
pub mod page;
pub mod panel;
pub mod prop_rows;
pub mod search_box;
pub mod section;
pub mod segmented;
pub mod select;
pub mod select_list;
pub mod sheet;
pub mod status;
pub mod text_access;
pub mod toast;
