// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading a zipped model bundle under strict limits.
//!
//! Vendors often ship a model as a zip holding the `.lib` file next to a datasheet
//! or symbols for other tools. [`read_zip`] takes only the model text files out and
//! refuses anything that could harm the user's disk or memory: entries whose path
//! escapes the folder, nested archives, encrypted entries, oversized or highly
//! compressed entries (zip bombs), and too many files. Only stored and deflated
//! entries are read; the archive is never written to disk by this code.

use serde::{Deserialize, Serialize};

use super::{MAX_MODEL_FILE_BYTES, ModelError};

/// Limits for [`read_zip`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveLimits {
    pub max_archive_bytes: usize,
    pub max_entries: usize,
    pub max_total_bytes: usize,
    pub max_file_bytes: usize,
    /// Largest uncompressed-to-compressed size ratio accepted for one entry.
    pub max_ratio: usize,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 16 * 1024 * 1024,
            max_entries: 200,
            max_total_bytes: 16 * 1024 * 1024,
            max_file_bytes: MAX_MODEL_FILE_BYTES,
            max_ratio: 100,
        }
    }
}

/// One model file taken out of an archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveEntry {
    /// Path inside the archive, with `/` separators.
    pub path: String,
    pub text: String,
}

/// What [`read_zip`] took out and what it left.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveContents {
    pub files: Vec<ArchiveEntry>,
    /// Entries left in the archive, with the reason (not a model file, and so on).
    pub skipped: Vec<(String, String)>,
}

/// Extensions of files taken out as model text.
pub const MODEL_EXTENSIONS: &[&str] = &[
    "lib", "mod", "model", "models", "sub", "subckt", "cir", "ckt", "sp", "spi", "spice", "inc",
    "txt", "net", "mdl", "phy",
];

/// Extensions of archives, which are never opened inside an archive.
const ARCHIVE_EXTENSIONS: &[&str] = &[
    "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "zst", "jar",
];

fn read_u16(b: &[u8], at: usize) -> Option<usize> {
    let s = b.get(at..at + 2)?;
    Some(usize::from(u16::from_le_bytes([*s.first()?, *s.get(1)?])))
}

fn read_u32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_le_bytes([
        *s.first()?,
        *s.get(1)?,
        *s.get(2)?,
        *s.get(3)?,
    ]))
}

fn bad(msg: &str) -> ModelError {
    ModelError::Archive(msg.to_owned())
}

/// Take the model text files out of a zip archive.
///
/// # Errors
/// [`ModelError::Archive`] for a malformed archive or any limit or rule broken by
/// the archive as a whole; single entries that are not model files are skipped.
pub fn read_zip(bytes: &[u8], limits: ArchiveLimits) -> Result<ArchiveContents, ModelError> {
    read_zip_filtered(bytes, limits, MODEL_EXTENSIONS, &[])
}

/// Take bounded text files matching `allowed_exts` (lowercased without dot) or
/// exact `allowed_basenames` out of a zip archive, preserving all zip-slip,
/// nested-archive, zip64, encryption, CRC-32, ratio, and size caps.
///
/// # Errors
/// [`ModelError::Archive`] or [`ModelError::TooLarge`] when the archive fails
/// structural, security, checksum, or quota validation.
pub fn read_zip_filtered(
    bytes: &[u8],
    limits: ArchiveLimits,
    allowed_exts: &[&str],
    allowed_basenames: &[&str],
) -> Result<ArchiveContents, ModelError> {
    if bytes.len() > limits.max_archive_bytes {
        return Err(ModelError::TooLarge {
            what: "archive",
            limit: limits.max_archive_bytes,
        });
    }
    let eocd = find_eocd(bytes).ok_or_else(|| bad("not a zip archive (no end record)"))?;
    let count = read_u16(bytes, eocd + 10).ok_or_else(|| bad("truncated end record"))?;
    let cd_offset = read_u32(bytes, eocd + 16).ok_or_else(|| bad("truncated end record"))?;
    if count == 0xFFFF || cd_offset == u32::MAX {
        return Err(bad("large-archive (zip64) format is not supported"));
    }
    if count > limits.max_entries {
        return Err(ModelError::TooLarge {
            what: "number of files in the archive",
            limit: limits.max_entries,
        });
    }
    let mut pos = usize::try_from(cd_offset).map_err(|_| bad("bad directory offset"))?;
    let mut out = ArchiveContents::default();
    let mut total = 0usize;
    for _ in 0..count {
        if read_u32(bytes, pos) != Some(0x0201_4b50) {
            return Err(bad("damaged central directory"));
        }
        let flags = read_u16(bytes, pos + 8).ok_or_else(|| bad("truncated entry"))?;
        let method = read_u16(bytes, pos + 10).ok_or_else(|| bad("truncated entry"))?;
        let crc = read_u32(bytes, pos + 16).ok_or_else(|| bad("truncated entry"))?;
        let csize = read_u32(bytes, pos + 20).ok_or_else(|| bad("truncated entry"))?;
        let usize_ = read_u32(bytes, pos + 24).ok_or_else(|| bad("truncated entry"))?;
        let name_len = read_u16(bytes, pos + 28).ok_or_else(|| bad("truncated entry"))?;
        let extra_len = read_u16(bytes, pos + 30).ok_or_else(|| bad("truncated entry"))?;
        let comment_len = read_u16(bytes, pos + 32).ok_or_else(|| bad("truncated entry"))?;
        let local = read_u32(bytes, pos + 42).ok_or_else(|| bad("truncated entry"))?;
        let name_bytes = bytes
            .get(pos + 46..pos + 46 + name_len)
            .ok_or_else(|| bad("truncated name"))?;
        let name = String::from_utf8_lossy(name_bytes).replace('\\', "/");
        pos += 46 + name_len + extra_len + comment_len;

        if name.ends_with('/') {
            continue;
        }
        check_path(&name)?;
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let basename = name.rsplit('/').next().unwrap_or(&name);
        if ARCHIVE_EXTENSIONS.contains(&ext.as_str()) {
            return Err(bad(&format!(
                "`{name}` is an archive inside the archive; nested archives are refused"
            )));
        }
        let matches_ext = name.contains('.') && allowed_exts.iter().any(|e| *e == ext);
        let matches_base = allowed_basenames.contains(&basename);
        if !matches_ext && !matches_base {
            out.skipped.push((name, "not a model file".to_owned()));
            continue;
        }
        if flags & 1 != 0 {
            return Err(bad(&format!("`{name}` is encrypted")));
        }
        if csize == u32::MAX || usize_ == u32::MAX {
            return Err(bad("large-archive (zip64) entries are not supported"));
        }
        let (csize, usize_) = (csize as usize, usize_ as usize);
        if usize_ > limits.max_file_bytes {
            return Err(ModelError::TooLarge {
                what: "file in the archive",
                limit: limits.max_file_bytes,
            });
        }
        if usize_ > csize.max(1).saturating_mul(limits.max_ratio) {
            return Err(bad(&format!(
                "`{name}` expands more than {}x; refused as a possible zip bomb",
                limits.max_ratio
            )));
        }
        total = total.saturating_add(usize_);
        if total > limits.max_total_bytes {
            return Err(ModelError::TooLarge {
                what: "total size of model files in the archive",
                limit: limits.max_total_bytes,
            });
        }
        let data = entry_data(bytes, local as usize, csize)?;
        let raw = match method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, usize_)
                .map_err(|_| bad(&format!("`{name}` could not be decompressed")))?,
            _ => {
                return Err(bad(&format!(
                    "`{name}` uses a compression method that is not supported"
                )));
            }
        };
        if raw.len() != usize_ || crc32(&raw) != crc {
            return Err(bad(&format!(
                "`{name}` is damaged (size or checksum mismatch)"
            )));
        }
        match String::from_utf8(raw) {
            Ok(text) => out.files.push(ArchiveEntry { path: name, text }),
            Err(e) => {
                // Older files are often Latin-1; keep them readable.
                let text: String = e.into_bytes().iter().map(|b| char::from(*b)).collect();
                out.files.push(ArchiveEntry { path: name, text });
            }
        }
    }
    Ok(out)
}

/// Refuse paths that could land outside the folder the bundle is unpacked into.
fn check_path(name: &str) -> Result<(), ModelError> {
    let escapes = name.starts_with('/')
        || name.split('/').any(|seg| seg == ".." || seg == "~")
        || name.get(1..2) == Some(":")
        || name.contains('\0');
    if escapes {
        return Err(bad(&format!(
            "`{name}` would be written outside the model folder"
        )));
    }
    Ok(())
}

fn entry_data(bytes: &[u8], local: usize, csize: usize) -> Result<&[u8], ModelError> {
    if read_u32(bytes, local) != Some(0x0403_4b50) {
        return Err(bad("damaged local header"));
    }
    let name_len = read_u16(bytes, local + 26).ok_or_else(|| bad("truncated local header"))?;
    let extra_len = read_u16(bytes, local + 28).ok_or_else(|| bad("truncated local header"))?;
    let start = local + 30 + name_len + extra_len;
    bytes
        .get(start..start.saturating_add(csize))
        .ok_or_else(|| bad("truncated entry data"))
}

fn find_eocd(bytes: &[u8]) -> Option<usize> {
    let min_start = bytes.len().saturating_sub(22 + 0xFFFF);
    (min_start..=bytes.len().checked_sub(22)?)
        .rev()
        .find(|&i| read_u32(bytes, i) == Some(0x0605_4b50))
}

/// A zip of `files` (path in the archive, contents), stored without compression, that
/// [`read_zip`] and every unzip tool can read.
///
/// # Errors
/// Returns [`ModelError`] when the files do not fit the plain zip format (65535 files, 4 GiB).
pub fn write_zip(files: &[(String, &[u8])]) -> Result<Vec<u8>, ModelError> {
    // 1 January 1980, the first day a zip can hold: the same files make the same archive.
    const DOS_DATE: u16 = 0x21;
    const UTF8_NAMES: u16 = 0x0800;
    let fits = |n: usize| u32::try_from(n).map_err(|_| bad("too large for a zip"));
    let fits_16 = |n: usize| u16::try_from(n).map_err(|_| bad("too large for a zip"));
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (name, data) in files {
        let offset = fits(out.len())?;
        let mut entry = Vec::new();
        for field in [20, UTF8_NAMES, 0, 0, DOS_DATE] {
            entry.extend_from_slice(&u16::to_le_bytes(field));
        }
        for field in [crc32(data), fits(data.len())?, fits(data.len())?] {
            entry.extend_from_slice(&field.to_le_bytes());
        }
        for field in [fits_16(name.len())?, 0] {
            entry.extend_from_slice(&field.to_le_bytes());
        }
        out.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        out.extend_from_slice(&entry);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        directory.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        directory.extend_from_slice(&20_u16.to_le_bytes());
        directory.extend_from_slice(&entry);
        // Comment length, disk, internal and external attributes.
        directory.extend_from_slice(&[0; 10]);
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
    }
    let start = fits(out.len())?;
    let count = fits_16(files.len())?;
    out.extend_from_slice(&directory);
    out.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&fits(directory.len())?.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    Ok(out)
}

/// CRC-32 (IEEE) of `data`.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
#[path = "archive_tests.rs"]
mod tests;
