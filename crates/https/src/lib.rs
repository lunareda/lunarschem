// SPDX-License-Identifier: GPL-3.0-or-later
//! Which certificates the app's own requests trust.
//!
//! A company or school network that inspects traffic answers with certificates of its own. The
//! system trusts those, because whoever looks after the computer put them there, so the browser
//! works and an app that knows only the web's public certificates does not. So both count here.
//! Certificates are still checked on every request, and what is downloaded is still held against
//! its signature or checksum.

use std::sync::{Arc, OnceLock};

use ureq::tls::{Certificate, RootCerts, TlsConfig};

/// The settings for [`ureq::config::ConfigBuilder::tls_config`]. The system's certificates are read
/// once, at the first call, which can take a moment: call it on a worker thread.
#[must_use]
pub fn tls_config() -> TlsConfig {
    static TRUSTED: OnceLock<Arc<Vec<Certificate<'static>>>> = OnceLock::new();
    let trusted = TRUSTED.get_or_init(|| Arc::new(trusted()));
    TlsConfig::builder()
        .root_certs(RootCerts::Specific(Arc::clone(trusted)))
        .build()
}

/// The public certificates and the system's. One that the system can't read is left out: the others
/// still count.
fn trusted() -> Vec<Certificate<'static>> {
    let public = webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter();
    let system = rustls_native_certs::load_native_certs().certs;
    public
        .map(|der| Certificate::from_der(der).to_owned())
        .chain(
            system
                .iter()
                .map(|der| Certificate::from_der(der).to_owned()),
        )
        .collect()
}

#[cfg(test)]
mod tests;
