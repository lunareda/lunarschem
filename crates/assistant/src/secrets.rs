// SPDX-License-Identifier: GPL-3.0-or-later
//! Platform-abstracted secret storage ([`SecretStore`]) and redacted
//! [`SecretString`] wrapper.
//!
//! API keys live strictly in the host's [`SecretStore`] (OS keychain on desktop
//! in Phase 4, ephemeral memory in tests and `wasm32`) and are never printed in
//! `Debug` output or serialized into project files.

use std::collections::BTreeMap;
use std::fmt;

use crate::AssistantError;

/// A sensitive credential whose [`fmt::Debug`] implementation always redacts its value.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    /// Wrap a raw secret string.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Explicitly borrow the underlying secret text when attaching an HTTP auth header.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Return `true` if the secret is empty or whitespace-only.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([REDACTED])")
    }
}

/// Platform-agnostic trait for storing and retrieving assistant API keys.
///
/// Desktop runners implement this over the OS keychain (`apps/lunarschem-desktop`);
/// tests and `wasm32` use [`MemorySecretStore`].
pub trait SecretStore {
    fn get_secret(&self, slot: &str) -> Result<Option<SecretString>, AssistantError>;
    fn set_secret(&mut self, slot: &str, value: &SecretString) -> Result<(), AssistantError>;
    fn delete_secret(&mut self, slot: &str) -> Result<(), AssistantError>;

    fn has_secret(&self, slot: &str) -> Result<bool, AssistantError> {
        Ok(self.get_secret(slot)?.is_some_and(|s| !s.is_blank()))
    }
}

/// Deterministic, ephemeral in-memory [`SecretStore`] (`wasm32`-clean).
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    entries: BTreeMap<String, SecretString>,
}

impl MemorySecretStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every secret held, so a saved chat can be scrubbed of them.
    pub fn values(&self) -> impl Iterator<Item = &SecretString> {
        self.entries.values()
    }
}

impl SecretStore for MemorySecretStore {
    fn get_secret(&self, slot: &str) -> Result<Option<SecretString>, AssistantError> {
        Ok(self.entries.get(slot).cloned())
    }

    fn set_secret(&mut self, slot: &str, value: &SecretString) -> Result<(), AssistantError> {
        if slot.trim().is_empty() {
            return Err(AssistantError::SecretStore(
                "secret slot name must not be empty".into(),
            ));
        }
        self.entries.insert(slot.to_owned(), value.clone());
        Ok(())
    }

    fn delete_secret(&mut self, slot: &str) -> Result<(), AssistantError> {
        self.entries.remove(slot);
        Ok(())
    }
}
