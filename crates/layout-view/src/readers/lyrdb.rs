// SPDX-License-Identifier: GPL-3.0-or-later
//! KLayout marker databases (`.lyrdb`): the result of a DRC run.
//!
//! A database lists the rules that ran (*categories*) and the places that broke them (*items*).
//! Coordinates are micrometres in the cell the item names, which is not always the top cell.

use std::collections::HashMap;

use serde::Serialize;

use crate::LayoutError;
use crate::xml::{Event, XmlReader};

/// Markers kept; a bad layout can produce millions, and nobody reads past the first thousands.
pub const MAX_MARKERS: usize = 200_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkerShape {
    /// A closed outline.
    Polygon(Vec<(f64, f64)>),
    /// Separate lines: one for an edge, two for an edge pair.
    Edges(Vec<[(f64, f64); 2]>),
    /// Text or a number attached to the marker.
    Note(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Marker {
    /// The rule's name, with `.` between nested categories.
    pub rule: String,
    pub cell: String,
    pub shapes: Vec<MarkerShape>,
    pub waived: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MarkerDb {
    pub top_cell: String,
    pub generator: String,
    /// Every rule that ran and its description, in file order.
    pub rules: Vec<(String, String)>,
    pub markers: Vec<Marker>,
    /// All items in the file, also those beyond [`MAX_MARKERS`].
    pub total: usize,
}

/// Read a marker database.
///
/// # Errors
/// [`LayoutError::Malformed`] when the file is not a complete KLayout marker database. A run that
/// was killed half way leaves such a file, and it must not read as "no violations".
pub fn parse_lyrdb(text: &str) -> Result<MarkerDb, LayoutError> {
    let mut xml = XmlReader::new("KLayout .lyrdb", text);
    let mut db = MarkerDb::default();
    match xml.next()? {
        Some(Event::Open(name)) if name == "report-database" => {}
        _ => return Err(xml.error("not a KLayout marker database")),
    }
    let mut counts: HashMap<String, ()> = HashMap::new();
    while let Some(event) = xml.next()? {
        let Event::Open(name) = event else { continue };
        match name.as_str() {
            "top-cell" => db.top_cell = element_text(&mut xml)?,
            "generator" => db.generator = element_text(&mut xml)?,
            "categories" => read_categories(&mut xml, &mut db.rules, &mut counts)?,
            "items" => read_items(&mut xml, &mut db)?,
            _ => skip(&mut xml)?,
        }
    }
    Ok(db)
}

/// The text of the element just opened, up to its closing tag.
fn element_text(xml: &mut XmlReader<'_>) -> Result<String, LayoutError> {
    let mut out = String::new();
    let mut depth = 0usize;
    while let Some(event) = xml.next()? {
        match event {
            Event::Text(t) if depth == 0 => out.push_str(&t),
            Event::Text(_) => {}
            Event::Open(_) => depth += 1,
            Event::Close(_) if depth == 0 => break,
            Event::Close(_) => depth -= 1,
        }
    }
    Ok(out)
}

fn skip(xml: &mut XmlReader<'_>) -> Result<(), LayoutError> {
    element_text(xml).map(|_| ())
}

/// Categories nest. `prefix` holds the names of the open ones.
fn read_categories(
    xml: &mut XmlReader<'_>,
    rules: &mut Vec<(String, String)>,
    seen: &mut HashMap<String, ()>,
) -> Result<(), LayoutError> {
    let mut depth = 0usize;
    let mut path: Vec<String> = Vec::new();
    let mut at: Vec<usize> = Vec::new();
    while let Some(event) = xml.next()? {
        match event {
            Event::Open(name) if name == "category" => {
                path.push(String::new());
                at.push(usize::MAX);
            }
            Event::Close(name) if name == "category" => {
                path.pop();
                at.pop();
            }
            Event::Open(name) if name == "categories" => depth += 1,
            Event::Close(name) if name == "categories" => {
                if depth == 0 {
                    return Ok(());
                }
                depth -= 1;
            }
            Event::Open(name) if name == "name" => {
                let text = element_text(xml)?;
                if let Some(last) = path.last_mut() {
                    *last = text;
                }
                let full = path.join(".");
                if seen.insert(full.clone(), ()).is_none() {
                    if let Some(i) = at.last_mut() {
                        *i = rules.len();
                    }
                    rules.push((full, String::new()));
                }
            }
            Event::Open(name) if name == "description" => {
                let text = element_text(xml)?;
                if let Some(rule) = at.last().and_then(|i| rules.get_mut(*i)) {
                    rule.1 = text;
                }
            }
            Event::Open(_) => skip(xml)?,
            Event::Text(_) | Event::Close(_) => {}
        }
    }
    Ok(())
}

fn read_items(xml: &mut XmlReader<'_>, db: &mut MarkerDb) -> Result<(), LayoutError> {
    let mut item: Option<Marker> = None;
    while let Some(event) = xml.next()? {
        match event {
            Event::Close(name) if name == "items" => return Ok(()),
            Event::Open(name) if name == "item" => {
                item = Some(Marker {
                    rule: String::new(),
                    cell: String::new(),
                    shapes: Vec::new(),
                    waived: false,
                });
            }
            Event::Close(name) if name == "item" => {
                db.total += 1;
                if let Some(m) = item.take()
                    && db.markers.len() < MAX_MARKERS
                {
                    db.markers.push(m);
                }
            }
            Event::Open(name) => {
                let Some(m) = item.as_mut() else {
                    skip(xml)?;
                    continue;
                };
                match name.as_str() {
                    "category" => m.rule = rule_path(&element_text(xml)?),
                    "cell" => m.cell = element_text(xml)?,
                    "tags" => m.waived = element_text(xml)?.contains("waived"),
                    "values" => {} // go on into it
                    "value" => {
                        let text = element_text(xml)?;
                        if let Some(shape) = parse_value(&text) {
                            m.shapes.push(shape);
                        }
                    }
                    _ => skip(xml)?,
                }
            }
            Event::Text(_) | Event::Close(_) => {}
        }
    }
    Ok(())
}

/// An item names its category as `'a.1'.b`: quoted where a name itself contains a dot.
fn rule_path(text: &str) -> String {
    text.trim().replace('\'', "")
}

/// One value, such as `polygon: (0,0;0,1;1,1)` or `edge-pair: (0,0;0,1)|(2,0;2,1)`.
fn parse_value(text: &str) -> Option<MarkerShape> {
    let text = text.trim();
    // `[name] kind: data`
    let body = match text.strip_prefix('[') {
        Some(rest) => rest.split_once(']').map_or(text, |(_, b)| b.trim()),
        None => text,
    };
    let (kind, data) = body.split_once(':')?;
    let note = || MarkerShape::Note(data.trim().trim_matches('\'').to_owned());
    Some(match kind.trim() {
        "polygon" | "box" => {
            let points = data
                .split(['(', ')', '/'])
                .map(points_of)
                .find(|p| p.len() >= 2);
            match points.as_deref() {
                Some(&[(x0, y0), (x1, y1)]) => {
                    MarkerShape::Polygon(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
                }
                Some(p) => MarkerShape::Polygon(p.to_vec()),
                None => note(),
            }
        }
        "edge" | "edge-pair" | "path" => {
            let mut edges = Vec::new();
            for group in data.split(['(', ')']) {
                for w in points_of(group).windows(2) {
                    if let [a, b] = w {
                        edges.push([*a, *b]);
                    }
                }
            }
            if edges.is_empty() {
                note()
            } else {
                MarkerShape::Edges(edges)
            }
        }
        _ => note(),
    })
}

fn points_of(group: &str) -> Vec<(f64, f64)> {
    group
        .split(';')
        .filter_map(|p| {
            let (x, y) = p.split_once(',')?;
            let x: f64 = x.trim().parse().ok()?;
            let y: f64 = y.split_whitespace().next()?.parse().ok()?;
            (x.is_finite() && y.is_finite()).then_some((x, y))
        })
        .collect()
}
