// SPDX-License-Identifier: GPL-3.0-or-later
//! Parser translating native `.fsym` and `.fsch` S-expressions into
//! FerroSchem's canonical [`core`] domain model.

use ferroschem_core::{
    Arc, DEFAULT_PIN_SIZE, Document, Graphics, Instance, LayerRole, Line, Pin, PinDirection, Point,
    Polygon, Properties, Rect, Rotation, Schematic, Symbol, Text, Wire,
};

use super::NATIVE_FORMAT_VERSION;
use super::s_exp::{SExp, parse_s_exp_with_limits};
use crate::{FormatError, ParseLimits};

/// Parse native `.fsym` text into a canonical [`Symbol`] using [`ParseLimits::DEFAULT`].
pub fn parse_symbol(text: &str) -> Result<Symbol, FormatError> {
    parse_symbol_with_limits(text, &ParseLimits::DEFAULT)
}

/// Parse native `.fsym` text into a canonical [`Symbol`] enforcing `limits`.
pub fn parse_symbol_with_limits(text: &str, limits: &ParseLimits) -> Result<Symbol, FormatError> {
    let root = parse_s_exp_with_limits(text, limits)?;
    parse_symbol_node(&root, limits)
}

/// Parse native `.fsch` text into a canonical [`Schematic`] using [`ParseLimits::DEFAULT`].
pub fn parse_schematic(text: &str) -> Result<Schematic, FormatError> {
    parse_schematic_with_limits(text, &ParseLimits::DEFAULT)
}

/// Parse native `.fsch` text into a canonical [`Schematic`] enforcing `limits`.
pub fn parse_schematic_with_limits(
    text: &str,
    limits: &ParseLimits,
) -> Result<Schematic, FormatError> {
    let root = parse_s_exp_with_limits(text, limits)?;
    parse_schematic_node(&root, limits)
}

/// Parse either a native `.fsch` or `.fsym` document using [`ParseLimits::DEFAULT`].
pub fn parse_document(text: &str) -> Result<Document, FormatError> {
    parse_document_with_limits(text, &ParseLimits::DEFAULT)
}

/// Parse either a native `.fsch` or `.fsym` document enforcing `limits`.
pub fn parse_document_with_limits(
    text: &str,
    limits: &ParseLimits,
) -> Result<Document, FormatError> {
    let root = parse_s_exp_with_limits(text, limits)?;
    let (head, children) = root
        .head_and_tail()
        .ok_or_else(|| FormatError::Syntax("expected native document list root".into()))?;

    match head {
        "ferroschem_sym" => Ok(Document::Symbol(parse_symbol_children(children, limits)?)),
        "ferroschem_sch" => Ok(Document::Schematic(parse_schematic_children(
            children, limits,
        )?)),
        other => Err(FormatError::Syntax(format!(
            "unknown native document root '{other}'"
        ))),
    }
}

fn parse_symbol_node(node: &SExp, limits: &ParseLimits) -> Result<Symbol, FormatError> {
    let (head, children) = node
        .head_and_tail()
        .ok_or_else(|| FormatError::Syntax("expected symbol S-expression list".into()))?;
    if head != "ferroschem_sym" {
        return Err(FormatError::Syntax(format!(
            "expected 'ferroschem_sym' root, found '{head}'"
        )));
    }
    parse_symbol_children(children, limits)
}

fn parse_schematic_node(node: &SExp, limits: &ParseLimits) -> Result<Schematic, FormatError> {
    let (head, children) = node
        .head_and_tail()
        .ok_or_else(|| FormatError::Syntax("expected schematic S-expression list".into()))?;
    if head != "ferroschem_sch" {
        return Err(FormatError::Syntax(format!(
            "expected 'ferroschem_sch' root, found '{head}'"
        )));
    }
    parse_schematic_children(children, limits)
}

fn parse_symbol_children(children: &[SExp], limits: &ParseLimits) -> Result<Symbol, FormatError> {
    let mut sym = Symbol::default();
    for child in children {
        let (head, tail) = child
            .head_and_tail()
            .ok_or_else(|| FormatError::Syntax("expected tagged clause inside symbol".into()))?;
        match head {
            "version" => parse_version(tail)?,
            "comment" => sym.comment = parse_single_atom(tail, "comment")?.to_owned(),
            "prop" => {
                let (k, v) = parse_kv_pair(tail, "prop")?;
                sym.props.set(k, v);
            }
            "netlist_block" => {
                let (k, v) = parse_kv_pair(tail, "netlist_block")?;
                sym.netlist_blocks.set(k, v);
            }
            "pin" => sym.pins.push(parse_pin(tail)?),
            other => parse_graphic_child(other, tail, &mut sym.graphics, limits)?,
        }
    }
    Ok(sym)
}

fn parse_schematic_children(
    children: &[SExp],
    limits: &ParseLimits,
) -> Result<Schematic, FormatError> {
    let mut sch = Schematic::default();
    for child in children {
        let (head, tail) = child
            .head_and_tail()
            .ok_or_else(|| FormatError::Syntax("expected tagged clause inside schematic".into()))?;
        match head {
            "version" => parse_version(tail)?,
            "comment" => sch.comment = parse_single_atom(tail, "comment")?.to_owned(),
            "prop" => {
                let (k, v) = parse_kv_pair(tail, "prop")?;
                sch.props.set(k, v);
            }
            "netlist_block" => {
                let (k, v) = parse_kv_pair(tail, "netlist_block")?;
                sch.netlist_blocks.set(k, v);
            }
            "wire_labels" => {
                sch.wire_labels_cached = parse_single_atom(tail, "wire_labels")? == "cached";
            }
            "wire" => sch.wires.push(parse_wire(tail)?),
            "instance" => sch.instances.push(parse_instance(tail, limits)?),
            other => parse_graphic_child(other, tail, &mut sch.graphics, limits)?,
        }
    }
    Ok(sch)
}

fn parse_graphic_child(
    head: &str,
    tail: &[SExp],
    graphics: &mut Graphics,
    limits: &ParseLimits,
) -> Result<(), FormatError> {
    match head {
        "line" => {
            let (layer, a, b, props) = parse_two_point_shape(tail, "line")?;
            graphics.lines.push(Line { layer, a, b, props });
        }
        "rect" => {
            let (layer, a, b, props) = parse_two_point_shape(tail, "rect")?;
            graphics.rects.push(Rect { layer, a, b, props });
        }
        "arc" => graphics.arcs.push(parse_arc(tail)?),
        "polygon" => graphics.polygons.push(parse_polygon(tail, limits)?),
        "text" => graphics.texts.push(parse_text(tail)?),
        other => {
            return Err(FormatError::Syntax(format!(
                "unknown child element '{other}'"
            )));
        }
    }
    Ok(())
}

fn parse_pin(tail: &[SExp]) -> Result<Pin, FormatError> {
    let [name_node, clauses @ ..] = tail else {
        return Err(FormatError::Syntax("expected pin name in (pin ...)".into()));
    };
    let name = parse_atom_str(name_node, "pin name")?.to_owned();
    let mut dir = PinDirection::default();
    let mut pos: Option<Point> = None;
    let mut size = DEFAULT_PIN_SIZE;
    let mut props = Properties::default();

    for clause in clauses {
        let (head, args) = clause
            .head_and_tail()
            .ok_or_else(|| FormatError::Syntax("expected clause inside (pin ...)".into()))?;
        match head {
            "dir" => dir = PinDirection::from_str_lossless(parse_single_atom(args, "dir")?),
            "at" => pos = Some(parse_point_pair(args, "at")?),
            "size" => size = parse_point_pair(args, "size")?,
            "prop" => {
                let (k, v) = parse_kv_pair(args, "prop")?;
                props.set(k, v);
            }
            other => {
                return Err(FormatError::Syntax(format!(
                    "unknown clause '{other}' inside (pin ...)"
                )));
            }
        }
    }

    let pos = pos.ok_or_else(|| FormatError::Syntax("pin missing (at x y) clause".into()))?;
    Ok(Pin {
        name,
        dir,
        pos,
        size,
        props,
    })
}

fn parse_wire(tail: &[SExp]) -> Result<Wire, FormatError> {
    let mut from_pt: Option<Point> = None;
    let mut to_pt: Option<Point> = None;
    let mut props = Properties::default();

    for clause in tail {
        let (head, args) = clause
            .head_and_tail()
            .ok_or_else(|| FormatError::Syntax("expected clause inside (wire ...)".into()))?;
        match head {
            "from" => from_pt = Some(parse_point_pair(args, "from")?),
            "to" => to_pt = Some(parse_point_pair(args, "to")?),
            "prop" => {
                let (k, v) = parse_kv_pair(args, "prop")?;
                props.set(k, v);
            }
            other => {
                return Err(FormatError::Syntax(format!(
                    "unknown clause '{other}' inside (wire ...)"
                )));
            }
        }
    }

    let a = from_pt.ok_or_else(|| FormatError::Syntax("wire missing (from x y)".into()))?;
    let b = to_pt.ok_or_else(|| FormatError::Syntax("wire missing (to x y)".into()))?;
    Ok(Wire { a, b, props })
}

fn parse_instance(tail: &[SExp], limits: &ParseLimits) -> Result<Instance, FormatError> {
    let [sym_node, clauses @ ..] = tail else {
        return Err(FormatError::Syntax(
            "expected symbol name in (instance ...)".into(),
        ));
    };
    let symbol = parse_atom_str(sym_node, "instance symbol")?.to_owned();
    let mut pos: Option<Point> = None;
    let mut rot = Rotation::Deg0;
    let mut flip = false;
    let mut props = Properties::default();
    let mut raw_text = None;
    let mut embedded_symbol = None;

    for clause in clauses {
        let (head, args) = clause
            .head_and_tail()
            .ok_or_else(|| FormatError::Syntax("expected clause inside (instance ...)".into()))?;
        match head {
            "at" => pos = Some(parse_point_pair(args, "at")?),
            "rot" => rot = parse_rotation(args)?,
            "flip" => flip = parse_bool(args, "flip")?,
            "prop" => {
                let (k, v) = parse_kv_pair(args, "prop")?;
                props.set(k, v);
            }
            "raw" => match args {
                [atom] => raw_text = Some(parse_atom_str(atom, "raw")?.to_owned()),
                _ => {
                    return Err(FormatError::Syntax(
                        "expected single string inside (raw ...)".into(),
                    ));
                }
            },
            "embedded_sym" => match args {
                [nested] => embedded_symbol = Some(parse_symbol_node(nested, limits)?),
                _ => {
                    return Err(FormatError::Syntax(
                        "expected single symbol inside (embedded_sym ...)".into(),
                    ));
                }
            },
            other => {
                return Err(FormatError::Syntax(format!(
                    "unknown clause '{other}' inside (instance ...)"
                )));
            }
        }
    }

    let pos = pos.ok_or_else(|| FormatError::Syntax("instance missing (at x y)".into()))?;
    Ok(Instance {
        symbol,
        pos,
        rot,
        flip,
        props,
        raw_text,
        embedded_symbol,
    })
}

fn parse_two_point_shape(
    tail: &[SExp],
    shape: &str,
) -> Result<(LayerRole, Point, Point, Properties), FormatError> {
    let mut layer = LayerRole::SymbolBody;
    let mut from_pt: Option<Point> = None;
    let mut to_pt: Option<Point> = None;
    let mut props = Properties::default();

    for clause in tail {
        let (head, args) = clause
            .head_and_tail()
            .ok_or_else(|| FormatError::Syntax(format!("expected clause inside ({shape} ...)")))?;
        match head {
            "layer" => layer = parse_layer(args)?,
            "from" => from_pt = Some(parse_point_pair(args, "from")?),
            "to" => to_pt = Some(parse_point_pair(args, "to")?),
            "prop" => {
                let (k, v) = parse_kv_pair(args, "prop")?;
                props.set(k, v);
            }
            other => {
                return Err(FormatError::Syntax(format!(
                    "unknown clause '{other}' inside ({shape} ...)"
                )));
            }
        }
    }

    let a = from_pt.ok_or_else(|| FormatError::Syntax(format!("{shape} missing (from x y)")))?;
    let b = to_pt.ok_or_else(|| FormatError::Syntax(format!("{shape} missing (to x y)")))?;
    Ok((layer, a, b, props))
}

fn parse_arc(tail: &[SExp]) -> Result<Arc, FormatError> {
    let mut layer = LayerRole::SymbolBody;
    let mut center: Option<Point> = None;
    let mut radius: Option<f64> = None;
    let mut start_angle: Option<f64> = None;
    let mut arc_angle: Option<f64> = None;
    let mut props = Properties::default();

    for clause in tail {
        let (head, args) = clause
            .head_and_tail()
            .ok_or_else(|| FormatError::Syntax("expected clause inside (arc ...)".into()))?;
        match head {
            "layer" => layer = parse_layer(args)?,
            "center" => center = Some(parse_point_pair(args, "center")?),
            "radius" => radius = Some(parse_single_f64(args, "radius")?),
            "start" => start_angle = Some(parse_single_f64(args, "start")?),
            "sweep" => arc_angle = Some(parse_single_f64(args, "sweep")?),
            "prop" => {
                let (k, v) = parse_kv_pair(args, "prop")?;
                props.set(k, v);
            }
            other => {
                return Err(FormatError::Syntax(format!(
                    "unknown clause '{other}' inside (arc ...)"
                )));
            }
        }
    }

    Ok(Arc {
        layer,
        center: center.ok_or_else(|| FormatError::Syntax("arc missing (center x y)".into()))?,
        radius: radius.ok_or_else(|| FormatError::Syntax("arc missing (radius r)".into()))?,
        start_angle: start_angle
            .ok_or_else(|| FormatError::Syntax("arc missing (start deg)".into()))?,
        arc_angle: arc_angle
            .ok_or_else(|| FormatError::Syntax("arc missing (sweep deg)".into()))?,
        props,
    })
}

fn parse_polygon(tail: &[SExp], limits: &ParseLimits) -> Result<Polygon, FormatError> {
    let mut layer = LayerRole::SymbolBody;
    let mut points: Option<Vec<Point>> = None;
    let mut props = Properties::default();

    for clause in tail {
        let (head, args) = clause
            .head_and_tail()
            .ok_or_else(|| FormatError::Syntax("expected clause inside (polygon ...)".into()))?;
        match head {
            "layer" => layer = parse_layer(args)?,
            "pts" => {
                if args.len() > limits.max_polygon_points {
                    return Err(FormatError::InputTooLarge {
                        size: args.len(),
                        max: limits.max_polygon_points,
                    });
                }
                let mut parsed = Vec::with_capacity(args.len());
                for pt_node in args {
                    match pt_node.head_and_tail() {
                        Some(("pt", pt_args)) => parsed.push(parse_point_pair(pt_args, "pt")?),
                        _ => {
                            return Err(FormatError::Syntax(
                                "expected (pt x y) inside polygon (pts ...)".into(),
                            ));
                        }
                    }
                }
                points = Some(parsed);
            }
            "prop" => {
                let (k, v) = parse_kv_pair(args, "prop")?;
                props.set(k, v);
            }
            other => {
                return Err(FormatError::Syntax(format!(
                    "unknown clause '{other}' inside (polygon ...)"
                )));
            }
        }
    }

    let points = points.ok_or_else(|| FormatError::Syntax("polygon missing (pts ...)".into()))?;
    // A polygon of one point draws nothing, but xschem files hold them, and a file that we wrote
    // must open again.

    Ok(Polygon {
        layer,
        points,
        props,
    })
}

fn parse_text(tail: &[SExp]) -> Result<Text, FormatError> {
    let [text_node, clauses @ ..] = tail else {
        return Err(FormatError::Syntax(
            "expected text content in (text ...)".into(),
        ));
    };
    let text = parse_atom_str(text_node, "text content")?.to_owned();
    let mut layer = LayerRole::Text;
    let mut pos: Option<Point> = None;
    let mut rot = Rotation::Deg0;
    let mut flip = false;
    let mut xscale = 1.0;
    let mut yscale = 1.0;
    let mut props = Properties::default();

    for clause in clauses {
        let (head, args) = clause
            .head_and_tail()
            .ok_or_else(|| FormatError::Syntax("expected clause inside (text ...)".into()))?;
        match head {
            "layer" => layer = parse_layer(args)?,
            "at" => pos = Some(parse_point_pair(args, "at")?),
            "rot" => rot = parse_rotation(args)?,
            "flip" => flip = parse_bool(args, "flip")?,
            "scale" => {
                let scale = parse_point_pair(args, "scale")?;
                xscale = scale.x;
                yscale = scale.y;
            }
            "prop" => {
                let (k, v) = parse_kv_pair(args, "prop")?;
                props.set(k, v);
            }
            other => {
                return Err(FormatError::Syntax(format!(
                    "unknown clause '{other}' inside (text ...)"
                )));
            }
        }
    }

    let pos = pos.ok_or_else(|| FormatError::Syntax("text missing (at x y)".into()))?;
    Ok(Text {
        text,
        pos,
        rot,
        flip,
        xscale,
        yscale,
        layer,
        props,
    })
}

fn parse_version(tail: &[SExp]) -> Result<(), FormatError> {
    let ver = parse_single_atom(tail, "version")?;
    if ver != NATIVE_FORMAT_VERSION {
        return Err(FormatError::Unsupported(format!(
            "unsupported native format version '{ver}'"
        )));
    }
    Ok(())
}

fn parse_single_atom<'a>(tail: &'a [SExp], tag: &str) -> Result<&'a str, FormatError> {
    match tail {
        [node] => parse_atom_str(node, tag),
        _ => Err(FormatError::Syntax(format!(
            "expected single value in ({tag} ...)"
        ))),
    }
}

fn parse_single_f64(tail: &[SExp], tag: &str) -> Result<f64, FormatError> {
    match tail {
        [node] => parse_f64(node, tag),
        _ => Err(FormatError::Syntax(format!(
            "expected single number in ({tag} ...)"
        ))),
    }
}

fn parse_atom_str<'a>(node: &'a SExp, context: &str) -> Result<&'a str, FormatError> {
    node.as_atom()
        .ok_or_else(|| FormatError::Syntax(format!("expected atom for {context}")))
}

fn parse_f64(node: &SExp, context: &str) -> Result<f64, FormatError> {
    let raw = parse_atom_str(node, context)?;
    let val = raw
        .parse::<f64>()
        .map_err(|_| FormatError::Syntax(format!("invalid float '{raw}' for {context}")))?;
    if !val.is_finite() {
        return Err(FormatError::Syntax(format!(
            "non-finite float '{raw}' for {context}"
        )));
    }
    Ok(val)
}

fn parse_u32(node: &SExp, context: &str) -> Result<u32, FormatError> {
    let raw = parse_atom_str(node, context)?;
    raw.parse::<u32>()
        .map_err(|_| FormatError::Syntax(format!("invalid integer '{raw}' for {context}")))
}

fn parse_bool(tail: &[SExp], context: &str) -> Result<bool, FormatError> {
    match parse_single_atom(tail, context)? {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(FormatError::Syntax(format!(
            "invalid boolean '{other}' for {context}"
        ))),
    }
}

fn parse_rotation(tail: &[SExp]) -> Result<Rotation, FormatError> {
    match parse_single_atom(tail, "rot")? {
        "0" => Ok(Rotation::Deg0),
        "90" => Ok(Rotation::Deg90),
        "180" => Ok(Rotation::Deg180),
        "270" => Ok(Rotation::Deg270),
        other => Err(FormatError::Syntax(format!(
            "invalid rotation '{other}' (expected 0, 90, 180, or 270)"
        ))),
    }
}

fn parse_point_pair(tail: &[SExp], tag: &str) -> Result<Point, FormatError> {
    match tail {
        [x, y] => Ok(Point::new(parse_f64(x, tag)?, parse_f64(y, tag)?)),
        _ => Err(FormatError::Syntax(format!(
            "expected two numbers in ({tag} x y)"
        ))),
    }
}

fn parse_kv_pair<'a>(tail: &'a [SExp], tag: &str) -> Result<(&'a str, &'a str), FormatError> {
    match tail {
        [k, v] => Ok((parse_atom_str(k, tag)?, parse_atom_str(v, tag)?)),
        _ => Err(FormatError::Syntax(format!(
            "expected key and value in ({tag} k v)"
        ))),
    }
}

fn parse_layer(tail: &[SExp]) -> Result<LayerRole, FormatError> {
    match tail {
        [SExp::Atom(name)] => match name.as_str() {
            "wire" => Ok(LayerRole::Wire),
            "text" => Ok(LayerRole::Text),
            "symbol_body" => Ok(LayerRole::SymbolBody),
            "pin" => Ok(LayerRole::Pin),
            "pin_annotation" => Ok(LayerRole::PinAnnotation),
            "net_annotation" => Ok(LayerRole::NetAnnotation),
            "sim_annotation" => Ok(LayerRole::SimAnnotation),
            other => Err(FormatError::Syntax(format!("unknown layer '{other}'"))),
        },
        [SExp::Atom(tag), num] if tag == "custom" => {
            Ok(LayerRole::Custom(parse_u32(num, "custom layer")?))
        }
        [nested] => match nested.head_and_tail() {
            Some(("custom", [num])) => Ok(LayerRole::Custom(parse_u32(num, "custom layer")?)),
            _ => Err(FormatError::Syntax("invalid (layer ...) form".into())),
        },
        _ => Err(FormatError::Syntax("invalid (layer ...) form".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_handwritten_fsym_preview() -> Result<(), FormatError> {
        let fsym = r#"
(ferroschem_sym (version 1)
  (prop "type" "resistor")
  (prop "format" "@name @pinlist @value m=@m")
  (pin "P" (dir inout) (at 0 -30) (size 5 5) (prop "pinnumber" "1"))
  (pin "M" (dir inout) (at 0 30)  (size 5 5) (prop "pinnumber" "2"))
  (line (layer symbol_body) (from 0 20) (to 0 30))
)
"#;

        let sym = parse_symbol(fsym)?;
        assert_eq!(sym.props.get("type"), Some("resistor"));
        assert_eq!(sym.pins.len(), 2);
        assert_eq!(sym.pins[0].name, "P");
        assert_eq!(sym.pins[0].dir, PinDirection::InOut);
        assert_eq!(sym.pins[0].pos, Point::new(0.0, -30.0));
        assert_eq!(sym.pins[0].props.get("pinnumber"), Some("1"));
        assert_eq!(sym.graphics.lines.len(), 1);
        assert_eq!(sym.graphics.lines[0].layer, LayerRole::SymbolBody);
        Ok(())
    }

    #[test]
    fn rejects_malformed_or_unsupported_native_documents() {
        assert!(matches!(
            parse_document("(ferroschem_sym (version 2))"),
            Err(FormatError::Unsupported(_))
        ));
        assert!(matches!(
            parse_document("(unknown_root (version 1))"),
            Err(FormatError::Syntax(_))
        ));
        assert!(matches!(
            parse_symbol("(ferroschem_sym (version 1) (pin \"P\"))"),
            Err(FormatError::Syntax(_))
        ));
        assert!(matches!(
            parse_symbol("(ferroschem_sym (line (from 0 NaN) (to 1 1)))"),
            Err(FormatError::Syntax(_))
        ));
        // xschem files hold polygons of one point, so a drawing with one must open again.
        let dot = parse_symbol("(ferroschem_sym (polygon (pts (pt 0 0))))")
            .map(|sym| (super::super::write_symbol(&sym), sym));
        assert!(dot.is_ok_and(|(text, sym)| parse_symbol(&text) == Ok(sym)));

        let tight_poly = ParseLimits {
            max_polygon_points: 2,
            ..ParseLimits::DEFAULT
        };
        assert!(matches!(
            parse_symbol_with_limits(
                "(ferroschem_sym (polygon (pts (pt 0 0) (pt 1 1) (pt 2 2))))",
                &tight_poly
            ),
            Err(FormatError::InputTooLarge { .. })
        ));
    }
}
