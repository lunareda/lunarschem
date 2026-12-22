// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

/// A minimal zip writer for tests: (name, data, deflate?).
fn zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut dir = Vec::new();
    for (name, data, deflate) in entries {
        let body = if *deflate {
            miniz_oxide::deflate::compress_to_vec(data, 6)
        } else {
            data.to_vec()
        };
        let method: u16 = if *deflate { 8 } else { 0 };
        let (crc, csize, usize_) = (crc32(data), body.len() as u32, data.len() as u32);
        let offset = out.len() as u32;
        let header = |sig: u32, central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&sig.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(&method.to_le_bytes());
            h.extend_from_slice(&[0, 0, 0, 0]);
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&csize.to_le_bytes());
            h.extend_from_slice(&usize_.to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            if central {
                h.extend_from_slice(&[0; 10]);
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(name.as_bytes());
            h
        };
        out.extend(header(0x0403_4b50, false));
        out.extend(&body);
        dir.extend(header(0x0201_4b50, true));
    }
    let cd_offset = out.len() as u32;
    let cd_len = dir.len() as u32;
    out.extend(dir);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn takes_model_files_and_skips_the_rest() -> Result<(), ModelError> {
    let model = b".model D1 D(IS=1n)\n".repeat(20);
    let bytes = zip(&[
        ("parts/d1.lib", &model, true),
        ("parts/readme.pdf", b"%PDF", false),
        ("q.mod", b".model Q1 NPN(BF=100)\n", false),
    ]);
    let c = read_zip(&bytes, ArchiveLimits::default())?;
    let paths: Vec<&str> = c.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["parts/d1.lib", "q.mod"]);
    assert_eq!(c.files[0].text.len(), model.len());
    assert_eq!(c.skipped.len(), 1);

    let ours = write_zip(&[
        ("a/d1.lib".to_owned(), model.as_slice()),
        ("a/q.mod".to_owned(), b".model Q1 NPN(BF=100)\n"),
    ])?;
    let c = read_zip(&ours, ArchiveLimits::default())?;
    let paths: Vec<&str> = c.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["a/d1.lib", "a/q.mod"]);
    Ok(())
}

#[test]
fn refuses_escapes_nested_archives_and_bombs() {
    let escape = zip(&[("../evil.lib", b".model D D\n", false)]);
    assert!(
        matches!(read_zip(&escape, ArchiveLimits::default()), Err(ModelError::Archive(m)) if m.contains("outside"))
    );
    let nested = zip(&[("inner.zip", b"PK", false)]);
    assert!(read_zip(&nested, ArchiveLimits::default()).is_err());
    let zeros = vec![b'*'; 2 * 1024 * 1024];
    let bomb = zip(&[("big.lib", &zeros, true)]);
    assert!(read_zip(&bomb, ArchiveLimits::default()).is_err());
    let mut damaged = zip(&[("d.lib", b".model D D\n", false)]);
    if let Some(b) = damaged.get_mut(36) {
        *b ^= 0xFF;
    }
    assert!(read_zip(&damaged, ArchiveLimits::default()).is_err());
    assert!(read_zip(b"not a zip at all", ArchiveLimits::default()).is_err());
}
