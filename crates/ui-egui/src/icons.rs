// SPDX-License-Identifier: GPL-3.0-or-later
//! Unified 16×16 (`1.5px` stroke grid) vector icon system combining ISC-licensed
//! Lucide UI stroke geometries with custom in-house EDA glyphs.

use egui::{
    Color32, CornerRadius, CursorIcon, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2,
};

/// All general UI (Lucide) and EDA-specific icons rendered by the FerroSchem shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconId {
    // General UI icons (Lucide geometry, 16x16 grid)
    Home,
    Save,
    Undo,
    Redo,
    Search,
    Eye,
    EyeOff,
    Trash,
    Plus,
    Minus,
    Maximize,
    Grid,
    ChevronUp,
    ChevronDown,
    SkipBack,
    StepBack,
    StepForward,
    SkipForward,
    Palette,
    Sparkles,
    Close,
    ArrowLeft,
    Clock,
    LayoutGrid,
    Sliders,
    Keyboard,
    Info,
    Refresh,
    FileText,
    // Custom in-house EDA glyphs (same 16x16, 1.5px stroke language)
    Select,
    BoxSelect,
    Wire,
    Place,
    RotateCw,
    FlipH,
    FlipV,
    Pin,
    Net,
    Spice,
    Descend,
    Ascend,
    Play,
    Stop,
    Probe,
    Waveform,
    SplitRight,
    DockBottom,
    WindowFloat,
    ExpandFull,
    Upload,
    Download,
    Terminal,
    Line,
    Rect,
    Arc,
    Polygon,
    Text,
    EditSymbol,
}

impl IconId {
    /// Complete slice of all [`IconId`] variants for tests and gallery inspection.
    #[must_use]
    pub const fn all() -> &'static [Self] {
        &[
            Self::Home,
            Self::Save,
            Self::Undo,
            Self::Redo,
            Self::Search,
            Self::Eye,
            Self::EyeOff,
            Self::Trash,
            Self::Plus,
            Self::Minus,
            Self::Maximize,
            Self::Grid,
            Self::ChevronUp,
            Self::ChevronDown,
            Self::SkipBack,
            Self::StepBack,
            Self::StepForward,
            Self::SkipForward,
            Self::Palette,
            Self::Sparkles,
            Self::Close,
            Self::ArrowLeft,
            Self::Clock,
            Self::LayoutGrid,
            Self::Sliders,
            Self::Keyboard,
            Self::Info,
            Self::Refresh,
            Self::FileText,
            Self::Select,
            Self::BoxSelect,
            Self::Wire,
            Self::Place,
            Self::RotateCw,
            Self::FlipH,
            Self::FlipV,
            Self::Pin,
            Self::Net,
            Self::Spice,
            Self::Descend,
            Self::Ascend,
            Self::Play,
            Self::Stop,
            Self::Probe,
            Self::Waveform,
            Self::SplitRight,
            Self::DockBottom,
            Self::WindowFloat,
            Self::ExpandFull,
            Self::Upload,
            Self::Download,
            Self::Terminal,
            Self::Line,
            Self::Rect,
            Self::Arc,
            Self::Polygon,
            Self::Text,
            Self::EditSymbol,
        ]
    }
}

/// Draw `icon` centered inside `rect` on a normalized 16×16 grid with a `1.5px` stroke.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: IconId, color: Color32) {
    let side = rect.width().min(rect.height());
    if !side.is_finite() || side <= 1.0 {
        return;
    }
    let scale = side / 16.0;
    let origin = Pos2::new(rect.center().x - side * 0.5, rect.center().y - side * 0.5);
    let p = |x: f32, y: f32| Pos2::new(origin.x + x * scale, origin.y + y * scale);
    let stroke = Stroke::new((1.5 * scale).clamp(1.0, 2.5), color);

    let line = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([p(a.0, a.1), p(b.0, b.1)], stroke);
    };
    let poly = |pts: &[(f32, f32)]| {
        let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| p(x, y)).collect();
        painter.add(Shape::line(mapped, stroke));
    };

    match icon {
        IconId::Home => {
            poly(&[(2.0, 7.5), (8.0, 2.5), (14.0, 7.5)]);
            poly(&[(3.5, 6.5), (3.5, 13.5), (12.5, 13.5), (12.5, 6.5)]);
            poly(&[(6.5, 13.5), (6.5, 9.5), (9.5, 9.5), (9.5, 13.5)]);
        }
        IconId::Save => {
            poly(&[
                (2.5, 2.5),
                (11.0, 2.5),
                (13.5, 5.0),
                (13.5, 13.5),
                (2.5, 13.5),
                (2.5, 2.5),
            ]);
            poly(&[(5.0, 2.5), (5.0, 6.0), (10.5, 6.0), (10.5, 2.5)]);
            poly(&[(4.5, 13.5), (4.5, 9.0), (11.5, 9.0), (11.5, 13.5)]);
        }
        IconId::Undo => {
            poly(&[(6.0, 3.0), (3.0, 6.0), (6.0, 9.0)]);
            poly(&[
                (3.5, 6.0),
                (10.5, 6.0),
                (12.5, 7.5),
                (12.5, 10.5),
                (10.5, 12.0),
                (5.5, 12.0),
            ]);
        }
        IconId::Redo => {
            poly(&[(10.0, 3.0), (13.0, 6.0), (10.0, 9.0)]);
            poly(&[
                (12.5, 6.0),
                (5.5, 6.0),
                (3.5, 7.5),
                (3.5, 10.5),
                (5.5, 12.0),
                (10.5, 12.0),
            ]);
        }
        IconId::Search => {
            painter.circle_stroke(p(7.0, 7.0), 4.2 * scale, stroke);
            line((10.2, 10.2), (13.8, 13.8));
        }
        IconId::Eye => {
            poly(&[(1.8, 8.0), (4.5, 4.5), (8.0, 3.5), (11.5, 4.5), (14.2, 8.0)]);
            poly(&[
                (1.8, 8.0),
                (4.5, 11.5),
                (8.0, 12.5),
                (11.5, 11.5),
                (14.2, 8.0),
            ]);
            painter.circle_stroke(p(8.0, 8.0), 1.8 * scale, stroke);
        }
        IconId::EyeOff => {
            poly(&[(2.0, 8.0), (5.0, 4.8), (8.0, 4.0), (11.0, 4.8), (14.0, 8.0)]);
            poly(&[
                (2.0, 8.0),
                (5.0, 11.2),
                (8.0, 12.0),
                (11.0, 11.2),
                (14.0, 8.0),
            ]);
            line((2.5, 2.5), (13.5, 13.5));
        }
        IconId::Trash => {
            line((2.5, 4.5), (13.5, 4.5));
            poly(&[(6.0, 4.5), (6.0, 2.5), (10.0, 2.5), (10.0, 4.5)]);
            poly(&[(4.0, 4.5), (4.5, 13.5), (11.5, 13.5), (12.0, 4.5)]);
            line((6.8, 7.0), (6.8, 11.0));
            line((9.2, 7.0), (9.2, 11.0));
        }
        IconId::Plus => {
            line((8.0, 3.0), (8.0, 13.0));
            line((3.0, 8.0), (13.0, 8.0));
        }
        IconId::Minus => {
            line((3.0, 8.0), (13.0, 8.0));
        }
        IconId::Maximize => {
            poly(&[(2.5, 6.0), (2.5, 2.5), (6.0, 2.5)]);
            poly(&[(10.0, 2.5), (13.5, 2.5), (13.5, 6.0)]);
            poly(&[(13.5, 10.0), (13.5, 13.5), (10.0, 13.5)]);
            poly(&[(6.0, 13.5), (2.5, 13.5), (2.5, 10.0)]);
        }
        IconId::Grid => {
            line((5.5, 2.5), (5.5, 13.5));
            line((10.5, 2.5), (10.5, 13.5));
            line((2.5, 5.5), (13.5, 5.5));
            line((2.5, 10.5), (13.5, 10.5));
        }
        IconId::ChevronUp => poly(&[(3.5, 10.0), (8.0, 5.5), (12.5, 10.0)]),
        IconId::ChevronDown => poly(&[(3.5, 6.0), (8.0, 10.5), (12.5, 6.0)]),
        IconId::SkipBack => {
            line((3.5, 3.5), (3.5, 12.5));
            poly(&[(12.5, 3.5), (6.5, 8.0), (12.5, 12.5), (12.5, 3.5)]);
        }
        IconId::StepBack => poly(&[(10.5, 3.5), (5.5, 8.0), (10.5, 12.5)]),
        IconId::StepForward => poly(&[(5.5, 3.5), (10.5, 8.0), (5.5, 12.5)]),
        IconId::SkipForward => {
            poly(&[(3.5, 3.5), (9.5, 8.0), (3.5, 12.5), (3.5, 3.5)]);
            line((12.5, 3.5), (12.5, 12.5));
        }
        IconId::Palette => {
            painter.circle_stroke(p(8.0, 8.0), 5.5 * scale, stroke);
            painter.circle_filled(p(6.0, 6.5), 1.0 * scale, color);
            painter.circle_filled(p(9.5, 5.8), 1.0 * scale, color);
            painter.circle_filled(p(10.5, 9.2), 1.0 * scale, color);
        }
        IconId::Sparkles => {
            poly(&[
                (8.0, 2.0),
                (9.3, 6.7),
                (14.0, 8.0),
                (9.3, 9.3),
                (8.0, 14.0),
                (6.7, 9.3),
                (2.0, 8.0),
                (6.7, 6.7),
                (8.0, 2.0),
            ]);
        }
        IconId::Close => {
            line((4.0, 4.0), (12.0, 12.0));
            line((12.0, 4.0), (4.0, 12.0));
        }
        IconId::ArrowLeft => {
            line((3.0, 8.0), (13.0, 8.0));
            poly(&[(7.5, 3.5), (3.0, 8.0), (7.5, 12.5)]);
        }
        IconId::Clock => {
            painter.circle_stroke(p(8.0, 8.0), 5.5 * scale, stroke);
            poly(&[(8.0, 4.8), (8.0, 8.0), (10.5, 9.5)]);
        }
        IconId::LayoutGrid => {
            for (x, y) in [(2.8, 2.8), (9.2, 2.8), (2.8, 9.2), (9.2, 9.2)] {
                let tile = Rect::from_min_max(p(x, y), p(x + 4.0, y + 4.0));
                painter.rect_stroke(tile, CornerRadius::same(1), stroke, StrokeKind::Middle);
            }
        }
        IconId::Sliders => {
            line((2.5, 4.5), (13.5, 4.5));
            painter.circle_filled(p(6.0, 4.5), 1.4 * scale, color);
            line((2.5, 8.0), (13.5, 8.0));
            painter.circle_filled(p(10.5, 8.0), 1.4 * scale, color);
            line((2.5, 11.5), (13.5, 11.5));
            painter.circle_filled(p(5.0, 11.5), 1.4 * scale, color);
        }
        IconId::Keyboard => {
            let body = Rect::from_min_max(p(2.0, 4.0), p(14.0, 12.0));
            painter.rect_stroke(body, CornerRadius::same(1), stroke, StrokeKind::Middle);
            line((4.2, 6.5), (5.5, 6.5));
            line((7.3, 6.5), (8.7, 6.5));
            line((10.5, 6.5), (11.8, 6.5));
            line((5.0, 9.5), (11.0, 9.5));
        }
        IconId::Info => {
            painter.circle_stroke(p(8.0, 8.0), 5.5 * scale, stroke);
            painter.circle_filled(p(8.0, 5.2), 0.9 * scale, color);
            line((8.0, 7.5), (8.0, 11.2));
        }
        IconId::Refresh => {
            poly(&[
                (13.0, 7.0),
                (12.2, 4.2),
                (9.2, 2.8),
                (5.8, 3.2),
                (3.2, 5.8),
                (3.0, 9.4),
                (5.2, 12.4),
                (8.8, 13.0),
                (12.0, 11.2),
            ]);
            poly(&[(10.2, 7.2), (13.2, 7.2), (13.2, 4.2)]);
        }
        IconId::FileText => {
            poly(&[
                (3.5, 2.0),
                (10.0, 2.0),
                (12.5, 4.5),
                (12.5, 14.0),
                (3.5, 14.0),
                (3.5, 2.0),
            ]);
            poly(&[(9.5, 2.0), (9.5, 5.0), (12.5, 5.0)]);
            line((5.5, 8.0), (10.5, 8.0));
            line((5.5, 10.8), (9.0, 10.8));
        }
        // Custom EDA glyphs
        IconId::Select => {
            poly(&[
                (3.5, 2.5),
                (3.5, 12.5),
                (6.8, 9.8),
                (9.5, 13.8),
                (11.2, 12.8),
                (8.5, 8.8),
                (12.5, 8.2),
                (3.5, 2.5),
            ]);
        }
        IconId::BoxSelect => {
            poly(&[(2.5, 5.5), (2.5, 2.5), (5.5, 2.5)]);
            poly(&[(10.5, 2.5), (13.5, 2.5), (13.5, 5.5)]);
            poly(&[(13.5, 10.5), (13.5, 13.5), (10.5, 13.5)]);
            poly(&[(5.5, 13.5), (2.5, 13.5), (2.5, 10.5)]);
            line((6.0, 8.0), (10.0, 8.0));
            line((8.0, 6.0), (8.0, 10.0));
        }
        IconId::Wire => {
            poly(&[(2.5, 12.5), (7.5, 12.5), (7.5, 3.5), (13.5, 3.5)]);
            painter.circle_filled(p(2.5, 12.5), 1.5 * scale, color);
            painter.circle_filled(p(13.5, 3.5), 1.5 * scale, color);
        }
        IconId::Place => {
            let box_rect = Rect::from_min_max(p(4.0, 3.5), p(12.0, 12.5));
            painter.rect_stroke(box_rect, CornerRadius::ZERO, stroke, StrokeKind::Middle);
            line((1.5, 6.0), (4.0, 6.0));
            line((1.5, 10.0), (4.0, 10.0));
            line((12.0, 8.0), (14.5, 8.0));
        }
        IconId::RotateCw => {
            poly(&[(12.5, 4.0), (13.0, 7.2), (9.8, 6.8)]);
            poly(&[
                (12.5, 6.8),
                (10.5, 3.8),
                (7.0, 3.5),
                (4.0, 5.5),
                (3.5, 9.0),
                (5.5, 12.0),
                (9.0, 12.5),
                (12.0, 10.5),
            ]);
        }
        IconId::FlipH => {
            line((8.0, 2.0), (8.0, 14.0));
            poly(&[(6.0, 4.5), (2.5, 11.5), (6.0, 11.5), (6.0, 4.5)]);
            poly(&[(10.0, 4.5), (13.5, 11.5), (10.0, 11.5), (10.0, 4.5)]);
        }
        IconId::FlipV => {
            line((2.0, 8.0), (14.0, 8.0));
            poly(&[(4.5, 6.0), (11.5, 2.5), (11.5, 6.0), (4.5, 6.0)]);
            poly(&[(4.5, 10.0), (11.5, 13.5), (11.5, 10.0), (4.5, 10.0)]);
        }
        IconId::Pin => {
            line((2.0, 8.0), (9.5, 8.0));
            let pin_rect = Rect::from_min_max(p(9.5, 5.5), p(14.0, 10.5));
            painter.rect_stroke(pin_rect, CornerRadius::ZERO, stroke, StrokeKind::Middle);
        }
        IconId::Net => {
            line((2.0, 8.0), (14.0, 8.0));
            line((8.0, 8.0), (8.0, 3.0));
            painter.circle_filled(p(8.0, 8.0), 1.8 * scale, color);
        }
        IconId::Spice => {
            poly(&[(3.0, 4.5), (6.5, 8.0), (3.0, 11.5)]);
            line((8.0, 11.5), (13.5, 11.5));
        }
        IconId::Descend => {
            poly(&[(3.5, 3.5), (3.5, 9.5), (12.5, 9.5)]);
            poly(&[(9.5, 6.5), (12.5, 9.5), (9.5, 12.5)]);
        }
        IconId::Ascend => {
            poly(&[(3.5, 12.5), (3.5, 6.5), (12.5, 6.5)]);
            poly(&[(9.5, 3.5), (12.5, 6.5), (9.5, 9.5)]);
        }
        IconId::Play => {
            poly(&[(4.5, 2.8), (13.0, 8.0), (4.5, 13.2), (4.5, 2.8)]);
        }
        IconId::Stop => {
            poly(&[
                (3.5, 3.5),
                (12.5, 3.5),
                (12.5, 12.5),
                (3.5, 12.5),
                (3.5, 3.5),
            ]);
        }
        IconId::Probe => {
            // Oscilloscope probe tip + diagonal shaft + wire tail
            line((2.5, 13.5), (5.5, 10.5));
            poly(&[
                (5.0, 9.0),
                (11.0, 3.0),
                (13.0, 5.0),
                (7.0, 11.0),
                (5.0, 9.0),
            ]);
            line((12.0, 4.0), (13.8, 2.2));
        }
        IconId::Waveform => {
            poly(&[
                (1.8, 8.5),
                (4.2, 3.2),
                (6.8, 12.8),
                (9.6, 3.8),
                (12.0, 11.5),
                (14.2, 7.5),
            ]);
        }
        IconId::SplitRight => {
            poly(&[
                (2.5, 2.5),
                (13.5, 2.5),
                (13.5, 13.5),
                (2.5, 13.5),
                (2.5, 2.5),
            ]);
            line((9.0, 2.5), (9.0, 13.5));
            poly(&[(10.2, 8.5), (11.2, 5.5), (12.2, 10.5), (12.8, 8.0)]);
        }
        IconId::DockBottom => {
            poly(&[
                (2.5, 2.5),
                (13.5, 2.5),
                (13.5, 13.5),
                (2.5, 13.5),
                (2.5, 2.5),
            ]);
            line((2.5, 9.5), (13.5, 9.5));
        }
        IconId::WindowFloat => {
            poly(&[
                (2.5, 5.5),
                (10.5, 5.5),
                (10.5, 13.5),
                (2.5, 13.5),
                (2.5, 5.5),
            ]);
            poly(&[
                (5.5, 5.5),
                (5.5, 2.5),
                (13.5, 2.5),
                (13.5, 10.5),
                (10.5, 10.5),
            ]);
        }
        IconId::ExpandFull => {
            poly(&[(2.5, 6.0), (2.5, 2.5), (6.0, 2.5)]);
            poly(&[(10.0, 2.5), (13.5, 2.5), (13.5, 6.0)]);
            poly(&[(13.5, 10.0), (13.5, 13.5), (10.0, 13.5)]);
            poly(&[(6.0, 13.5), (2.5, 13.5), (2.5, 10.0)]);
        }
        IconId::Upload => {
            line((8.0, 11.0), (8.0, 2.8));
            poly(&[(4.5, 6.2), (8.0, 2.8), (11.5, 6.2)]);
            poly(&[(2.5, 10.5), (2.5, 13.5), (13.5, 13.5), (13.5, 10.5)]);
        }
        IconId::Download => {
            line((8.0, 2.5), (8.0, 10.8));
            poly(&[(4.5, 7.4), (8.0, 10.8), (11.5, 7.4)]);
            poly(&[(2.5, 10.5), (2.5, 13.5), (13.5, 13.5), (13.5, 10.5)]);
        }
        IconId::Terminal => {
            let box_rect = Rect::from_min_max(p(2.0, 2.5), p(14.0, 13.5));
            painter.rect_stroke(box_rect, CornerRadius::same(2), stroke, StrokeKind::Middle);
            poly(&[(4.2, 5.5), (7.0, 8.0), (4.2, 10.5)]);
            line((8.2, 10.5), (11.5, 10.5));
        }
        IconId::Line => {
            line((3.0, 13.0), (13.0, 3.0));
            painter.circle_stroke(p(3.0, 13.0), 1.4 * scale, stroke);
            painter.circle_stroke(p(13.0, 3.0), 1.4 * scale, stroke);
        }
        IconId::Rect => {
            let box_rect = Rect::from_min_max(p(2.5, 3.5), p(13.5, 12.5));
            painter.rect_stroke(box_rect, CornerRadius::ZERO, stroke, StrokeKind::Middle);
        }
        IconId::Arc => {
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let angle = (i as f32 / 12.0) * std::f32::consts::PI * 1.35 - 0.3;
                    p(8.0 + 5.0 * angle.cos(), 8.5 - 5.0 * angle.sin())
                })
                .collect();
            painter.add(Shape::line(pts, stroke));
            painter.circle_filled(p(8.0, 8.5), 1.2 * scale, color);
        }
        IconId::Polygon => {
            poly(&[
                (8.0, 2.5),
                (13.5, 6.5),
                (11.5, 13.0),
                (4.5, 13.0),
                (2.5, 6.5),
                (8.0, 2.5),
            ]);
        }
        IconId::Text => {
            line((3.0, 3.5), (13.0, 3.5));
            line((8.0, 3.5), (8.0, 13.5));
            line((5.5, 13.5), (10.5, 13.5));
        }
        IconId::EditSymbol => {
            let box_rect = Rect::from_min_max(p(2.5, 3.5), p(10.5, 12.5));
            painter.rect_stroke(box_rect, CornerRadius::same(1), stroke, StrokeKind::Middle);
            line((1.5, 6.0), (2.5, 6.0));
            line((1.5, 10.0), (2.5, 10.0));
            poly(&[
                (9.5, 11.5),
                (13.5, 4.5),
                (14.5, 5.2),
                (10.5, 12.2),
                (9.5, 11.5),
            ]);
        }
    }
}

/// Compact square icon button respecting `enabled` state and tooltip.
pub fn icon_button(
    ui: &mut Ui,
    icon: IconId,
    tooltip: &str,
    color: Color32,
    enabled: bool,
) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let size = Vec2::splat(22.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        if ui.is_rect_visible(rect) {
            let visuals = ui.style().interact(&response);
            if response.hovered() || response.is_pointer_button_down_on() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(4), visuals.bg_fill);
            }
            let icon_rect = rect.shrink(3.0);
            let tint = if enabled {
                color
            } else {
                color.linear_multiply(0.4)
            };
            paint_icon(ui.painter(), icon_rect, icon, tint);
        }
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tooltip)
    })
    .inner
}

/// Compact button combining a 14×14 stroke icon and a short text label.
pub fn icon_label_button(
    ui: &mut Ui,
    icon: IconId,
    label: &str,
    selected: bool,
    color: Color32,
) -> Response {
    let text_galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        color,
    );
    let desired = Vec2::new(
        text_galley.size().x + 28.0,
        (text_galley.size().y + 6.0).max(22.0),
    );
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&response, selected);
        if selected || response.hovered() {
            ui.painter().rect(
                rect,
                CornerRadius::same(5),
                visuals.bg_fill,
                visuals.bg_stroke,
                StrokeKind::Inside,
            );
        }
        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 5.0, rect.center().y - 7.0),
            Vec2::splat(14.0),
        );
        paint_icon(ui.painter(), icon_rect, icon, color);
        let text_pos = Pos2::new(
            icon_rect.right() + 5.0,
            rect.center().y - text_galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, text_galley, color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Compact icon-only selectable toggle button on a 16×16 grid.
pub fn icon_toggle_button(
    ui: &mut Ui,
    icon: IconId,
    tooltip: &str,
    selected: bool,
    color: Color32,
) -> Response {
    let desired = Vec2::new(24.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&response, selected);
        if selected || response.hovered() {
            ui.painter().rect(
                rect,
                CornerRadius::same(5),
                visuals.bg_fill,
                visuals.bg_stroke,
                StrokeKind::Inside,
            );
        }
        paint_icon(ui.painter(), rect.shrink(4.0), icon, color);
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

#[cfg(test)]
mod tests {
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
}
