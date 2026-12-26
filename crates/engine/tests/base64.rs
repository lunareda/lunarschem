// SPDX-License-Identifier: GPL-3.0-or-later
use lunarschem_engine::base64::*;
#[allow(unused_imports)]
use lunarschem_engine::*;

#[test]
fn encodes_and_decodes_rfc4648_vectors() -> Result<(), String> {
    let vectors: &[(&[u8], &str)] = &[
        (b"", ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
        (b"foob", "Zm9vYg=="),
        (b"fooba", "Zm9vYmE="),
        (b"foobar", "Zm9vYmFy"),
        (b"\x89PNG\r\n\x1a\n", "iVBORw0KGgo="),
    ];
    for &(raw, b64) in vectors {
        assert_eq!(encode(raw), b64);
        assert_eq!(decode(b64)?, raw);
    }
    assert!(decode("abc").is_err());
    assert!(decode("Zg==Zm8=").is_err());
    Ok(())
}
