// SPDX-License-Identifier: GPL-3.0-or-later
//! Placement help for callers that cannot see the drawing, such as an AI model:
//! pin references (`"R1:2"`) that resolve to exact pin positions, and automatic
//! placement that puts a new part in free space instead of on top of another one.

use lunarschem_core::{
    Instance, Point, Rotation, Schematic, SymbolResolver, resolve_instance_symbol,
    transform_symbol_point,
};
use lunarschem_render::{BoundingBox, HasBounds, instance_world_bounds, symbol_body_bounds};
use serde_json::{Value, json};

use crate::EngineError;

/// Clear space kept around every part when placing automatically, in schematic units.
const PLACEMENT_MARGIN: f64 = 20.0;

/// How many rings of candidate spots automatic placement tries before giving up
/// and placing to the right of everything.
const PLACEMENT_RINGS: usize = 12;

/// World position of one pin, found from a reference like `"R1:2"` or `"M1:G"`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PinLocation {
    pub instance_name: String,
    pub pin_name: String,
    pub pos: Point,
}

/// Split `"R1:2"` into instance name and pin part. The last colon separates them,
/// so instance names that themselves contain a colon still work. That of a range (`U1:d[3:0]`)
/// does not count.
fn split_pin_ref(reference: &str) -> Option<(&str, &str)> {
    let reference = reference.trim();
    let range = reference.ends_with(']').then(|| reference.rfind('['));
    let before = reference.get(..range.flatten().unwrap_or(reference.len()))?;
    let (inst, pin) = reference.split_at_checked(before.rfind(':')?)?;
    let pin = pin.strip_prefix(':')?;
    let inst = inst.trim();
    let pin = pin.trim();
    (!inst.is_empty() && !pin.is_empty()).then_some((inst, pin))
}

/// Find the world position of a pin from its reference.
///
/// The pin part matches a pin name first (case-insensitive), then a 1-based pin
/// number, because models write both `"R1:P"` and `"R1:1"`.
pub(crate) fn resolve_pin_ref(
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
    reference: &str,
) -> Result<PinLocation, EngineError> {
    let (inst_name, pin_part) = split_pin_ref(reference).ok_or_else(|| {
        EngineError::InvalidParams(format!(
            "pin reference `{reference}` must look like `R1:2` (instance name, colon, pin name or number)"
        ))
    })?;
    let inst = sch
        .instances
        .iter()
        .find(|inst| {
            inst.instance_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(inst_name))
        })
        .ok_or_else(|| {
            EngineError::InvalidParams(format!(
                "pin reference `{reference}`: no instance named `{inst_name}` (call doc.instances to list them)"
            ))
        })?;
    let symbol = resolve_instance_symbol(inst, resolver).ok_or_else(|| {
        EngineError::InvalidParams(format!(
            "pin reference `{reference}`: the symbol `{}` is not loaded",
            inst.symbol
        ))
    })?;
    let by_name = symbol
        .pins
        .iter()
        .find(|pin| pin.name.eq_ignore_ascii_case(pin_part));
    let pin = by_name
        .or_else(|| {
            pin_part
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|idx| symbol.pins.get(idx))
        })
        .ok_or_else(|| {
            let names: Vec<&str> = symbol.pins.iter().map(|p| p.name.as_str()).collect();
            EngineError::InvalidParams(format!(
                "pin reference `{reference}`: `{inst_name}` has no pin `{pin_part}` (its pins are {})",
                names.join(", ")
            ))
        })?;
    Ok(PinLocation {
        instance_name: inst.instance_name().unwrap_or(inst_name).to_owned(),
        pin_name: pin.name.clone(),
        pos: transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip),
    })
}

/// A wire endpoint as written by the caller: plain coordinates or a pin reference.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum EndpointSpec {
    Point,
    Pin(String),
}

/// Recognise a pin reference in an endpoint value: `"R1:2"` or `{ "pin": "R1:2" }`.
/// Anything else is treated as a point and parsed by the usual point parser.
pub(crate) fn endpoint_spec(value: Option<&Value>) -> EndpointSpec {
    match value {
        Some(Value::String(text)) => EndpointSpec::Pin(text.clone()),
        Some(Value::Object(obj)) => obj
            .get("pin")
            .and_then(Value::as_str)
            .map_or(EndpointSpec::Point, |pin| EndpointSpec::Pin(pin.to_owned())),
        _ => EndpointSpec::Point,
    }
}

/// Bounds of everything drawn on a sheet that a new part must keep clear of.
pub(crate) fn drawing_bounds(
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
) -> Option<BoundingBox> {
    let boxes = occupied_boxes(sch, resolver).into_iter();
    boxes.reduce(BoundingBox::union)
}

/// The spot nearest to `around` where `area`, given relative to its origin, covers nothing.
pub(crate) fn free_spot(
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
    area: &BoundingBox,
    around: Point,
    grid: f64,
) -> Point {
    let occupied = occupied_boxes(sch, resolver);
    let fits = |origin: &Point| {
        let candidate = shifted(area, *origin).pad(PLACEMENT_MARGIN / 2.0);
        !occupied.iter().any(|b| b.intersects(&candidate))
    };
    let center = area.center();
    let step = PLACEMENT_MARGIN * 2.0;
    let rings = i32::try_from(PLACEMENT_RINGS).unwrap_or(i32::MAX);
    for ring in 0..=rings {
        let side = (-ring..=ring).flat_map(|x| (-ring..=ring).map(move |y| (x, y)));
        let mut spots: Vec<Point> = side
            .filter(|(x, y)| x.abs().max(y.abs()) == ring)
            .map(|(x, y)| Point {
                x: snap_to(around.x - center.x + f64::from(x) * step, grid),
                y: snap_to(around.y - center.y + f64::from(y) * step, grid),
            })
            .filter(fits)
            .collect();
        let far = |p: &Point| (p.x + center.x - around.x).hypot(p.y + center.y - around.y);
        spots.sort_by(|a, b| far(a).total_cmp(&far(b)));
        if let Some(spot) = spots.first() {
            return *spot;
        }
    }
    let all = occupied.into_iter().reduce(BoundingBox::union);
    let right = all.map_or(around.x, |b| b.max.x + step);
    Point {
        x: snap_to(right - area.min.x, grid),
        y: snap_to(around.y - center.y, grid),
    }
}

/// The bounds of a label with its text, which goes on from the pin over the body.
fn with_net_name(inst: &Instance, mut bounds: BoundingBox) -> BoundingBox {
    const LETTER: f64 = 6.0;
    let Some(name) = inst.props.get("lab") else {
        return bounds;
    };
    #[allow(clippy::cast_precision_loss)] // the length of a name
    let length = LETTER * name.chars().count() as f64;
    let (x, y) = (
        bounds.center().x - inst.pos.x,
        bounds.center().y - inst.pos.y,
    );
    match (x.abs() >= y.abs(), x >= 0.0, y >= 0.0) {
        (true, true, _) => bounds.max.x += length,
        (true, false, _) => bounds.min.x -= length,
        (false, _, true) => bounds.max.y += length,
        (false, _, false) => bounds.min.y -= length,
    }
    bounds
}

/// World bounds of every placed instance, used to keep new parts clear of them.
fn occupied_boxes(sch: &Schematic, resolver: &dyn SymbolResolver) -> Vec<BoundingBox> {
    let mut boxes: Vec<BoundingBox> = sch
        .instances
        .iter()
        .filter_map(|inst| {
            let bounds = instance_world_bounds(inst, resolver)?;
            Some(with_net_name(inst, bounds))
        })
        .collect();
    boxes.extend(sch.wires.iter().filter_map(HasBounds::bounds));
    boxes
}

/// Bounds of a symbol about to be placed, relative to its own origin.
fn new_part_box(
    symbol: Option<&lunarschem_core::Symbol>,
    rot: Rotation,
    flip: bool,
) -> BoundingBox {
    let fallback = BoundingBox {
        min: Point { x: -10.0, y: -10.0 },
        max: Point { x: 10.0, y: 10.0 },
    };
    symbol
        .and_then(|sym| {
            let pins = BoundingBox::from_points_iter(sym.pins.iter().map(|p| p.pos));
            BoundingBox::union_opt(symbol_body_bounds(sym), pins)
        })
        .and_then(|b| b.transform(Point { x: 0.0, y: 0.0 }, rot, flip))
        .unwrap_or(fallback)
}

fn snap_to(value: f64, grid: f64) -> f64 {
    if grid > 0.0 {
        (value / grid).round() * grid
    } else {
        value
    }
}

fn shifted(b: &BoundingBox, origin: Point) -> BoundingBox {
    BoundingBox {
        min: Point {
            x: b.min.x + origin.x,
            y: b.min.y + origin.y,
        },
        max: Point {
            x: b.max.x + origin.x,
            y: b.max.y + origin.y,
        },
    }
}

/// Choose an origin for a new part so that it overlaps nothing already drawn.
///
/// With `near`, candidates start beside that instance (right, below, left, above)
/// and move outwards ring by ring; without it, the part goes to the right of the
/// drawing, lined up with its top. Every candidate is snapped to `grid`.
pub(crate) fn auto_place(
    sch: &Schematic,
    resolver: &dyn SymbolResolver,
    symbol: Option<&lunarschem_core::Symbol>,
    rot: Rotation,
    flip: bool,
    near: Option<&str>,
    grid: f64,
) -> Result<Point, EngineError> {
    let part = new_part_box(symbol, rot, flip);
    let occupied = occupied_boxes(sch, resolver);
    let fits = |origin: Point| {
        let candidate = shifted(&part, origin).pad(PLACEMENT_MARGIN / 2.0);
        !occupied
            .iter()
            .any(|b| b.pad(PLACEMENT_MARGIN / 2.0).intersects(&candidate))
    };
    let snapped = |x: f64, y: f64| Point {
        x: snap_to(x, grid),
        y: snap_to(y, grid),
    };

    let anchor_box = match near {
        Some(name) => {
            let inst: &Instance = sch
                .instances
                .iter()
                .find(|inst| {
                    inst.instance_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case(name))
                })
                .ok_or_else(|| {
                    EngineError::InvalidParams(format!(
                        "`near`: no instance named `{name}` (call doc.instances to list them)"
                    ))
                })?;
            instance_world_bounds(inst, resolver)
        }
        None => None,
    };

    if let Some(anchor) = anchor_box {
        let step_x = part.width() + PLACEMENT_MARGIN;
        let step_y = part.height() + PLACEMENT_MARGIN;
        let center = anchor.center();
        for ring in 0..PLACEMENT_RINGS {
            #[allow(clippy::cast_precision_loss)]
            let extra = ring as f64;
            let candidates = [
                // Right: the new part's left edge sits a margin past the anchor's right edge.
                snapped(
                    anchor.max.x + PLACEMENT_MARGIN - part.min.x + extra * step_x,
                    center.y - part.center().y,
                ),
                // Below.
                snapped(
                    center.x - part.center().x,
                    anchor.max.y + PLACEMENT_MARGIN - part.min.y + extra * step_y,
                ),
                // Left.
                snapped(
                    anchor.min.x - PLACEMENT_MARGIN - part.max.x - extra * step_x,
                    center.y - part.center().y,
                ),
                // Above.
                snapped(
                    center.x - part.center().x,
                    anchor.min.y - PLACEMENT_MARGIN - part.max.y - extra * step_y,
                ),
            ];
            if let Some(origin) = candidates.into_iter().find(|&p| fits(p)) {
                return Ok(origin);
            }
        }
    }

    let drawing = occupied.iter().copied().reduce(BoundingBox::union);
    let Some(drawing) = drawing else {
        return Ok(snapped(0.0, 0.0));
    };
    // To the right of everything, lined up with the top; then step down if needed.
    let x = drawing.max.x + PLACEMENT_MARGIN * 2.0 - part.min.x;
    let step_y = part.height() + PLACEMENT_MARGIN;
    for ring in 0..PLACEMENT_RINGS {
        #[allow(clippy::cast_precision_loss)]
        let y = drawing.min.y - part.min.y + ring as f64 * step_y;
        let origin = snapped(x, y);
        if fits(origin) {
            return Ok(origin);
        }
    }
    Ok(snapped(
        x + part.width() + PLACEMENT_MARGIN,
        drawing.min.y - part.min.y,
    ))
}

/// The geometry `doc.instances` reports for one instance: origin, rotation,
/// flip, world bounds and every pin's world position, so a caller that cannot
/// see the drawing can still connect wires to pins.
pub(crate) fn instance_geometry(inst: &Instance, resolver: &dyn SymbolResolver) -> Value {
    let pins: Vec<Value> = resolve_instance_symbol(inst, resolver)
        .map(|sym| {
            sym.pins
                .iter()
                .enumerate()
                .map(|(idx, pin)| {
                    let world = transform_symbol_point(pin.pos, inst.pos, inst.rot, inst.flip);
                    json!({ "number": idx + 1, "name": pin.name, "x": world.x, "y": world.y })
                })
                .collect()
        })
        .unwrap_or_default();
    let bounds =
        instance_world_bounds(inst, resolver).map(|b| json!([b.min.x, b.min.y, b.max.x, b.max.y]));
    json!({
        "pos": [inst.pos.x, inst.pos.y],
        "rot": inst.rot.quarter_turns(),
        "flip": inst.flip,
        "bounds": bounds,
        "pins": pins,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_pin_ref_uses_last_colon() {
        assert_eq!(split_pin_ref("R1:2"), Some(("R1", "2")));
        assert_eq!(split_pin_ref(" x1:a:IN "), Some(("x1:a", "IN")));
        assert_eq!(split_pin_ref("U1:d[3:0]"), Some(("U1", "d[3:0]")));
        assert_eq!(split_pin_ref("U[1:0]:q"), Some(("U[1:0]", "q")));
        assert_eq!(split_pin_ref("R1"), None);
        assert_eq!(split_pin_ref(":2"), None);
    }

    #[test]
    fn endpoint_spec_recognises_pin_refs() {
        assert_eq!(
            endpoint_spec(Some(&json!("R1:2"))),
            EndpointSpec::Pin("R1:2".into())
        );
        assert_eq!(
            endpoint_spec(Some(&json!({ "pin": "C1:1" }))),
            EndpointSpec::Pin("C1:1".into())
        );
        assert_eq!(endpoint_spec(Some(&json!([1, 2]))), EndpointSpec::Point);
        assert_eq!(
            endpoint_spec(Some(&json!({ "x": 1, "y": 2 }))),
            EndpointSpec::Point
        );
    }
}
