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
/// Desktop runners implement this over the OS keychain (`apps/ferroschem-desktop`);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_string_redacts_debug_output_and_memory_store_round_trips()
    -> Result<(), AssistantError> {
        let secret = SecretString::new("sk-super-secret-token-12345");
        let debug_text = format!("{secret:?}");
        assert_eq!(debug_text, "SecretString([REDACTED])");
        assert!(!debug_text.contains("sk-super"));

        let mut store = MemorySecretStore::new();
        assert!(!store.has_secret("k1")?);
        store.set_secret("k1", &secret)?;
        assert!(store.has_secret("k1")?);
        assert_eq!(
            store.get_secret("k1")?.as_ref().map(SecretString::expose),
            Some("sk-super-secret-token-12345")
        );

        let store_debug = format!("{store:?}");
        assert!(!store_debug.contains("sk-super"));

        store.delete_secret("k1")?;
        assert!(!store.has_secret("k1")?);
        Ok(())
    }
}
