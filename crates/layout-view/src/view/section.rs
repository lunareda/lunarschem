// SPDX-License-Identifier: GPL-3.0-or-later
//! A cross-section: what a vertical cut along a line through the layout meets, layer by layer,
//! each at the height its technology profile gives ([`crate::tech::LayerTech::z_um`]).

use std::collections::BTreeMap;

use serde::Serialize;

use crate::display::{DisplayItem, DisplayList};
use crate::geom::segment_spans;
use crate::model::{BBox, LayerId};
use crate::query::SpatialIndex;
use crate::tech::TechMap;

/// Most bars one section returns.
pub const MAX_BARS: usize = 20_000;

/// A layer met along the cut, `from` and `to` in database units from the start of the line.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SectionBar {
    pub layer: LayerId,
    pub from: f64,
    pub to: f64,
    /// Bottom and height in micrometres.
    pub z_um: (f64, f64),
}

/// Everything with a height along the line `a` to `b`, bars of one layer merged where they
/// meet, sorted bottom to top.
#[must_use]
pub fn cross_section(
    list: &DisplayList,
    index: &SpatialIndex,
    tech: &TechMap,
    a: (f64, f64),
    b: (f64, f64),
) -> Vec<SectionBar> {
    let length = (b.0 - a.0).hypot(b.1 - a.1);
    if !length.is_finite() || length <= 0.0 {
        return Vec::new();
    }
    let reach = BBox::point(a.0, a.1).union(BBox::point(b.0, b.1));
    let mut near = Vec::new();
    index.query_bbox(&reach, &mut near);
    let mut spans: BTreeMap<LayerId, Vec<(f64, f64)>> = BTreeMap::new();
    for &i in &near {
        let Some(DisplayItem::Polygon { layer, points }) = list.items.get(i) else {
            continue;
        };
        if tech.get(*layer).z_um.is_none() {
            continue;
        }
        spans
            .entry(*layer)
            .or_default()
            .extend(segment_spans(a, b, points));
    }
    let mut bars = Vec::new();
    for (layer, mut list) in spans {
        let Some(z_um) = tech.get(layer).z_um else {
            continue;
        };
        list.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (t0, t1) in list {
            match merged.last_mut() {
                Some(last) if t0 <= last.1 + 1e-9 => last.1 = last.1.max(t1),
                _ => merged.push((t0, t1)),
            }
        }
        for (t0, t1) in merged {
            if bars.len() >= MAX_BARS {
                break;
            }
            bars.push(SectionBar {
                layer,
                from: t0 * length,
                to: t1 * length,
                z_um,
            });
        }
    }
    bars.sort_by(|x, y| x.z_um.0.total_cmp(&y.z_um.0));
    bars
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Layer, Layout};

    #[test]
    fn a_cut_meets_each_layer_where_it_crosses_and_at_its_height() {
        let mut layout = Layout::default();
        let mut add = |n, d| {
            layout.intern_layer(Layer {
                gds: Some((n, d)),
                name: format!("{n}/{d}"),
            })
        };
        let (met1, via, met2) = (add(68, 20), add(68, 44), add(69, 20));
        let marker = add(81, 4);
        let _ = add(67, 20);
        let tech = TechMap::new(&layout, &[]);
        let rect = |layer, x0: f64, x1: f64| DisplayItem::Polygon {
            layer,
            points: vec![(x0, -5.0), (x1, -5.0), (x1, 5.0), (x0, 5.0)],
        };
        let list = DisplayList {
            items: vec![
                rect(met1, 0.0, 40.0),
                rect(met1, 40.0, 60.0), // abuts: one bar
                rect(via, 50.0, 55.0),
                rect(met2, 45.0, 200.0),  // runs past the end of the cut
                rect(marker, 0.0, 100.0), // no height: not shown
            ],
            ..DisplayList::default()
        };
        let index = SpatialIndex::for_display(&list);
        let bars = cross_section(&list, &index, &tech, (-10.0, 0.0), (90.0, 0.0));
        let near = |x: f64, y: f64| (x - y).abs() < 1e-9;
        let of = |l| bars.iter().filter(|b| b.layer == l).collect::<Vec<_>>();
        assert_eq!(bars.len(), 3);
        assert!(
            of(met1)
                .first()
                .is_some_and(|b| near(b.from, 10.0) && near(b.to, 70.0))
        );
        assert!(
            of(via)
                .first()
                .is_some_and(|b| near(b.from, 60.0) && near(b.to, 65.0))
        );
        assert!(
            of(met2)
                .first()
                .is_some_and(|b| near(b.from, 55.0) && near(b.to, 100.0))
        );
        assert!(
            bars.windows(2).all(|w| w[0].z_um.0 <= w[1].z_um.0),
            "bottom to top"
        );
        assert!(of(marker).is_empty());
    }
}
