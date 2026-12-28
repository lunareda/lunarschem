// SPDX-License-Identifier: GPL-3.0-or-later
//! Catalog, verification, and safe unpacking for opt-in lazy-loaded PDK packs
//! (such as the SkyWater 130A Apache-2.0 analog core pack).

use lunarschem_sim::extmodel::archive::{ArchiveLimits, read_zip_filtered};
use lunarschem_sim::sha256_hex;
use serde::{Deserialize, Serialize};

/// Extensions retained when unpacking an opt-in PDK pack archive.
const PDK_PACK_EXTENSIONS: &[&str] = &[
    "sym", "lsym", "fsym", "spice", "lib", "inc", "mod", "cir", "txt", "md",
];
/// Extensionless files retained when unpacking an opt-in PDK pack archive.
const PDK_PACK_BASENAMES: &[&str] = &["xschemrc", "LICENSE", "NOTICE"];

const PDK_ARCHIVE_LIMITS: ArchiveLimits = ArchiveLimits {
    max_archive_bytes: 32 * 1024 * 1024,
    max_entries: 4_096,
    max_file_bytes: 8 * 1024 * 1024,
    max_total_bytes: 64 * 1024 * 1024,
    max_ratio: 100,
};

/// Metadata describing an optional downloadable PDK pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdkPackSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub pdk_name: &'static str,
    pub version: &'static str,
    pub license: &'static str,
    pub description: &'static str,
    pub approx_size_mb: u16,
    pub web_url: &'static str,
    pub desktop_url: &'static str,
    pub expected_sha256: Option<&'static str>,
}

/// Live host status of one opt-in PDK pack.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PdkPackStatus {
    #[default]
    NotInstalled,
    /// Bytes `received` so far, of `total`; 0 when the server does not say how many.
    Downloading {
        received: u64,
        total: u64,
    },
    Installed {
        symbol_count: usize,
        model_count: usize,
        source: String,
    },
    Error(String),
}

/// Verified and extracted PDK pack entries ready for Desktop disk storage or Web MEMFS/IndexedDB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnpackedPdkPack {
    pub files: Vec<(String, String)>,
    pub sha256: String,
    pub symbol_count: usize,
    pub model_count: usize,
}

const PDK_PACKS: &[PdkPackSpec] = &[PdkPackSpec {
    id: "sky130-core",
    name: "SkyWater 130A Analog Core Pack",
    pdk_name: "sky130A",
    version: "v1",
    license: "Apache-2.0",
    description: "Official sky130_fd_pr symbols, SPICE device models & xschemrc (excludes large standard-cell/SRAM digital sets).",
    approx_size_mb: 7,
    web_url: "./pdks/sky130-core-v1.zip",
    desktop_url: "https://github.com/lunareda/lunarschem/releases/latest/download/sky130-core-v1.zip",
    // Of the file `scripts/build-sky130-pack.py` writes; the same PDK files always give the same
    // one. A pack with other content needs a new file name (`-v2`): released apps ask for this one.
    expected_sha256: Some("138524208b7a386cc17bf16912d6b90ca25fdb813bf7c1ae484985903846d99c"),
}];

/// Return all optional lazy-loaded PDK packs recognized by LunarSchem.
#[must_use]
pub fn builtin_pdk_packs() -> &'static [PdkPackSpec] {
    PDK_PACKS
}

/// Look up an optional PDK pack by its stable identifier (for example `"sky130-core"`).
#[must_use]
pub fn find_pdk_pack(id: &str) -> Option<&'static PdkPackSpec> {
    PDK_PACKS.iter().find(|pack| pack.id == id)
}

/// The PDK packs that the desktop app downloaded to this computer, as folders for
/// [`NativeLibraryProvider::discover_for`]. They go last, so that a PDK installed by the user, or named by a
/// setting, is the one in use, as in the app.
///
/// [`NativeLibraryProvider::discover_for`]: crate::NativeLibraryProvider::discover_for
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn downloaded_pdk_packs() -> Vec<std::path::PathBuf> {
    let prefs = lunarschem_toolpaths::desktop_prefs_path();
    let Some(base) = prefs.as_deref().and_then(std::path::Path::parent) else {
        return Vec::new();
    };
    let packs = builtin_pdk_packs().iter();
    packs
        .map(|pack| (base.join("pdks").join(pack.id), pack.pdk_name))
        .filter(|(dir, pdk)| dir.join(pdk).is_dir())
        .map(|(dir, _)| dir)
        .collect()
}

/// Validate SHA-256 (when configured) and extract allowed symbol/model/rc files from a PDK zip.
pub fn unpack_pdk_pack_zip(
    bytes: &[u8],
    expected_sha256: Option<&str>,
) -> Result<UnpackedPdkPack, String> {
    let sha256 = sha256_hex(bytes);
    if let Some(expected) = expected_sha256
        && !sha256.eq_ignore_ascii_case(expected.trim())
    {
        return Err(format!(
            "PDK pack checksum mismatch (expected {expected}, got {sha256})"
        ));
    }
    let contents = read_zip_filtered(
        bytes,
        PDK_ARCHIVE_LIMITS,
        PDK_PACK_EXTENSIONS,
        PDK_PACK_BASENAMES,
    )
    .map_err(|e| format!("invalid PDK pack archive: {e}"))?;
    if contents.files.is_empty() {
        return Err("PDK pack archive contains no symbols or SPICE model files".to_owned());
    }
    let mut symbol_count = 0usize;
    let mut model_count = 0usize;
    let mut files = Vec::with_capacity(contents.files.len());
    for entry in contents.files {
        let lower = entry.path.to_ascii_lowercase();
        if [".sym", ".lsym", ".fsym"]
            .iter()
            .any(|e| lower.ends_with(e))
        {
            symbol_count = symbol_count.saturating_add(1);
        } else if lower.ends_with(".spice")
            || lower.ends_with(".lib")
            || lower.ends_with(".inc")
            || lower.ends_with(".mod")
            || lower.ends_with(".cir")
        {
            model_count = model_count.saturating_add(1);
        }
        files.push((entry.path, entry.text));
    }
    Ok(UnpackedPdkPack {
        files,
        sha256,
        symbol_count,
        model_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        let mut crc_table = [0u32; 256];
        for (i, slot) in crc_table.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *slot = c;
        }
        let crc32 = |data: &[u8]| {
            let mut c = 0xFFFF_FFFFu32;
            for &b in data {
                c = crc_table[usize::from((c ^ u32::from(b)) as u8)] ^ (c >> 8);
            }
            !c
        };

        for &(name, data) in entries {
            let offset = out.len() as u32;
            let crc = crc32(data);
            let len = data.len() as u32;
            let nlen = name.len() as u16;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&nlen.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);

            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&len.to_le_bytes());
            cd.extend_from_slice(&len.to_le_bytes());
            cd.extend_from_slice(&nlen.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&offset.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        let cd_size = cd.len() as u32;
        let count = entries.len() as u16;
        out.extend_from_slice(&cd);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn unpacks_valid_pack_verifies_sha256_and_rejects_zip_slip() -> Result<(), String> {
        let zip = stored_zip(&[
            (
                "sky130A/libs.tech/xschem/sky130_fd_pr/nfet_01v8.sym",
                b"v {xschem version=3.4.8 file_version=1.2}\n",
            ),
            (
                "sky130A/libs.tech/ngspice/sky130.lib.spice",
                b".lib tt\n.endl tt\n",
            ),
            (
                "sky130A/libs.tech/xschem/xschemrc",
                b"set XSCHEM_START_WINDOW {}\n",
            ),
            ("ignored/image.png", b"png"),
        ]);
        let actual = sha256_hex(&zip);
        let unpacked = unpack_pdk_pack_zip(&zip, Some(&actual))?;
        assert_eq!(unpacked.symbol_count, 1);
        assert_eq!(unpacked.model_count, 1);
        assert_eq!(unpacked.files.len(), 3);

        let bad_hash = unpack_pdk_pack_zip(&zip, Some("0000"));
        assert!(bad_hash.is_err());

        let escape_zip = stored_zip(&[("../evil.sym", b"bad")]);
        assert!(unpack_pdk_pack_zip(&escape_zip, None).is_err());
        Ok(())
    }
}
