// SPDX-License-Identifier: GPL-3.0-or-later
//! SHA-256 cache keying (the digest lives in `ferroschem-core`) and native `.fsym` symbol generation for
//! compiled OSDI Verilog-A modules (`wasm32`-clean).

use std::fmt::Write as _;

pub use ferroschem_core::sha256_hex;

use crate::veriloga::{VerilogAModule, VerilogAPortDir};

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
