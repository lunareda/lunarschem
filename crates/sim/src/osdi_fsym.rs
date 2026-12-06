// SPDX-License-Identifier: GPL-3.0-or-later
//! Zero-dependency SHA-256 cache keying and native `.fsym` symbol generation for
//! compiled OSDI Verilog-A modules (`wasm32`-clean).

use std::fmt::Write as _;

use crate::veriloga::{VerilogAModule, VerilogAPortDir};

/// Compute lowercase hexadecimal SHA-256 digest of `data` without external dependencies.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (data.len() as u64).saturating_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (idx, word_bytes) in chunk.chunks_exact(4).enumerate() {
            let b0 = u32::from(word_bytes.first().copied().unwrap_or(0));
            let b1 = u32::from(word_bytes.get(1).copied().unwrap_or(0));
            let b2 = u32::from(word_bytes.get(2).copied().unwrap_or(0));
            let b3 = u32::from(word_bytes.get(3).copied().unwrap_or(0));
            if let Some(slot) = w.get_mut(idx) {
                *slot = (b0 << 24) | (b1 << 16) | (b2 << 8) | b3;
            }
        }
        for i in 16..64 {
            let w15 = w.get(i - 15).copied().unwrap_or(0);
            let w2 = w.get(i - 2).copied().unwrap_or(0);
            let w16 = w.get(i - 16).copied().unwrap_or(0);
            let w7 = w.get(i - 7).copied().unwrap_or(0);
            let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
            let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
            if let Some(slot) = w.get_mut(i) {
                *slot = w16.wrapping_add(s0).wrapping_add(w7).wrapping_add(s1);
            }
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let ki = K.get(i).copied().unwrap_or(0);
            let wi = w.get(i).copied().unwrap_or(0);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(ki)
                .wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        let adds = [a, b, c, d, e, f, g, hh];
        for (acc, delta) in h.iter_mut().zip(adds) {
            *acc = acc.wrapping_add(delta);
        }
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        let _ = write!(hex, "{word:08x}");
    }
    hex
}

/// Deterministic SHA-256 cache key combining normalized source, OpenVAF version, and host target.
#[must_use]
pub fn veriloga_cache_key(source: &str, openvaf_version: &str, target: &str) -> String {
    let mut payload =
        String::with_capacity(source.len() + openvaf_version.len() + target.len() + 16);
    payload.push_str(target);
    payload.push('\0');
    payload.push_str(openvaf_version);
    payload.push('\0');
    payload.push_str(source);
    sha256_hex(payload.as_bytes())
}

/// Generate a grid-aligned native `.fsym` symbol definition for an OSDI Verilog-A module.
///
/// Netlists instances as `N<name> <pinlist> <model>` plus a deduplicated
/// `.model <model> <module.name> <param>=@<param> ...` card via `device_model`.
#[must_use]
pub fn generate_osdi_fsym(module: &VerilogAModule, osdi_path: Option<&str>) -> String {
    let model_default = format!("{}_mod", module.name);
    let mut template_parts = vec!["name=N1".to_owned(), format!("model={model_default}")];
    let mut model_parts = vec![
        ".model".to_owned(),
        "@model".to_owned(),
        module.name.clone(),
    ];
    for param in &module.params {
        template_parts.push(format!("{}={}", param.name, param.default));
        model_parts.push(format!("{}=@{}", param.name, param.name));
    }

    let left_count = module
        .ports
        .iter()
        .enumerate()
        .filter(|(idx, p)| match p.dir {
            VerilogAPortDir::In => true,
            VerilogAPortDir::Out => false,
            VerilogAPortDir::InOut => idx % 2 == 0,
        })
        .count();
    let right_count = module.ports.len().saturating_sub(left_count);
    let max_side = left_count.max(right_count).max(1) as f64;
    let half_h = (max_side * 10.0 + 10.0).max(30.0);
    let body_left = -30.0;
    let body_right = 30.0;

    let mut out = String::new();
    out.push_str("(ferroschem_sym\n");
    out.push_str("  (version 1)\n");
    out.push_str("  (comment \"SPDX-License-Identifier: GPL-3.0-or-later\")\n");
    out.push_str("  (prop \"type\" \"osdi\")\n");
    out.push_str("  (prop \"format\" \"@name @pinlist @model\")\n");
    let _ = writeln!(
        out,
        "  (prop \"template\" \"{}\")",
        escape_fsym_str(&template_parts.join(" "))
    );
    let _ = writeln!(
        out,
        "  (prop \"device_model\" \"{}\")",
        escape_fsym_str(&model_parts.join(" "))
    );
    let _ = writeln!(
        out,
        "  (prop \"osdi_module\" \"{}\")",
        escape_fsym_str(&module.name)
    );
    if let Some(lib) = osdi_path.map(str::trim).filter(|s| !s.is_empty()) {
        let _ = writeln!(out, "  (prop \"osdi_lib\" \"{}\")", escape_fsym_str(lib));
    }
    let _ = writeln!(
        out,
        "  (prop \"description\" \"OSDI Verilog-A module {}\")",
        escape_fsym_str(&module.name)
    );

    let mut left_idx = 0usize;
    let mut right_idx = 0usize;
    let mut pin_lines = String::new();
    for (idx, port) in module.ports.iter().enumerate() {
        let on_left = match port.dir {
            VerilogAPortDir::In => true,
            VerilogAPortDir::Out => false,
            VerilogAPortDir::InOut => idx % 2 == 0,
        };
        let (pin_x, stub_x, y) = if on_left {
            let y = pin_y_coord(left_idx, left_count);
            left_idx += 1;
            (-50.0, body_left, y)
        } else {
            let y = pin_y_coord(right_idx, right_count);
            right_idx += 1;
            (50.0, body_right, y)
        };
        let _ = writeln!(
            out,
            "  (pin \"{}\" (dir {}) (at {} {}) (size 2.5 2.5))",
            escape_fsym_str(&port.name),
            port.dir.fsym_dir(),
            pin_x,
            y
        );
        let _ = writeln!(
            pin_lines,
            "  (line (layer symbol_body) (from {pin_x} {y}) (to {stub_x} {y}))"
        );
    }

    let _ = writeln!(
        out,
        "  (rect (layer symbol_body) (from {body_left} {}) (to {body_right} {}))",
        -half_h, half_h
    );
    out.push_str(&pin_lines);
    let _ = writeln!(
        out,
        "  (text \"@name\" (layer text) (at {body_left} {}) (rot 0) (flip false) (scale 0.2 0.2))",
        -half_h - 14.0
    );
    let _ = writeln!(
        out,
        "  (text \"@model\" (layer text) (at {body_left} {}) (rot 0) (flip false) (scale 0.18 0.18))",
        half_h + 6.0
    );
    out.push_str(")\n");
    out
}

fn pin_y_coord(index: usize, count: usize) -> f64 {
    if count <= 1 {
        return 0.0;
    }
    let span = ((count - 1) as f64) * 20.0;
    -span * 0.5 + (index as f64) * 20.0
}

fn escape_fsym_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SimError, parse_veriloga_module};

    #[test]
    fn computes_known_sha256_vectors_and_generates_osdi_fsym() -> Result<(), SimError> {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let src = r#"
module va_res(p, m);
  inout p, m;
  electrical p, m;
  parameter real r = 1k;
  parameter real tc1 = 0.0;
  analog I(p, m) <+ V(p, m) / r;
endmodule
"#;
        let m = parse_veriloga_module(src)?;
        let fsym = generate_osdi_fsym(&m, Some("/cache/va_res.osdi"));
        assert!(fsym.contains("(prop \"type\" \"osdi\")"));
        assert!(fsym.contains("(prop \"format\" \"@name @pinlist @model\")"));
        assert!(fsym.contains("(prop \"device_model\" \".model @model va_res r=@r tc1=@tc1\")"));
        assert!(fsym.contains("(prop \"osdi_lib\" \"/cache/va_res.osdi\")"));
        assert!(fsym.contains("(pin \"p\" (dir inout)"));
        assert!(fsym.contains("(pin \"m\" (dir inout)"));
        Ok(())
    }
}
