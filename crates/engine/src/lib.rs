// SPDX-License-Identifier: GPL-3.0-or-later
//! Engine (layer L2): the single command surface used by the UI, CLI, MCP
//! server, scripts and the built-in assistant.
//!
//! Command ids are our own dotted lower-case names: `<area>.<thing>[.<variant>]`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod base64;

use ferroschem_core::{Document, Schematic};
use ferroschem_render::{
    LayerPalette, PalettePreset, RenderOptions, Scene2d, SceneOptions, render_png, render_svg,
};
use serde_json::{Value, json};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("unknown command: {0}")]
    UnknownCommand(String),
    #[error("invalid parameters: {0}")]
    InvalidParams(String),
    #[error("format error: {0}")]
    Format(#[from] ferroschem_format::FormatError),
    #[error("render error: {0}")]
    Render(#[from] ferroschem_render::RenderError),
}

/// An open design plus its command history.
#[derive(Debug)]
pub struct Session {
    pub document: Document,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            document: Document::Schematic(Schematic::default()),
        }
    }
}

impl Session {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Run a command by id with JSON parameters. Never opens a dialog.
    pub fn execute(&mut self, id: &str, params: &Value) -> Result<Value, EngineError> {
        match id {
            "sch.wire.count" => {
                let count = self
                    .document
                    .as_schematic()
                    .map_or(0, |sch| sch.wires.len());
                Ok(Value::from(count))
            }
            "doc.load" => self.cmd_doc_load(params),
            "view.render" => self.cmd_view_render(params),
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }

    fn cmd_doc_load(&mut self, params: &Value) -> Result<Value, EngineError> {
        let text = params
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::InvalidParams("missing string parameter `text`".into()))?;
        let doc = ferroschem_format::parse_document(text)?;
        let summary = match &doc {
            Document::Schematic(sch) => json!({
                "kind": "schematic",
                "wires": sch.wires.len(),
                "instances": sch.instances.len(),
                "pins": 0,
            }),
            Document::Symbol(sym) => json!({
                "kind": "symbol",
                "wires": 0,
                "instances": 0,
                "pins": sym.pins.len(),
            }),
        };
        self.document = doc;
        Ok(summary)
    }

    fn cmd_view_render(&self, params: &Value) -> Result<Value, EngineError> {
        let format = match params.get("format") {
            None | Some(Value::Null) => "svg",
            Some(v) => v.as_str().ok_or_else(|| {
                EngineError::InvalidParams("`format` must be \"svg\" or \"png\"".into())
            })?,
        };

        let preset_name = match params.get("palette") {
            None | Some(Value::Null) => "dark_ic",
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`palette` must be a string".into()))?,
        };
        let preset = PalettePreset::from_name(preset_name).ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "unknown palette `{preset_name}` (expected dark_ic, light_cad, or paper)"
            ))
        })?;

        let width = parse_u32_param(params, "width", 800)?;
        let height = parse_u32_param(params, "height", 600)?;
        let padding_px = parse_f64_param(params, "padding", 32.0)?;
        let show_grid = parse_bool_param(params, "grid", false)?;
        let show_hidden_text = parse_bool_param(params, "show_hidden_text", false)?;
        let show_pins = parse_bool_param(params, "show_pins", true)?;

        let palette = LayerPalette::from_preset(preset);
        let scene = Scene2d::from_document(
            &self.document,
            &palette,
            &SceneOptions {
                show_hidden_text,
                show_pins,
            },
        );
        let render_opts = RenderOptions {
            width,
            height,
            padding_px,
            show_grid,
            ..RenderOptions::default()
        };

        if format.eq_ignore_ascii_case("svg") {
            let svg = render_svg(&scene, &render_opts)?;
            Ok(json!({
                "format": "svg",
                "width": width,
                "height": height,
                "palette": preset.as_str(),
                "svg": svg,
            }))
        } else if format.eq_ignore_ascii_case("png") {
            let png = render_png(&scene, &render_opts)?;
            let png_base64 = base64::encode(&png);
            Ok(json!({
                "format": "png",
                "width": width,
                "height": height,
                "palette": preset.as_str(),
                "png_base64": png_base64,
            }))
        } else {
            Err(EngineError::InvalidParams(format!(
                "unsupported render format `{format}` (expected svg or png)"
            )))
        }
    }
}

fn parse_u32_param(params: &Value, key: &str, default: u32) -> Result<u32, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a positive u32"))),
    }
}

fn parse_f64_param(params: &Value, key: &str, default: f64) -> Result<f64, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a finite number"))),
    }
}

fn parse_bool_param(params: &Value, key: &str, default: bool) -> Result<bool, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| EngineError::InvalidParams(format!("`{key}` must be a boolean"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_wires_through_a_command() -> Result<(), EngineError> {
        let mut s = Session::new();
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, Value::from(0));

        let sch_text = "v {xschem version=3.4.8}\nN 0 0 100 0 {lab=VDD}\n";
        let loaded = s.execute("doc.load", &json!({ "text": sch_text }))?;
        assert_eq!(
            loaded.get("kind").and_then(Value::as_str),
            Some("schematic")
        );
        assert_eq!(s.execute("sch.wire.count", &Value::Null)?, Value::from(1));
        Ok(())
    }

    #[test]
    fn renders_svg_and_png_via_view_render_command() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        let sym_text = "v {xschem version=3.4.8}\nK {type=resistor}\nL 4 0 -20 0 20 {}\nB 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout}\n";
        let loaded = s.execute("doc.load", &json!({ "text": sym_text }))?;
        assert_eq!(loaded.get("kind").and_then(Value::as_str), Some("symbol"));

        let svg_res = s.execute(
            "view.render",
            &json!({ "format": "svg", "palette": "light_cad", "width": 320, "height": 240, "grid": true }),
        )?;
        let svg = svg_res
            .get("svg")
            .and_then(Value::as_str)
            .ok_or("missing svg output")?;
        assert!(svg.contains("<svg"));
        assert!(svg.contains("</svg>"));

        let png_res = s.execute(
            "view.render",
            &json!({ "format": "png", "palette": "dark_ic", "width": 320, "height": 240 }),
        )?;
        let b64 = png_res
            .get("png_base64")
            .and_then(Value::as_str)
            .ok_or("missing png_base64 output")?;
        let raw_png = base64::decode(b64)?;
        assert!(raw_png.starts_with(b"\x89PNG\r\n\x1a\n"));
        Ok(())
    }

    #[test]
    fn rejects_unknown_command_or_bad_render_params() {
        let mut s = Session::new();
        assert!(matches!(
            s.execute("nope", &Value::Null),
            Err(EngineError::UnknownCommand(_))
        ));
        assert!(matches!(
            s.execute("view.render", &json!({ "format": "bmp" })),
            Err(EngineError::InvalidParams(_))
        ));
        assert!(matches!(
            s.execute("view.render", &json!({ "palette": "neon" })),
            Err(EngineError::InvalidParams(_))
        ));
    }
}
