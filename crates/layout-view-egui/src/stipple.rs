// SPDX-License-Identifier: GPL-3.0-or-later
//! Repeating 8x8 stipple textures for overlapping layout layers.
//!
//! Each pattern is uploaded once as a white-with-alpha RGBA tile (`TextureWrapMode::Repeat` +
//! nearest filtering) and tinted per layer via vertex colour, so every layer keeps crisp hatch
//! or dot fills at any zoom level without allocating a texture per colour.

use std::collections::HashMap;
use std::fmt;

use egui::{
    Color32, ColorImage, Context, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, TextureId,
    TextureOptions, TextureWrapMode, epaint,
};
use ferroschem_layout_view::{LayerLook, StipplePattern};

/// Size in screen pixels of one repeating stipple tile.
pub const STIPPLE_TILE_PX: f32 = 8.0;

/// Lazily created `egui` texture handles for each [`StipplePattern`].
#[derive(Clone, Default)]
pub struct StippleAtlas {
    textures: HashMap<StipplePattern, TextureHandle>,
}

impl fmt::Debug for StippleAtlas {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StippleAtlas")
            .field("loaded", &self.textures.len())
            .finish()
    }
}

impl StippleAtlas {
    /// Returns the repeating [`TextureId`] for `pattern`, or `None` for solid/hollow fills.
    pub fn texture_id(&mut self, ctx: &Context, pattern: StipplePattern) -> Option<TextureId> {
        match pattern {
            StipplePattern::Solid | StipplePattern::Hollow => return None,
            _ => {}
        }
        let handle = self.textures.entry(pattern).or_insert_with(|| {
            let bits = pattern.bitmap_8x8();
            let mut pixels = Vec::with_capacity(64);
            for row in bits {
                for col in 0..8u8 {
                    let on = (row & (0x80 >> col)) != 0;
                    pixels.push(if on {
                        Color32::WHITE
                    } else {
                        Color32::TRANSPARENT
                    });
                }
            }
            let image = ColorImage {
                size: [8, 8],
                pixels,
            };
            let options = TextureOptions {
                wrap_mode: TextureWrapMode::Repeat,
                ..TextureOptions::NEAREST
            };
            ctx.load_texture(format!("layout_stipple_{pattern:?}"), image, options)
        });
        Some(handle.id())
    }
}

/// Paint a small layer swatch showing both its stipple fill and its frame outline.
pub fn paint_swatch(
    painter: &egui::Painter,
    ctx: &Context,
    atlas: &mut StippleAtlas,
    rect: Rect,
    look: LayerLook,
    fill_alpha: u8,
) {
    let [fr, fg, fb] = look.color;
    let [or, og, ob] = look.frame_color;
    let fill = Color32::from_rgba_unmultiplied(fr, fg, fb, fill_alpha.max(170));
    let frame = Color32::from_rgb(or, og, ob);

    match look.stipple {
        StipplePattern::Hollow => {}
        StipplePattern::Solid => {
            painter.rect_filled(rect, 2.0, fill);
        }
        _ => {
            if let Some(tex_id) = atlas.texture_id(ctx, look.stipple) {
                let mut mesh = epaint::Mesh::with_texture(tex_id);
                let uv0 = Pos2::new(0.0, 0.0);
                let uv1 = Pos2::new(
                    rect.width() / STIPPLE_TILE_PX,
                    rect.height() / STIPPLE_TILE_PX,
                );
                mesh.add_rect_with_uv(rect, Rect::from_min_max(uv0, uv1), fill);
                painter.add(Shape::mesh(mesh));
            } else {
                painter.rect_filled(rect, 2.0, fill);
            }
        }
    }
    painter.rect_stroke(rect, 2.0, Stroke::new(1.0_f32, frame), StrokeKind::Inside);
}
