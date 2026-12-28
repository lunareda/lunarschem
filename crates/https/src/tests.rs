// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn the_public_certificates_and_those_of_the_system_both_count() {
    let trusted = trusted();
    let has = |der: &[u8]| trusted.iter().any(|cert| cert.der() == der);
    assert!(
        webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .all(|der| has(der))
    );
    let system = rustls_native_certs::load_native_certs().certs;
    assert!(system.iter().all(|der| has(der)));
}

/// Trusting more must not have switched the checks off.
#[test]
fn certificates_are_still_checked() {
    let config = tls_config();
    assert!(!config.disable_verification());
    assert!(matches!(config.root_certs(), RootCerts::Specific(certs) if !certs.is_empty()));
}
