// SPDX-License-Identifier: GPL-3.0-or-later
//! KLayout layer properties (`.lyp`): the name and colour of each GDSII layer.

use serde::Serialize;

use crate::LayoutError;
use crate::model::Layout;
use crate::xml::{Event, XmlReader};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LayerStyle {
    pub layer: i32,
    pub datatype: i32,
    pub name: String,
    pub color: Option<[u8; 3]>,
    pub visible: bool,
}

/// Read the layers of a `.lyp` file, top to bottom, which is also their drawing order.
///
/// # Errors
/// [`LayoutError::Malformed`] when the file is not a layer properties file.
pub fn parse_lyp(text: &str) -> Result<Vec<LayerStyle>, LayoutError> {
    let mut xml = XmlReader::new("KLayout .lyp", text);
    let mut out = Vec::new();
    // Layers nest in groups, so keep one entry per open group.
    let mut open: Vec<(LayerStyle, String)> = Vec::new();
    let mut field = String::new();
    let mut is_lyp = false;
    while let Some(event) = xml.next()? {
        match event {
            Event::Open(name) => match name.as_str() {
                "layer-properties" | "layer-properties-tabs" => is_lyp = true,
                "properties" | "group-members" => {
                    let style = LayerStyle {
                        visible: true,
                        ..LayerStyle::default()
                    };
                    open.push((style, String::new()));
                }
                _ => field = name,
            },
            Event::Text(text) => {
                let Some((style, source)) = open.last_mut() else {
                    continue;
                };
                match field.as_str() {
                    "fill-color" => style.color = color(&text).or(style.color),
                    "frame-color" => style.color = style.color.or_else(|| color(&text)),
                    "visible" => style.visible = text.trim() != "false",
                    "name" => text.trim().clone_into(&mut style.name),
                    "source" => text.trim().clone_into(source),
                    _ => {}
                }
            }
            Event::Close(name) => {
                field.clear();
                if (name == "properties" || name == "group-members")
                    && let Some((mut style, source)) = open.pop()
                    && let Some((layer, datatype, alias)) = source_layer(&source)
                {
                    (style.layer, style.datatype) = (layer, datatype);
                    if style.name.is_empty() {
                        style.name = alias;
                    }
                    out.push(style);
                }
            }
        }
    }
    if !is_lyp {
        return Err(xml.error("not a KLayout layer properties file"));
    }
    Ok(out)
}

/// `68/20@1` or `met1.drawing 68/20@1`.
fn source_layer(source: &str) -> Option<(i32, i32, String)> {
    let source = source.split('@').next()?.trim();
    let (alias, numbers) = source.rsplit_once(' ').unwrap_or(("", source));
    let (l, d) = numbers.split_once('/')?;
    Some((l.parse().ok()?, d.parse().ok()?, alias.trim().to_owned()))
}

fn color(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().strip_prefix('#')?;
    let hex = hex.get(hex.len().checked_sub(6)?..)?; // skip a leading alpha value
    let v = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = v.to_be_bytes();
    Some([r, g, b])
}

impl Layout {
    /// Give layers the names of a `.lyp` file. The number stays in front, so names never clash.
    pub fn apply_layer_names(&mut self, styles: &[LayerStyle]) {
        for layer in &mut self.layers {
            let Some((l, d)) = layer.gds else { continue };
            if let Some(s) = styles.iter().find(|s| s.layer == l && s.datatype == d)
                && !s.name.is_empty()
            {
                // Some PDKs already write the numbers into the name.
                let plain = s.name.split(" - ").next().unwrap_or(&s.name).trim();
                layer.name = format!("{l}/{d} {plain}");
            }
        }
        self.layer_index = self
            .layers
            .iter()
            .enumerate()
            .filter_map(|(i, l)| Some((l.clone(), crate::LayerId(u32::try_from(i).ok()?))))
            .collect();
    }
}
