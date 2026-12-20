// SPDX-License-Identifier: GPL-3.0-or-later
//! KLayout layer properties (`.lyp`): the name, colour, stipple pattern, and group of each GDSII layer.

use serde::Serialize;

use crate::LayoutError;
use crate::model::Layout;
use crate::xml::{Event, XmlReader};

/// Standard fill stipple patterns, mapped from KLayout `.lyp` `<dither-pattern>` values.
///
/// Each variant provides an 8x8 repeating bitmask via [`StipplePattern::bitmap_8x8`] so both
/// interactive GPU/egui rendering and static export share identical patterns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
pub enum StipplePattern {
    /// Solid fill (`I0`).
    #[default]
    Solid,
    /// Outline only, no interior fill (`I1`).
    Hollow,
    /// Sparse dot grid (`I2`).
    Dotted,
    /// Coarser dot grid (`I3`).
    CoarselyDotted,
    /// Fine dot grid (`I4`).
    FinelyDotted,
    /// 45-degree upward-right hatch (`I5`).
    DiagRight,
    /// 135-degree downward-right hatch (`I6`).
    DiagLeft,
    /// 45-degree cross-hatch (`I7`).
    CrossHatch,
    /// Dense 45-degree upward-right hatch (`I8`).
    DiagRightDense,
    /// Dense 135-degree downward-right hatch (`I9`).
    DiagLeftDense,
    /// Dense 45-degree cross-hatch (`I10`).
    CrossHatchDense,
    /// Horizontal stripes (`I11`).
    Horizontal,
    /// Vertical stripes (`I12`).
    Vertical,
    /// Orthogonal grid (`I13`).
    Grid,
    /// Fine checkerboard (`I14`).
    Checker,
    /// Offset brick pattern (`I15`).
    Brick,
}

impl StipplePattern {
    /// Parse a KLayout `.lyp` `<dither-pattern>` string (such as `I0`, `I5`, `C3`).
    #[must_use]
    pub fn from_lyp(text: &str) -> Self {
        let trimmed = text.trim();
        if let Some(rest) = trimmed
            .strip_prefix('I')
            .or_else(|| trimmed.strip_prefix('i'))
            && let Ok(idx) = rest.parse::<u32>()
        {
            return Self::from_klayout_index(idx);
        }
        if let Some(rest) = trimmed
            .strip_prefix('C')
            .or_else(|| trimmed.strip_prefix('c'))
            && let Ok(idx) = rest.parse::<u32>()
        {
            // Custom stipples map deterministically across the hatch/dot palette.
            const CUSTOM: [StipplePattern; 12] = [
                StipplePattern::DiagRight,
                StipplePattern::DiagLeft,
                StipplePattern::CrossHatch,
                StipplePattern::Dotted,
                StipplePattern::Horizontal,
                StipplePattern::Vertical,
                StipplePattern::Grid,
                StipplePattern::Checker,
                StipplePattern::DiagRightDense,
                StipplePattern::DiagLeftDense,
                StipplePattern::Brick,
                StipplePattern::FinelyDotted,
            ];
            return CUSTOM[(idx as usize) % CUSTOM.len()];
        }
        Self::Solid
    }

    /// Map KLayout's built-in stipple indices (`I0`..`I46`) onto the pattern palette.
    #[must_use]
    pub const fn from_klayout_index(idx: u32) -> Self {
        match idx {
            0 => Self::Solid,
            1 => Self::Hollow,
            2 | 16 | 17 => Self::Dotted,
            3 | 18 | 19 => Self::CoarselyDotted,
            4 | 20 | 21 => Self::FinelyDotted,
            5 | 22 | 23 | 24 => Self::DiagRight,
            6 | 25 | 26 | 27 => Self::DiagLeft,
            7 | 28 | 29 | 30 => Self::CrossHatch,
            8 | 31 | 32 => Self::DiagRightDense,
            9 | 33 | 34 => Self::DiagLeftDense,
            10 | 35 | 36 => Self::CrossHatchDense,
            11 | 37 | 38 => Self::Horizontal,
            12 | 39 | 40 => Self::Vertical,
            13 | 41 | 42 => Self::Grid,
            14 | 43 | 44 => Self::Checker,
            15 | 45 | 46 => Self::Brick,
            _ => Self::DiagRight,
        }
    }

    /// 8x8 repeating bitmask (row 0 at top, MSB at column 0).
    #[must_use]
    pub const fn bitmap_8x8(self) -> [u8; 8] {
        match self {
            Self::Solid => [0xFF; 8],
            Self::Hollow => [0x00; 8],
            Self::Dotted => [0x80, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00],
            Self::CoarselyDotted => [0x88, 0x00, 0x00, 0x00, 0x22, 0x00, 0x00, 0x00],
            Self::FinelyDotted => [0xAA, 0x00, 0x55, 0x00, 0xAA, 0x00, 0x55, 0x00],
            Self::DiagRight => [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80],
            Self::DiagLeft => [0x80, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x01],
            Self::CrossHatch => [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x81],
            Self::DiagRightDense => [0x11, 0x22, 0x44, 0x88, 0x11, 0x22, 0x44, 0x88],
            Self::DiagLeftDense => [0x88, 0x44, 0x22, 0x11, 0x88, 0x44, 0x22, 0x11],
            Self::CrossHatchDense => [0x99, 0x66, 0x66, 0x99, 0x99, 0x66, 0x66, 0x99],
            Self::Horizontal => [0xFF, 0x00, 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00],
            Self::Vertical => [0x88, 0x88, 0x88, 0x88, 0x88, 0x88, 0x88, 0x88],
            Self::Grid => [0xFF, 0x88, 0x88, 0x88, 0xFF, 0x88, 0x88, 0x88],
            Self::Checker => [0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55],
            Self::Brick => [0xFF, 0x80, 0x80, 0x80, 0xFF, 0x08, 0x08, 0x08],
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LayerStyle {
    pub layer: i32,
    pub datatype: i32,
    pub name: String,
    /// Primary fill colour (falls back to frame colour when fill is unset).
    pub color: Option<[u8; 3]>,
    /// Explicit frame/outline colour from `.lyp` `<frame-color>`.
    pub frame_color: Option<[u8; 3]>,
    /// Fill stipple pattern from `.lyp` `<dither-pattern>`.
    pub stipple: StipplePattern,
    /// Parent group name when nested inside a `<properties>` group.
    pub group: Option<String>,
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
                    "frame-color" => {
                        let parsed = color(&text);
                        style.frame_color = parsed.or(style.frame_color);
                        style.color = style.color.or(parsed);
                    }
                    "dither-pattern" => style.stipple = StipplePattern::from_lyp(&text),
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
                    if style.group.is_none() {
                        style.group = open.iter().rev().find_map(|(parent, _)| {
                            (!parent.name.is_empty()).then(|| parent.name.clone())
                        });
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
