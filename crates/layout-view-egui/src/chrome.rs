// SPDX-License-Identifier: GPL-3.0-or-later
//! Host-widget boundary types for embedding the layout viewer inside FerroSchem or a standalone
//! FerroLayout application.

use egui::{Color32, Rect};

/// Records interactive control rectangles for host-level layout snapshots and automated QA.
///
/// Mirrors `ferrowave-egui`'s `ControlSink` so FerroSchem can implement it for
/// `ShellLayoutSnapshot` while standalone hosts can pass [`NoopControlSink`].
pub trait ControlSink {
    fn register_rect(&mut self, id: &str, rect: Rect);
}

/// A no-op [`ControlSink`] for standalone hosts that do not track control rectangles.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopControlSink;

impl ControlSink for NoopControlSink {
    fn register_rect(&mut self, _id: &str, _rect: Rect) {}
}

/// Events emitted by the layout viewer widget for the host application to handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutEvent {
    OpenLayout,
    OpenChecks,
    CellChanged(String),
    MarkerFocused(usize),
}

/// The colours a host gives the widget.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutViewStyle {
    pub background: Color32,
    /// Markers, and the outline of the place shown with `LayoutViewState::zoom_to_um`.
    pub marker: Color32,
    /// Cells too small to show.
    pub cell_box: Color32,
    /// Subtle background grid lines.
    pub grid: Color32,
    /// Origin `(0, 0)` axis crosshair.
    pub axis: Color32,
    /// Box-zoom marquee and active selection highlight.
    pub accent: Color32,
    /// Muted foreground for the scale bar and subtle labels.
    pub text_muted: Color32,
    /// Opacity of the layer fills, 0 to 255.
    pub fill_alpha: u8,
}

impl Default for LayoutViewStyle {
    fn default() -> Self {
        Self {
            background: Color32::from_rgb(20, 22, 26),
            marker: Color32::from_rgb(255, 64, 160),
            cell_box: Color32::from_rgb(120, 120, 128),
            grid: Color32::from_rgba_unmultiplied(140, 148, 162, 26),
            axis: Color32::from_rgba_unmultiplied(160, 170, 188, 72),
            accent: Color32::from_rgb(88, 166, 255),
            text_muted: Color32::from_rgb(168, 176, 188),
            fill_alpha: 110,
        }
    }
}
