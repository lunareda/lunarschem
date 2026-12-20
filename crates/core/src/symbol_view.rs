// SPDX-License-Identifier: GPL-3.0-or-later
//! Display-only views of symbols (ADR 0033): a large pinless helper block such as a PDK corner
//! selector is shown as a small badge around its text. The symbol itself, and so its netlist and
//! files, never changes.

use crate::document::Symbol;
use crate::geometry::{Point, Rotation};
use crate::graphics::{LayerRole, Rect, Text};
use crate::props::{Properties, parse_template_props};
use crate::text_metrics::{measure_text_height, measure_text_width, text_font_size};

/// Space between the badge frame and its text, in world units.
const BADGE_PADDING: f64 = 4.0;
/// Characters kept for an `@attribute`, so a longer value than the default still fits.
const MIN_VALUE_CHARS: usize = 6;
/// Longest template text measured (a hostile file cannot make this loop long).
const MAX_TEXT_CHARS: usize = 512;

/// Axis-aligned box in symbol coordinates.
#[derive(Debug, Clone, Copy)]
struct Extent {
    min: Point,
    max: Point,
}

impl Extent {
    fn of(p: Point) -> Option<Self> {
        p.is_finite().then_some(Self { min: p, max: p })
    }

    fn include(self, p: Point) -> Self {
        if !p.is_finite() {
            return self;
        }
        Self {
            min: Point::new(self.min.x.min(p.x), self.min.y.min(p.y)),
            max: Point::new(self.max.x.max(p.x), self.max.y.max(p.y)),
        }
    }

    fn area(self) -> f64 {
        (self.max.x - self.min.x) * (self.max.y - self.min.y)
    }
}

fn include_opt(acc: Option<Extent>, p: Point) -> Option<Extent> {
    match acc {
        Some(e) => Some(e.include(p)),
        None => Extent::of(p),
    }
}

/// Build the compact badge of `sym`, or `None` when it is not a helper block or a badge would
/// not save room.
///
/// A helper block is `type=netlist_commands` with no pins, no `@value` text (such blocks show
/// their code on purpose) and only unrotated visible texts. The badge keeps every property and
/// every text in place and order (labels are addressed by index), and draws one rectangle
/// around the visible texts instead of the body. It is used only when it covers less than half
/// the body's area.
#[must_use]
pub fn compact_view(sym: &Symbol) -> Option<Symbol> {
    if sym.props.get("type").map(str::trim) != Some("netlist_commands") || !sym.pins.is_empty() {
        return None;
    }
    let body = body_extent(sym)?;
    let defaults = sym
        .props
        .get("template")
        .map(parse_template_props)
        .unwrap_or_default();
    let mut frame: Option<Extent> = None;
    for text in &sym.graphics.texts {
        if is_hidden(&text.props) {
            continue;
        }
        if text.text.contains("@value") || text.rot != Rotation::Deg0 || text.flip {
            return None;
        }
        if text.props.get("hcenter").is_some() || text.props.get("vcenter").is_some() {
            return None;
        }
        let (w, h) = text_size(text, &defaults);
        frame = include_opt(frame, text.pos);
        frame = include_opt(frame, Point::new(text.pos.x + w, text.pos.y + h));
    }
    let frame = frame?;
    let frame = Extent {
        min: Point::new(frame.min.x - BADGE_PADDING, frame.min.y - BADGE_PADDING),
        max: Point::new(frame.max.x + BADGE_PADDING, frame.max.y + BADGE_PADDING),
    };
    if !(frame.area() > 0.0 && frame.area() * 2.0 < body.area()) {
        return None;
    }
    let body_layer = sym
        .graphics
        .lines
        .first()
        .map(|l| l.layer)
        .or_else(|| sym.graphics.rects.first().map(|r| r.layer))
        .unwrap_or(LayerRole::SymbolBody);
    let mut badge = sym.clone();
    badge.graphics.lines.clear();
    badge.graphics.arcs.clear();
    badge.graphics.polygons.clear();
    badge.graphics.rects = vec![Rect {
        layer: body_layer,
        a: frame.min,
        b: frame.max,
        props: Properties::new(),
    }];
    Some(badge)
}

/// The box of the body shapes (lines, rectangles, arcs, polygons), texts left out.
fn body_extent(sym: &Symbol) -> Option<Extent> {
    let g = &sym.graphics;
    let mut acc = None;
    for l in &g.lines {
        acc = include_opt(acc, l.a);
        acc = include_opt(acc, l.b);
    }
    for r in &g.rects {
        acc = include_opt(acc, r.a);
        acc = include_opt(acc, r.b);
    }
    for a in &g.arcs {
        if a.radius.is_finite() && a.radius >= 0.0 {
            let r = a.radius;
            acc = include_opt(acc, Point::new(a.center.x - r, a.center.y - r));
            acc = include_opt(acc, Point::new(a.center.x + r, a.center.y + r));
        }
    }
    for p in &g.polygons {
        for &pt in &p.points {
            acc = include_opt(acc, pt);
        }
    }
    acc
}

/// Width and height of a text template, with each `@attribute` taken as its template default
/// and at least [`MIN_VALUE_CHARS`] wide.
fn text_size(text: &Text, defaults: &Properties) -> (f64, f64) {
    let font = text_font_size(text.xscale, text.yscale);
    let shown = expand_for_measure(&text.text, defaults);
    (
        measure_text_width(&shown, font),
        measure_text_height(&shown, font),
    )
}

fn expand_for_measure(template: &str, defaults: &Properties) -> String {
    let mut out = String::new();
    let mut chars = template.chars().take(MAX_TEXT_CHARS).peekable();
    while let Some(c) = chars.next() {
        if c != '@' {
            out.push(c);
            continue;
        }
        let mut key = String::new();
        while let Some(&n) = chars.peek() {
            if n.is_ascii_alphanumeric() || n == '_' {
                key.push(n);
                chars.next();
            } else {
                break;
            }
        }
        let value = defaults.get(&key).unwrap_or("");
        out.push_str(value);
        let len = value.chars().count();
        if len < MIN_VALUE_CHARS {
            out.extend(std::iter::repeat_n(' ', MIN_VALUE_CHARS - len));
        }
    }
    out
}

fn is_hidden(props: &Properties) -> bool {
    props
        .get("hide")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}
