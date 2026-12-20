// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout analyses shown over the view: a traced net, transistor gates, and a cross-section
//! along a line, all worked out from the listed shapes and kept until the list changes.

use egui::{Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};
use ferroschem_layout_view::{
    Doping, Gates, LayerId, LayerRole, NetTrace, SectionBar, TechMap, conductor_at, cross_section,
    find_gates, trace_net,
};

use super::{Cache, LayoutView, LayoutViewState};
use crate::look::role_color;

/// The section panel's share of the canvas height, and its limits in pixels.
const SECTION_SHARE: f32 = 0.32;
const SECTION_MIN_PX: f32 = 110.0;
const SECTION_MAX_PX: f32 = 260.0;
/// Gates smaller than this on screen are not marked.
const MIN_GATE_PX: f32 = 2.0;

type Pt = (f64, f64);

/// The cross-section tool: a line drawn with two clicks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SectionState {
    /// Clicks on the layout place the line.
    pub active: bool,
    pub draft_start: Option<Pt>,
    pub line: Option<(Pt, Pt)>,
}

/// The analysis tools and what they were asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnalysisState {
    /// Clicks on the layout trace the net under the pointer.
    pub net_tool: bool,
    /// Where the traced net was picked, in database units.
    pub net_seed: Option<Pt>,
    pub section: SectionState,
    /// Mark transistor gates with their type and size.
    pub show_gates: bool,
}

impl AnalysisState {
    pub(super) fn has_work(&self) -> bool {
        self.net_tool
            || self.net_seed.is_some()
            || self.section.active
            || self.section.draft_start.is_some()
            || self.section.line.is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.net_tool = false;
        self.net_seed = None;
        self.section = SectionState::default();
    }

    /// Conducting layers must be listed even when hidden, so a net can be followed through them.
    pub(super) fn needs_conductors(&self) -> bool {
        self.net_tool || self.net_seed.is_some() || self.section.line.is_some()
    }
}

/// What the analyses found for the listed shapes.
#[derive(Debug, Clone, Default)]
pub(super) struct Found {
    net: Option<(Pt, Option<NetTrace>)>,
    gates: Option<Gates>,
    section: Option<((Pt, Pt), Vec<SectionBar>)>,
}

impl Found {
    /// Work out what is asked for and not yet known.
    pub(super) fn update(
        &mut self,
        cache: &Cache,
        tech: &TechMap,
        state: &AnalysisState,
        hidden: &std::collections::HashSet<LayerId>,
        tol: f64,
    ) {
        match state.net_seed {
            Some(seed) if self.net.as_ref().is_none_or(|(s, _)| *s != seed) => {
                let trace = conductor_at(&cache.list, &cache.index, tech, hidden, seed, tol)
                    .and_then(|start| trace_net(&cache.list, &cache.index, tech, start));
                self.net = Some((seed, trace));
            }
            None => self.net = None,
            Some(_) => {}
        }
        if state.show_gates {
            if self.gates.is_none() {
                self.gates = Some(find_gates(&cache.list, &cache.index, tech));
            }
        } else {
            self.gates = None;
        }
        match state.section.line {
            Some(line) if self.section.as_ref().is_none_or(|(l, _)| *l != line) => {
                let bars = cross_section(&cache.list, &cache.index, tech, line.0, line.1);
                self.section = Some((line, bars));
            }
            None => self.section = None,
            Some(_) => {}
        }
    }

    /// The traced net, if one is.
    pub(super) fn net(&self) -> Option<&NetTrace> {
        self.net.as_ref().and_then(|(_, t)| t.as_ref())
    }
}

fn layer_name(view: &LayoutView<'_>, tech: &TechMap, layer: LayerId) -> String {
    let raw = view
        .layout
        .layers
        .get(layer.0 as usize)
        .map_or_else(String::new, |l| l.name.clone());
    let t = tech.get(layer);
    let role = match t.role {
        LayerRole::Metal(0) => "local interconnect".to_owned(),
        LayerRole::Metal(n) => format!("metal {n}"),
        LayerRole::Cut => "contact/via".to_owned(),
        LayerRole::Poly => "poly".to_owned(),
        LayerRole::Diffusion => "diffusion".to_owned(),
        LayerRole::Well => match t.doping {
            Some(Doping::N) => "N well".to_owned(),
            Some(Doping::P) => "P well".to_owned(),
            None => "well".to_owned(),
        },
        _ => return raw,
    };
    format!("{role} ({raw})")
}

impl LayoutView<'_> {
    /// The net, gates, and section line over the layout, and the section panel. Returns a line
    /// for the status bar about what the pointer is over.
    pub(super) fn paint_analysis(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        state: &LayoutViewState,
        hover: Option<Pos2>,
    ) -> Option<String> {
        let cache = state.cache.as_ref()?;
        let found = &cache.found;
        let screen = |p: Pt| state.to_screen(rect, p);
        let mut info = None;
        let dbu = self.layout.dbu_um;

        if let Some(net) = found.net() {
            let fill = self.style.accent.gamma_multiply(0.35);
            let stroke = Stroke::new(2.0_f32, self.style.accent);
            for &i in &net.items {
                let Some(ferroschem_layout_view::DisplayItem::Polygon { points, .. }) =
                    cache.list.items.get(i)
                else {
                    continue;
                };
                let pts: Vec<Pos2> = points.iter().map(|&p| screen(p)).collect();
                if !rect.intersects(Rect::from_points(&pts)) {
                    continue;
                }
                painter.add(Shape::closed_line(pts.clone(), stroke));
                if pts.len() == 4 {
                    painter.rect_filled(Rect::from_points(&pts), 0.0, fill);
                }
            }
            let name = net.name.as_deref().unwrap_or("unnamed net");
            let more = if net.truncated { "+" } else { "" };
            info = Some(format!(
                "Net {name}: {}{more} shapes in view",
                net.items.len()
            ));
        } else if state.analysis.net_tool {
            info = Some(if state.analysis.net_seed.is_some() {
                "No conducting shape there".to_owned()
            } else {
                "Net: click a wire to follow it".to_owned()
            });
        }

        if let Some(gates) = &found.gates {
            for g in &gates.gates {
                let pts: Vec<Pos2> = g.outline.iter().map(|&p| screen(p)).collect();
                let bounds = Rect::from_points(&pts);
                if !rect.intersects(bounds) || bounds.width().max(bounds.height()) < MIN_GATE_PX {
                    continue;
                }
                let color = match g.kind {
                    Some(Doping::N) => Color32::from_rgb(110, 170, 255),
                    Some(Doping::P) => Color32::from_rgb(255, 165, 90),
                    None => self.style.text_muted,
                };
                painter.rect_filled(bounds, 0.0, color.gamma_multiply(0.25));
                painter.rect_stroke(bounds, 0.0, Stroke::new(1.5_f32, color), StrokeKind::Inside);
                let kind = match g.kind {
                    Some(Doping::N) => "N",
                    Some(Doping::P) => "P",
                    None => "",
                };
                if bounds.width().min(bounds.height()) >= 14.0 && !kind.is_empty() {
                    painter.text(
                        bounds.center(),
                        Align2::CENTER_CENTER,
                        kind,
                        FontId::proportional(11.0),
                        color,
                    );
                }
                if hover.is_some_and(|h| bounds.contains(h)) {
                    let name = match g.kind {
                        Some(Doping::N) => "NMOS",
                        Some(Doping::P) => "PMOS",
                        None => "MOS",
                    };
                    info = Some(format!(
                        "{name} W {:.3} um, L {:.3} um",
                        g.width * dbu,
                        g.length * dbu
                    ));
                }
            }
        }

        let section = &state.analysis.section;
        let draft = section.draft_start.zip(
            hover
                .filter(|_| section.active)
                .map(|h| state.to_layout(rect, h)),
        );
        if let Some((a, b)) = section.line.or(draft) {
            let stroke = Stroke::new(2.0_f32, self.style.accent);
            painter.line_segment([screen(a), screen(b)], stroke);
            painter.circle_filled(screen(a), 4.0, self.style.accent);
            painter.text(
                screen(a),
                Align2::RIGHT_BOTTOM,
                "A",
                FontId::proportional(12.0),
                self.style.accent,
            );
            painter.text(
                screen(b),
                Align2::LEFT_BOTTOM,
                "B",
                FontId::proportional(12.0),
                self.style.accent,
            );
        } else if section.active {
            info = Some("Section: click the start, then the end of the cut".to_owned());
        }
        info
    }

    /// The cross-section panel, painted last so it covers the scale bar and rulers. Returns the
    /// layer under the pointer in it.
    pub(super) fn paint_section(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        state: &LayoutViewState,
        hover: Option<Pos2>,
    ) -> Option<String> {
        let (Some(cache), Some(tech)) = (state.cache.as_ref(), state.tech.as_ref()) else {
            return None;
        };
        let ((a, b), bars) = cache.found.section.as_ref()?;
        self.paint_section_panel(painter, rect, tech, (*a, *b), bars, &state.hidden, hover)
    }

    /// The panel at the bottom of the canvas showing the cut from A to B side on.
    #[allow(clippy::too_many_arguments)]
    fn paint_section_panel(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        tech: &TechMap,
        (a, b): (Pt, Pt),
        bars: &[SectionBar],
        hidden: &std::collections::HashSet<LayerId>,
        hover: Option<Pos2>,
    ) -> Option<String> {
        let height = (rect.height() * SECTION_SHARE).clamp(SECTION_MIN_PX, SECTION_MAX_PX);
        let panel = Rect::from_min_max(
            pos2(rect.left() + 8.0, rect.bottom() - height - 8.0),
            pos2(rect.right() - 8.0, rect.bottom() - 8.0),
        );
        painter.rect_filled(panel, 6.0, self.style.background.gamma_multiply(0.96));
        painter.rect_stroke(
            panel,
            6.0,
            Stroke::new(1.0_f32, self.style.axis),
            StrokeKind::Inside,
        );
        let inner = Rect::from_min_max(panel.min + vec2(44.0, 34.0), panel.max - vec2(12.0, 12.0));
        let dbu = self.layout.dbu_um;
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        painter.text(
            panel.min + vec2(10.0, 6.0),
            Align2::LEFT_TOP,
            format!("Cross-section A to B, {:.2} um", length * dbu),
            FontId::proportional(12.0),
            self.style.text_muted,
        );
        painter.text(
            pos2(panel.right() - 10.0, panel.top() + 6.0),
            Align2::RIGHT_TOP,
            "height in um (illustrative)",
            FontId::proportional(11.0),
            self.style.text_muted,
        );
        let shown: Vec<&SectionBar> = bars.iter().filter(|s| !hidden.contains(&s.layer)).collect();
        if shown.is_empty() || length <= 0.0 || inner.width() <= 0.0 {
            painter.text(
                inner.center(),
                Align2::CENTER_CENTER,
                "No layer with a known height along this line",
                FontId::proportional(12.0),
                self.style.text_muted,
            );
            return None;
        }
        let z_lo = shown.iter().map(|s| s.z_um.0).fold(0.0_f64, f64::min);
        let z_hi = shown
            .iter()
            .map(|s| s.z_um.0 + s.z_um.1)
            .fold(z_lo + 0.1, f64::max);
        #[allow(clippy::cast_possible_truncation)] // screen pixels
        let x = |d: f64| inner.left() + (d / length) as f32 * inner.width();
        #[allow(clippy::cast_possible_truncation)]
        let y = |z: f64| inner.bottom() - ((z - z_lo) / (z_hi - z_lo)) as f32 * inner.height();
        let surface = y(0.0);
        painter.extend(Shape::dashed_line(
            &[pos2(inner.left(), surface), pos2(inner.right(), surface)],
            Stroke::new(1.0_f32, self.style.axis),
            4.0,
            3.0,
        ));
        for (z, text) in [
            (z_lo, format!("{z_lo:.1}")),
            (0.0, "0".to_owned()),
            (z_hi, format!("{z_hi:.1}")),
        ] {
            painter.text(
                pos2(inner.left() - 6.0, y(z)),
                Align2::RIGHT_CENTER,
                text,
                FontId::monospace(10.0),
                self.style.text_muted,
            );
        }
        let mut over = None;
        for bar in shown {
            let r = Rect::from_min_max(
                pos2(x(bar.from), y(bar.z_um.0 + bar.z_um.1)),
                pos2(x(bar.to).max(x(bar.from) + 1.0), y(bar.z_um.0)),
            );
            let [cr, cg, cb] = role_color(tech, bar.layer).unwrap_or([150, 150, 160]);
            let color = Color32::from_rgb(cr, cg, cb);
            painter.rect_filled(r, 0.0, color.gamma_multiply(0.75));
            painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, color), StrokeKind::Inside);
            if hover.is_some_and(|h| r.expand2(Vec2::new(0.0, 1.0)).contains(h)) {
                over = Some(format!(
                    "{}: {:.2} to {:.2} um high",
                    layer_name(self, tech, bar.layer),
                    bar.z_um.0,
                    bar.z_um.0 + bar.z_um.1
                ));
            }
        }
        over
    }
}
