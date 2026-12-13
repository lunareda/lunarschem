// SPDX-License-Identifier: GPL-3.0-or-later
use egui::Vec2;

use super::*;

#[test]
fn paints_every_icon_id_and_ignores_degenerate_rects() {
    let ctx = egui::Context::default();
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let painter = ui.painter();
            for (i, &icon) in IconId::all().iter().enumerate() {
                let rect =
                    Rect::from_min_size(Pos2::new((i as f32) * 20.0, 10.0), Vec2::splat(16.0));
                paint_icon(painter, rect, icon, Color32::WHITE);
            }
            // Zero-sized rect must exit cleanly without panicking.
            paint_icon(
                painter,
                Rect::from_min_size(Pos2::ZERO, Vec2::ZERO),
                IconId::Wire,
                Color32::WHITE,
            );
        });
    });
    assert!(output.shapes.len() >= IconId::all().len());
}
