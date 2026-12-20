// SPDX-License-Identifier: GPL-3.0-or-later
//! Zero-dependency, panic-free Base64 encoder/decoder (`wasm32`-clean).

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode raw bytes as standard Base64 with `=` padding.
#[must_use]
pub fn encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk.first().copied().unwrap_or(0);
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);

        let idx0 = usize::from(b0 >> 2);
        let idx1 = usize::from(((b0 & 0x03) << 4) | (b1 >> 4));
        let idx2 = usize::from(((b1 & 0x0F) << 2) | (b2 >> 6));
        let idx3 = usize::from(b2 & 0x3F);

        out.push(char::from(ALPHABET.get(idx0).copied().unwrap_or(b'A')));
        out.push(char::from(ALPHABET.get(idx1).copied().unwrap_or(b'A')));
        if chunk.len() > 1 {
            out.push(char::from(ALPHABET.get(idx2).copied().unwrap_or(b'A')));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(ALPHABET.get(idx3).copied().unwrap_or(b'A')));
        } else {
            out.push('=');
        }
    }
    out
}

const fn decode_sextet(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decode a standard Base64 string (ignoring ASCII whitespace).
pub fn decode(input: &str) -> Result<Vec<u8>, String> {
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if !bytes.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_owned());
    }

    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let total_chunks = bytes.len() / 4;
    for (chunk_idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let is_last = chunk_idx + 1 == total_chunks;
        let c0 = chunk.first().copied().unwrap_or(b'=');
        let c1 = chunk.get(1).copied().unwrap_or(b'=');
        let c2 = chunk.get(2).copied().unwrap_or(b'=');
        let c3 = chunk.get(3).copied().unwrap_or(b'=');

        let v0 = decode_sextet(c0).ok_or_else(|| "invalid base64 character".to_owned())?;
        let v1 = decode_sextet(c1).ok_or_else(|| "invalid base64 character".to_owned())?;
        out.push((v0 << 2) | (v1 >> 4));

        if c2 == b'=' {
            if !is_last || c3 != b'=' {
                return Err("misplaced base64 padding".to_owned());
            }
            continue;
        }
        let v2 = decode_sextet(c2).ok_or_else(|| "invalid base64 character".to_owned())?;
        out.push((v1 << 4) | (v2 >> 2));

        if c3 == b'=' {
            if !is_last {
                return Err("misplaced base64 padding".to_owned());
            }
            continue;
        }
        let v3 = decode_sextet(c3).ok_or_else(|| "invalid base64 character".to_owned())?;
        out.push((v2 << 6) | v3);
    }
    Ok(out)
}
