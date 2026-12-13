// SPDX-License-Identifier: GPL-3.0-or-later
//! Magic `.mag` reader.
//!
//! Each `.mag` file holds one cell as lines of text: `<< layer >>` starts a layer, `rect` and `tri`
//! draw on it, `use` places another cell from another file. Units are *lambda*, a length set by the
//! technology; `magscale 1 2` means the numbers in this file are halves of it.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::LayoutError;
use crate::model::{
    ArraySpec, Cell, CellRef, Layer, LayerId, Layout, Point, Shape, ShapeKind, Transform,
};

/// Largest single `.mag` file (256 MiB) and most cells loaded for one layout.
pub const MAX_MAG_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_MAG_CELLS: usize = 100_000;

/// One parsed `.mag` file. Layers are kept by name until the cells are put together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MagCell {
    pub tech: String,
    /// Units of this file per lambda are `scale.1 / scale.0`.
    pub scale: (i32, i32),
    shapes: Vec<(String, ShapeKind)>,
    pub uses: Vec<MagUse>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MagUse {
    pub cell: String,
    pub id: String,
    /// Folder given in the file, when the cell is not on the search path.
    pub path: Option<String>,
    transform: [i32; 6],
    /// Column and row counts and steps, in the used cell's own coordinates.
    array: Option<[i32; 4]>,
}

/// Read one `.mag` file.
///
/// # Errors
/// [`LayoutError::Malformed`], with the line number, for a broken or unfinished file.
pub fn parse_mag(text: &str) -> Result<MagCell, LayoutError> {
    if text.len() > MAX_MAG_BYTES {
        return Err(LayoutError::LimitExceeded(format!(
            ".mag file is larger than {MAX_MAG_BYTES} bytes"
        )));
    }
    let mut lines = text.lines().enumerate();
    if lines.next().map(|(_, l)| l.trim()) != Some("magic") {
        return Err(bad(0, "not a Magic file: the first line is not `magic`"));
    }
    let mut cell = MagCell {
        scale: (1, 1),
        ..MagCell::default()
    };
    let mut section = String::new();
    let mut ended = false;
    for (i, line) in lines {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix("<<").and_then(|l| l.strip_suffix(">>")) {
            name.trim().clone_into(&mut section);
            if section == "end" {
                ended = true;
                break;
            }
            continue;
        }
        read_line(&mut cell, &section, line).map_err(|m| bad(i, &m))?;
    }
    if !ended {
        return Err(bad(text.lines().count(), "file ends before `<< end >>`"));
    }
    Ok(cell)
}

fn bad(line: usize, message: &str) -> LayoutError {
    LayoutError::Malformed {
        format: "Magic .mag",
        offset: line + 1,
        message: message.to_owned(),
    }
}

fn read_line(cell: &mut MagCell, section: &str, line: &str) -> Result<(), String> {
    let mut words = line.split_whitespace();
    let keyword = words.next().unwrap_or("");
    let rest: Vec<&str> = words.collect();
    let nums = |from: usize, n: usize| -> Result<Vec<i32>, String> {
        rest.iter()
            .skip(from)
            .take(n)
            .map(|w| {
                w.parse()
                    .map_err(|_| format!("`{w}` is not a whole number"))
            })
            .collect::<Result<Vec<i32>, String>>()
            .and_then(|v| {
                if v.len() == n {
                    Ok(v)
                } else {
                    Err(format!("`{keyword}` needs {n} numbers"))
                }
            })
    };
    match keyword {
        "tech" => cell.tech = rest.first().copied().unwrap_or("").to_owned(),
        "magscale" => {
            let &[n, d] = nums(0, 2)?.as_slice() else {
                return Err("bad magscale".into());
            };
            if n <= 0 || d <= 0 {
                return Err("magscale must be positive".into());
            }
            cell.scale = (n, d);
        }
        // `checkpaint` marks what DRC has still to look at; it is not part of the drawing.
        "rect" if section != "checkpaint" => {
            if let &[x0, y0, x1, y1] = nums(0, 4)?.as_slice() {
                let (a, b) = (Point { x: x0, y: y0 }, Point { x: x1, y: y1 });
                cell.shapes
                    .push((section.to_owned(), ShapeKind::Rect(a, b)));
            }
        }
        "tri" if section != "checkpaint" => {
            if let &[x0, y0, x1, y1] = nums(0, 4)?.as_slice() {
                let (sw, se) = (Point { x: x0, y: y0 }, Point { x: x1, y: y0 });
                let (nw, ne) = (Point { x: x0, y: y1 }, Point { x: x1, y: y1 });
                // The letters name the corner that is filled; north and west are the default.
                let flags = rest.get(4).copied().unwrap_or("");
                let points = match (flags.contains('s'), flags.contains('e')) {
                    (false, false) => vec![sw, nw, ne],
                    (false, true) => vec![nw, ne, se],
                    (true, false) => vec![sw, nw, se],
                    (true, true) => vec![sw, ne, se],
                };
                cell.shapes
                    .push((section.to_owned(), ShapeKind::Polygon(points)));
            }
        }
        "rlabel" | "flabel" => read_label(cell, keyword, &rest)?,
        "use" => {
            let name = rest.first().ok_or("`use` without a cell name")?;
            cell.uses.push(MagUse {
                cell: (*name).to_owned(),
                id: rest.get(1).copied().unwrap_or("").to_owned(),
                path: rest.get(2).map(|s| (*s).to_owned()),
                transform: [1, 0, 0, 0, 1, 0],
                array: None,
            });
        }
        "transform" => {
            let n = nums(0, 6)?;
            let u = cell.uses.last_mut().ok_or("`transform` before `use`")?;
            u.transform = n.try_into().map_err(|_| "bad transform")?;
        }
        "array" => {
            let &[xlo, xhi, xsep, ylo, yhi, ysep] = nums(0, 6)?.as_slice() else {
                return Err("bad array".into());
            };
            let u = cell.uses.last_mut().ok_or("`array` before `use`")?;
            let count = |lo: i32, hi: i32| hi.abs_diff(lo).saturating_add(1);
            let cols = i32::try_from(count(xlo, xhi)).map_err(|_| "array is too large")?;
            let rows = i32::try_from(count(ylo, yhi)).map_err(|_| "array is too large")?;
            u.array = Some([cols, xsep, rows, ysep]);
        }
        // Timestamps, boxes, ports and properties do not change the drawing. Unknown words are
        // skipped too: Magic has added several over the years.
        _ => {}
    }
    Ok(())
}

/// `rlabel layer [s] x0 y0 x1 y1 position text`, and `flabel` with five more font fields.
fn read_label(cell: &mut MagCell, keyword: &str, rest: &[&str]) -> Result<(), String> {
    let layer = rest.first().ok_or("label without a layer")?;
    let start = if rest.get(1).is_some_and(|w| w.parse::<i32>().is_err()) {
        2
    } else {
        1
    };
    let mut xy = [0i64; 4];
    for (i, v) in xy.iter_mut().enumerate() {
        *v = rest
            .get(start + i)
            .and_then(|w| w.parse::<i32>().ok())
            .map(i64::from)
            .ok_or("label without a position")?;
    }
    let text_at = start + 4 + if keyword == "flabel" { 6 } else { 1 };
    let text = rest.get(text_at..).unwrap_or(&[]).join(" ");
    let mid = |a: i64, b: i64| i32::try_from((a + b).div_euclid(2)).unwrap_or(0);
    let [x0, y0, x1, y1] = xy;
    let at = Point {
        x: mid(x0, x1),
        y: mid(y0, y1),
    };
    cell.shapes
        .push(((*layer).to_owned(), ShapeKind::Text { at, text }));
    Ok(())
}

/// Read `top` and every cell below it.
///
/// `fetch` returns the text of a cell's file, or `None` when there is none; it gets the folder the
/// parent names, if any. `lambda_um` is the technology's lambda in micrometres.
///
/// # Errors
/// When the top cell is missing or broken, or a limit is exceeded. Missing or broken cells further
/// down are warnings.
pub fn load_mag(
    top: &str,
    lambda_um: f64,
    fetch: &mut dyn FnMut(&str, Option<&str>) -> Option<String>,
) -> Result<Layout, LayoutError> {
    if !lambda_um.is_finite() || lambda_um <= 0.0 {
        return Err(LayoutError::LimitExceeded(
            "lambda must be a positive number".to_owned(),
        ));
    }
    let mut layout = Layout {
        name: top.to_owned(),
        ..Layout::default()
    };
    let mut parsed: Vec<(String, MagCell)> = Vec::new();
    let mut asked: HashSet<String> = HashSet::from([top.to_owned()]);
    let mut queue: VecDeque<(String, Option<String>)> = VecDeque::from([(top.to_owned(), None)]);
    while let Some((name, path)) = queue.pop_front() {
        if parsed.len() >= MAX_MAG_CELLS {
            return Err(LayoutError::LimitExceeded(format!(
                "more than {MAX_MAG_CELLS} cells"
            )));
        }
        let cell = match fetch(&name, path.as_deref()).map(|t| parse_mag(&t)) {
            Some(Ok(cell)) => cell,
            Some(Err(e)) if name == top => return Err(e),
            None if name == top => {
                return Err(LayoutError::NotFound(format!("no file for cell `{top}`")));
            }
            Some(Err(e)) => {
                layout.warn(format!("cell `{name}` could not be read: {e}"));
                continue;
            }
            None => {
                layout.warn(format!("cell `{name}` is used but its file was not found"));
                continue;
            }
        };
        for u in &cell.uses {
            if asked.insert(u.cell.clone()) {
                queue.push_back((u.cell.clone(), u.path.clone()));
            }
        }
        parsed.push((name, cell));
    }

    // Files can use different scales. Give the layout the finest unit that fits them all.
    let finest = parsed
        .iter()
        .try_fold(1i64, |acc, (_, c)| {
            let d = i64::from(c.scale.1);
            let l = acc / gcd(acc, d) * d;
            (l <= 10_000).then_some(l)
        })
        .ok_or_else(|| LayoutError::LimitExceeded("cells use too many different scales".into()))?;
    #[allow(clippy::cast_precision_loss)] // at most 10,000
    let dbu = lambda_um / finest as f64;
    layout.dbu_um = dbu;
    let mut ids: HashMap<String, LayerId> = HashMap::new();
    for (name, cell) in parsed {
        let k = finest / i64::from(cell.scale.1) * i64::from(cell.scale.0);
        let cell = convert(name, cell, k, &mut layout, &mut ids)?;
        layout.add_cell(cell);
    }
    Ok(layout)
}

const fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Multiply a cell's numbers by `k` and replace its layer names by ids.
fn convert(
    name: String,
    cell: MagCell,
    k: i64,
    layout: &mut Layout,
    ids: &mut HashMap<String, LayerId>,
) -> Result<Cell, LayoutError> {
    let too_big = || {
        LayoutError::LimitExceeded(format!(
            "cell `{name}` has coordinates outside 32-bit range"
        ))
    };
    let mul = |v: i32| i32::try_from(i64::from(v) * k).map_err(|_| too_big());
    let point = |p: Point| -> Result<Point, LayoutError> {
        Ok(Point {
            x: mul(p.x)?,
            y: mul(p.y)?,
        })
    };
    let mut shapes = Vec::with_capacity(cell.shapes.len());
    for (layer, kind) in cell.shapes {
        let id = *ids.entry(layer).or_insert_with_key(|n| {
            layout.intern_layer(Layer {
                gds: None,
                name: n.clone(),
            })
        });
        let kind = match kind {
            ShapeKind::Rect(a, b) => ShapeKind::Rect(point(a)?, point(b)?),
            ShapeKind::Polygon(p) => {
                ShapeKind::Polygon(p.into_iter().map(point).collect::<Result<_, _>>()?)
            }
            ShapeKind::Text { at, text } => ShapeKind::Text {
                at: point(at)?,
                text,
            },
            path @ ShapeKind::Path { .. } => path, // `.mag` has no paths
        };
        shapes.push(Shape { layer: id, kind });
    }
    let mut refs = Vec::with_capacity(cell.uses.len());
    for u in cell.uses {
        let [a, b, c, d, e, f] = u.transform;
        let transform = Transform {
            a: f64::from(a),
            b: f64::from(b),
            c: f64::from(mul(c)?),
            d: f64::from(d),
            e: f64::from(e),
            f: f64::from(mul(f)?),
        };
        let array = match u.array {
            None => ArraySpec::single(),
            Some([cols, xsep, rows, ysep]) => {
                let (dx, dy) = (f64::from(mul(xsep)?), f64::from(mul(ysep)?));
                ArraySpec {
                    cols: cols.unsigned_abs(),
                    rows: rows.unsigned_abs(),
                    // Magic counts the steps before turning the cell; the model after.
                    col_step: (transform.a * dx, transform.d * dx),
                    row_step: (transform.b * dy, transform.e * dy),
                }
            }
        };
        refs.push(CellRef {
            cell: u.cell,
            name: (!u.id.is_empty()).then_some(u.id),
            transform,
            array,
        });
    }
    Ok(Cell { name, shapes, refs })
}
