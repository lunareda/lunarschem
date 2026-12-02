// SPDX-License-Identifier: GPL-3.0-or-later
//! Declarative waveform plot specification, screen geometry primitives, and themes.

use serde::{Deserialize, Serialize};

use crate::WaveformError;
use crate::model::{Plot, ScaleMode, Signal};

/// Minimum allowed plot canvas dimension in pixels.
pub const MIN_PLOT_DIM: u32 = 64;
/// Maximum allowed plot canvas dimension in pixels.
pub const MAX_PLOT_DIM: u32 = 4_096;

/// RGBA color used by [`crate::PlotLayout`] and [`ThemePalette`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlotColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl PlotColor {
    /// Construct an opaque RGB color.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Construct an RGBA color.
    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Format as `#RRGGBB` for SVG output.
    #[must_use]
    pub fn to_hex_rgb(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

/// Axis-aligned rectangle in screen pixels (`+y` down).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlotRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl PlotRect {
    /// Right edge `x + w`.
    #[must_use]
    pub const fn right(self) -> f32 {
        self.x + self.w
    }

    /// Bottom edge `y + h`.
    #[must_use]
    pub const fn bottom(self) -> f32 {
        self.y + self.h
    }
}

/// 2D screen-pixel coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlotPoint {
    pub x: f32,
    pub y: f32,
}

/// Built-in color themes matching FerroSchem's decoupled canvas/UI themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlotTheme {
    #[default]
    Dark,
    Light,
    Paper,
}

/// Color palette resolved from [`PlotTheme`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePalette {
    pub background: PlotColor,
    pub plot_bg: PlotColor,
    pub border: PlotColor,
    pub grid: PlotColor,
    pub axis: PlotColor,
    pub text: PlotColor,
    pub text_muted: PlotColor,
    pub cursor_a: PlotColor,
    pub cursor_b: PlotColor,
    pub trace_colors: [PlotColor; 8],
}

impl PlotTheme {
    /// Resolve palette colors for this theme preset.
    #[must_use]
    pub const fn palette(self) -> ThemePalette {
        match self {
            Self::Dark => ThemePalette {
                background: PlotColor::rgb(20, 23, 30),
                plot_bg: PlotColor::rgb(26, 30, 39),
                border: PlotColor::rgb(62, 70, 88),
                grid: PlotColor::rgba(92, 104, 128, 70),
                axis: PlotColor::rgb(138, 150, 174),
                text: PlotColor::rgb(232, 237, 245),
                text_muted: PlotColor::rgb(160, 170, 190),
                cursor_a: PlotColor::rgb(255, 209, 102),
                cursor_b: PlotColor::rgb(112, 214, 255),
                trace_colors: [
                    PlotColor::rgb(86, 204, 242),  // cyan
                    PlotColor::rgb(242, 153, 74),  // amber
                    PlotColor::rgb(111, 207, 151), // green
                    PlotColor::rgb(235, 87, 87),   // coral red
                    PlotColor::rgb(187, 107, 217), // violet
                    PlotColor::rgb(242, 201, 76),  // gold
                    PlotColor::rgb(79, 172, 254),  // sky blue
                    PlotColor::rgb(255, 138, 180), // rose
                ],
            },
            Self::Light => ThemePalette {
                background: PlotColor::rgb(245, 247, 250),
                plot_bg: PlotColor::rgb(255, 255, 255),
                border: PlotColor::rgb(198, 206, 218),
                grid: PlotColor::rgba(148, 163, 184, 75),
                axis: PlotColor::rgb(100, 116, 139),
                text: PlotColor::rgb(24, 32, 46),
                text_muted: PlotColor::rgb(90, 102, 122),
                cursor_a: PlotColor::rgb(217, 119, 6),
                cursor_b: PlotColor::rgb(14, 116, 144),
                trace_colors: [
                    PlotColor::rgb(2, 132, 199),
                    PlotColor::rgb(217, 119, 6),
                    PlotColor::rgb(22, 163, 74),
                    PlotColor::rgb(220, 38, 38),
                    PlotColor::rgb(147, 51, 234),
                    PlotColor::rgb(13, 148, 136),
                    PlotColor::rgb(37, 99, 235),
                    PlotColor::rgb(219, 39, 119),
                ],
            },
            Self::Paper => ThemePalette {
                background: PlotColor::rgb(255, 255, 255),
                plot_bg: PlotColor::rgb(255, 255, 255),
                border: PlotColor::rgb(40, 40, 40),
                grid: PlotColor::rgba(180, 180, 180, 110),
                axis: PlotColor::rgb(30, 30, 30),
                text: PlotColor::rgb(15, 15, 15),
                text_muted: PlotColor::rgb(90, 90, 90),
                cursor_a: PlotColor::rgb(180, 83, 9),
                cursor_b: PlotColor::rgb(15, 118, 110),
                trace_colors: [
                    PlotColor::rgb(0, 90, 181),
                    PlotColor::rgb(220, 50, 32),
                    PlotColor::rgb(26, 133, 255),
                    PlotColor::rgb(0, 140, 69),
                    PlotColor::rgb(153, 51, 153),
                    PlotColor::rgb(180, 100, 0),
                    PlotColor::rgb(64, 64, 64),
                    PlotColor::rgb(204, 102, 119),
                ],
            },
        }
    }
}

/// Projection applied when plotting a [`Signal`] onto a Y axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceProjection {
    #[default]
    Real,
    MagnitudeDb,
    PhaseDeg,
}

/// Configuration for one plotted trace inside a [`PaneSpec`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceSpec {
    pub signal: String,
    pub label: Option<String>,
    pub projection: TraceProjection,
    pub color: Option<PlotColor>,
}

impl TraceSpec {
    /// Create a real-valued trace specification.
    #[must_use]
    pub fn real(signal: impl Into<String>) -> Self {
        Self {
            signal: signal.into(),
            label: None,
            projection: TraceProjection::Real,
            color: None,
        }
    }

    /// Create a complex Bode magnitude (dB) trace specification.
    #[must_use]
    pub fn mag_db(signal: impl Into<String>) -> Self {
        Self {
            signal: signal.into(),
            label: None,
            projection: TraceProjection::MagnitudeDb,
            color: None,
        }
    }

    /// Create a complex Bode phase (deg) trace specification.
    #[must_use]
    pub fn phase_deg(signal: impl Into<String>) -> Self {
        Self {
            signal: signal.into(),
            label: None,
            projection: TraceProjection::PhaseDeg,
            color: None,
        }
    }
}

/// Configuration for one stacked vertical plot pane sharing the X axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaneSpec {
    pub title: Option<String>,
    pub traces: Vec<TraceSpec>,
    pub y_range: Option<(f64, f64)>,
    pub y_unit_override: Option<String>,
}

/// Declarative plot specification shared by SVG, PNG, and interactive `egui` plotting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlotSpec {
    pub width: u32,
    pub height: u32,
    pub x_scale: Option<ScaleMode>,
    pub x_range: Option<(f64, f64)>,
    pub panes: Vec<PaneSpec>,
    pub cursors: Option<(f64, f64)>,
    pub theme: PlotTheme,
    pub show_grid: bool,
    pub show_legend: bool,
}

impl PlotSpec {
    /// Build a sensible default [`PlotSpec`] for `signals` inside `plot`.
    ///
    /// - If `signals` is empty, selects up to the first 6 non-X signals in `plot`.
    /// - If any selected signal stores complex samples (such as an AC sweep), automatically
    ///   creates a dual-pane **Bode plot** (Magnitude in `dB` on top, Phase in `deg` below).
    pub fn from_signals(
        plot: &Plot,
        signals: &[&str],
        width: u32,
        height: u32,
    ) -> Result<Self, WaveformError> {
        let mut resolved: Vec<&Signal> = Vec::new();
        if signals.is_empty() {
            for (idx, sig) in plot.signals.iter().enumerate() {
                if idx == plot.x_index {
                    continue;
                }
                resolved.push(sig);
                if resolved.len() >= 6 {
                    break;
                }
            }
        } else {
            for &name in signals {
                let (_, sig) = plot
                    .signal_by_name(name)
                    .ok_or_else(|| WaveformError::SignalNotFound(name.to_owned()))?;
                resolved.push(sig);
            }
        }

        if resolved.is_empty() {
            return Err(WaveformError::SignalNotFound(
                "plot has no dependent signals".to_owned(),
            ));
        }

        let any_complex = resolved.iter().any(|s| s.data.is_complex());
        let panes = if any_complex {
            let mut mag_traces = Vec::with_capacity(resolved.len());
            let mut phase_traces = Vec::with_capacity(resolved.len());
            for sig in &resolved {
                mag_traces.push(TraceSpec {
                    signal: sig.name.clone(),
                    label: Some(format!("|{}| (dB)", sig.name)),
                    projection: TraceProjection::MagnitudeDb,
                    color: None,
                });
                phase_traces.push(TraceSpec {
                    signal: sig.name.clone(),
                    label: Some(format!("∠{} (deg)", sig.name)),
                    projection: TraceProjection::PhaseDeg,
                    color: None,
                });
            }
            vec![
                PaneSpec {
                    title: Some("Magnitude".to_owned()),
                    traces: mag_traces,
                    y_range: None,
                    y_unit_override: Some("dB".to_owned()),
                },
                PaneSpec {
                    title: Some("Phase".to_owned()),
                    traces: phase_traces,
                    y_range: None,
                    y_unit_override: Some("deg".to_owned()),
                },
            ]
        } else {
            let traces = resolved
                .iter()
                .map(|sig| TraceSpec::real(sig.name.clone()))
                .collect();
            vec![PaneSpec {
                title: None,
                traces,
                y_range: None,
                y_unit_override: None,
            }]
        };

        Ok(Self {
            width,
            height,
            x_scale: None,
            x_range: None,
            panes,
            cursors: None,
            theme: PlotTheme::Dark,
            show_grid: true,
            show_legend: true,
        })
    }
}
