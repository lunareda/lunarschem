// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `ferroschem_assistant::secrets` through the public API.

use ferroschem_assistant::AssistantError;
use ferroschem_assistant::secrets::{MemorySecretStore, SecretStore, SecretString};

#[test]
fn secret_string_redacts_debug_output_and_memory_store_round_trips() -> Result<(), AssistantError> {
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
