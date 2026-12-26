// SPDX-License-Identifier: GPL-3.0-or-later
//! The minisign public keys release manifests may be signed with.
//!
//! The secret key is kept by the project owner and, for the release workflow,
//! in the repository secret `LUNARSCHEM_UPDATE_KEY` (ADR 0036). To change keys
//! without stranding installed copies, ship a release that trusts both the
//! old and the new key, sign later releases with the new one, and drop the
//! old key after a while.

/// Base64 minisign public keys (the second line of a `.pub` file). Key id
/// 01E8DB7E02C25CE0, made by the owner on 2026-12-20.
pub const TRUSTED: &[&str] = &["RWTgXMICftvoAdb2SZ5LAhgZOES20w2BwG4r0QblY+g4VsD0U/+Y7QOR"];
