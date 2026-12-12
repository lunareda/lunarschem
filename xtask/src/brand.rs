// SPDX-License-Identifier: GPL-3.0-or-later
//! Commercial EDA/CAD trademark & brand name check (`cargo xtask brand-check`).
//!
//! Scans tracked source, documentation, and planning files using a hashed denylist
//! so no closed-source/commercial EDA/CAD trademarks appear anywhere in FerroSchem.

use std::fs;
use std::path::Path;
use std::process::ExitCode;

const SCAN_DIRS: &[&str] = &["crates", "apps", "xtask", "plan", "docs"];
const SCAN_ROOT_FILES: &[&str] = &["README.md", "AGENTS.md", "ATTRIBUTION.md", "CLAUDE.md"];

const SKIP_DIR_NAMES: &[&str] = &[
    ".git",
    "target",
    "dist",
    "pkg",
    "reference",
    "memory_bank",
    "node_modules",
];

const BINARY_EXTENSIONS: &[&str] = &[
    "wasm", "png", "ico", "raw", "osdi", "jpg", "jpeg", "gif", "pdf", "zip", "gz", "tar",
];

/// 64-bit FNV-1a hashes of lowercase commercial/closed-source EDA/CAD product names.
const FORBIDDEN_BRAND_HASHES: &[u64] = &[
    0x6f29_b900_0e3a_2bda,
    0x1af5_5d8d_c7b9_9965,
    0xe4d1_7287_1a32_2a54,
    0xd9fc_4b15_1dfd_34bc,
    0xe045_62cd_da14_3bf7,
    0x0dd4_d4c8_1490_3dd9,
    0xa94e_1472_a4a8_8938,
    0x9839_5059_1c89_5983,
    0x6e9d_a608_6602_a633,
    0x7c15_4bb2_e0a6_7569,
    0x00b6_8308_1a22_0beb,
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct BrandHit {
    path: String,
    line: usize,
    matched: String,
}

/// Entry point for `cargo xtask brand-check`.
pub fn run_brand_check() -> ExitCode {
    let mut hits = Vec::new();
    let mut io_errors = Vec::new();

    for file in SCAN_ROOT_FILES {
        let path = Path::new(file);
        if path.is_file() {
            scan_file(path, &mut hits, &mut io_errors);
        }
    }

    for dir in SCAN_DIRS {
        let path = Path::new(dir);
        if path.is_dir() {
            scan_dir(path, &mut hits, &mut io_errors);
        }
    }

    for err in &io_errors {
        eprintln!("brand-check error: {err}");
    }
    for hit in &hits {
        eprintln!(
            "{}:{}: matched restricted commercial brand term `{}`",
            hit.path, hit.line, hit.matched
        );
    }

    if !io_errors.is_empty() || !hits.is_empty() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn scan_dir(dir: &Path, hits: &mut Vec<BrandHit>, io_errors: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        io_errors.push(format!("cannot read directory {}", dir.display()));
        return;
    };

    let mut paths: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();

    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if !SKIP_DIR_NAMES.contains(&name) {
                scan_dir(&path, hits, io_errors);
            }
        } else if path.is_file() {
            scan_file(&path, hits, io_errors);
        }
    }
}

fn scan_file(path: &Path, hits: &mut Vec<BrandHit>, io_errors: &mut Vec<String>) {
    let normalized = path.to_string_lossy().replace('\\', "/");

    if let Some(ext) = path.extension().and_then(|e| e.to_str())
        && BINARY_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
    {
        return;
    }

    let Ok(bytes) = fs::read(path) else {
        io_errors.push(format!("cannot read file {}", path.display()));
        return;
    };

    let Ok(text) = std::str::from_utf8(&bytes) else {
        return;
    };

    for (idx, line) in text.lines().enumerate() {
        if let Some(matched) = find_forbidden_word_in_line(line, FORBIDDEN_BRAND_HASHES) {
            hits.push(BrandHit {
                path: normalized.clone(),
                line: idx + 1,
                matched: matched.to_owned(),
            });
        }
    }
}

/// Compute the 64-bit FNV-1a hash of an ASCII-lowercased word.
#[must_use]
fn fnv1a_64_ascii_lower(word: &str) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

    let mut hash = FNV_OFFSET_BASIS;
    for byte in word.bytes() {
        hash ^= u64::from(byte.to_ascii_lowercase());
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Return the first word in `line` (bounded by non-ASCII-alphanumeric chars) whose
/// ASCII-lowercased 64-bit FNV-1a hash is present in `hashes`.
fn find_forbidden_word_in_line<'a>(line: &'a str, hashes: &[u64]) -> Option<&'a str> {
    line.split(|ch: char| !ch.is_ascii_alphanumeric())
        .find(|&word| !word.is_empty() && hashes.contains(&fnv1a_64_ascii_lower(word)))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{FORBIDDEN_BRAND_HASHES, find_forbidden_word_in_line, fnv1a_64_ascii_lower};

    #[test]
    fn catches_case_insensitive_whole_word_hashes_without_substring_false_positives() {
        let synthetic = [fnv1a_64_ascii_lower("examplevendor")];

        assert_eq!(
            find_forbidden_word_in_line("Uses ExampleVendor-style blocks", &synthetic),
            Some("ExampleVendor")
        );
        assert_eq!(
            find_forbidden_word_in_line("(KiCad, EXAMPLEVENDOR, EDIF)", &synthetic),
            Some("EXAMPLEVENDOR")
        );
        assert_eq!(
            find_forbidden_word_in_line("Allows myexamplevendorx substring", &synthetic),
            None
        );
    }

    #[test]
    fn allows_clean_open_source_and_engineering_terms() {
        assert_eq!(
            find_forbidden_word_in_line(
                "ngspice, xschem, Magic, KLayout, Netgen, OpenVAF, OSDI",
                FORBIDDEN_BRAND_HASHES,
            ),
            None
        );
        assert_eq!(
            find_forbidden_word_in_line(
                "SPICE B-source and XSPICE code models in KiCad/EDIF",
                FORBIDDEN_BRAND_HASHES,
            ),
            None
        );
    }

    #[test]
    fn forbidden_brand_hashes_are_unique_and_nonzero() {
        let mut unique = BTreeSet::new();
        for &hash in FORBIDDEN_BRAND_HASHES {
            assert_ne!(hash, 0);
            assert!(unique.insert(hash), "duplicate brand hash {hash:#018x}");
        }
    }
}
