// SPDX-License-Identifier: GPL-3.0-or-later
//! Work kept in browser storage between visits.

pub mod chats_web;
pub(crate) mod downloaded_models;
pub mod storage;
pub(crate) mod storage_schema;
#[cfg(target_arch = "wasm32")]
pub(crate) mod storage_wasm;
