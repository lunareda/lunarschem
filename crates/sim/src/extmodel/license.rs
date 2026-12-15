// SPDX-License-Identifier: GPL-3.0-or-later
//! Telling whether a model file may ship with FerroSchem or a user's repository.
//!
//! Only files under an open license may be bundled, kept in a test suite, or
//! committed without a note. Vendor terms and unknown terms mean the file is
//! downloaded on demand and stays on the user's machine. The class is a reading
//! of the file's own header and any license the source declared; when in doubt it
//! is [`LicenseClass::Unknown`], which is treated like vendor terms.

use serde::{Deserialize, Serialize};

/// What a model file's terms allow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "class", content = "id")]
pub enum LicenseClass {
    /// An open license that allows sharing (the SPDX id when known).
    Open(String),
    /// The maker's own terms: use is fine, sharing is not.
    VendorTerms,
    /// No terms found.
    Unknown,
}

impl LicenseClass {
    /// True when the file may be shipped, kept in a public test suite or committed.
    #[must_use]
    pub fn redistributable(&self) -> bool {
        matches!(self, Self::Open(_))
    }
}

const OPEN_IDS: &[(&str, &str)] = &[
    ("gpl-3.0", "GPL-3.0-or-later"),
    ("gpl-2.0", "GPL-2.0-or-later"),
    ("gnu general public license", "GPL-3.0-or-later"),
    ("lgpl", "LGPL-2.1-or-later"),
    ("apache license", "Apache-2.0"),
    ("apache-2.0", "Apache-2.0"),
    ("mit license", "MIT"),
    ("bsd-3-clause", "BSD-3-Clause"),
    ("bsd-2-clause", "BSD-2-Clause"),
    ("cc0", "CC0-1.0"),
    ("cc-by-4.0", "CC-BY-4.0"),
    ("cc-by-sa", "CC-BY-SA-4.0"),
    ("public domain", "public-domain"),
    ("mpl-2.0", "MPL-2.0"),
];

const VENDOR_PHRASES: &[&str] = &[
    "all rights reserved",
    "may not be redistributed",
    "not be distributed",
    "proprietary",
    "confidential",
    "license agreement",
    "terms of use",
    "without the express written",
    "for use only",
    "no warranty is made",
    "provided \"as is\"",
];

/// Classify from the file's text (its header is read) and a declared license, such
/// as one recorded at download time. A declared open license wins only when the
/// file's own header does not state vendor terms.
#[must_use]
pub fn classify_license(text: &str, declared: Option<&str>) -> LicenseClass {
    let header: String = text
        .lines()
        .take(120)
        .collect::<Vec<_>>()
        .join("\n")
        .to_ascii_lowercase();
    if let Some(spdx) = header
        .lines()
        .find_map(|l| l.split("spdx-license-identifier:").nth(1))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return LicenseClass::Open(spdx.to_ascii_uppercase().replace("OR-LATER", "or-later"));
    }
    let vendor = VENDOR_PHRASES.iter().any(|p| header.contains(p));
    let open_in_header = OPEN_IDS
        .iter()
        .find(|(needle, _)| header.contains(needle))
        .map(|(_, id)| (*id).to_owned());
    if let Some(id) = open_in_header.filter(|_| !vendor) {
        return LicenseClass::Open(id);
    }
    if vendor {
        return LicenseClass::VendorTerms;
    }
    if let Some(d) = declared.map(str::to_ascii_lowercase) {
        if let Some((_, id)) = OPEN_IDS
            .iter()
            .find(|(needle, id)| d.contains(needle) || d == id.to_ascii_lowercase())
        {
            return LicenseClass::Open((*id).to_owned());
        }
        if d.contains("vendor") || d.contains("proprietary") {
            return LicenseClass::VendorTerms;
        }
    }
    if header.contains("copyright") || header.contains("(c)") {
        return LicenseClass::VendorTerms;
    }
    LicenseClass::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_vendor_and_unknown_terms() {
        assert_eq!(
            classify_license(
                "* SPDX-License-Identifier: GPL-3.0-or-later\n.model d D",
                None
            ),
            LicenseClass::Open("GPL-3.0-or-later".to_owned())
        );
        let vendor = "* Copyright 2019 Some Maker. All rights reserved.\n* This model may not be redistributed.\n.subckt a 1 2\n.ends";
        assert_eq!(
            classify_license(vendor, Some("MIT")),
            LicenseClass::VendorTerms
        );
        assert!(!classify_license(".model d D(Is=1e-14)", None).redistributable());
        assert_eq!(
            classify_license(".model d D", Some("CC0-1.0")),
            LicenseClass::Open("CC0-1.0".to_owned())
        );
    }
}
