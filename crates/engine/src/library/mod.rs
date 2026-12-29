// SPDX-License-Identifier: GPL-3.0-or-later
//! Layered component library catalog, built-in fundamentals, native PDK
//! discovery, and `lib.*` engine commands.

mod catalog;
mod commands;
pub mod fetch;
mod folder_symbols;
mod fundamentals;
#[cfg(not(target_arch = "wasm32"))]
mod native_pdk;
pub mod pdk_pack;
mod starter;
mod xschem_parts;

pub use catalog::{
    CatalogEntry, LibraryInfo, LibraryKind, LibraryProvider, PdkEnvironment, SessionResolver,
    is_builtin_path, score_catalog_entry, symbol_display_name,
};
pub(crate) use catalog::{NotingResolver, builtin_answers};
pub use fundamentals::{
    BuiltinFundamentals, FUNDAMENTALS_LIBRARY_NAME, builtin_fundamentals, builtin_lsym_text,
};
#[cfg(not(target_arch = "wasm32"))]
pub use native_pdk::NativeLibraryProvider;
#[cfg(not(target_arch = "wasm32"))]
pub use pdk_pack::downloaded_pdk_packs;
pub use pdk_pack::{
    PdkPackSpec, PdkPackStatus, UnpackedPdkPack, builtin_pdk_packs, find_pdk_pack,
    unpack_pdk_pack_zip,
};
pub use starter::{STARTER_LIBRARY_NAME, STARTER_PREFIX, starter_model_text, starter_symbol_id};
