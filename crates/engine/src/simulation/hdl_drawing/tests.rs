// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::BTreeMap;

use lunarschem_hdl::read_rtl;
use serde_json::json;

use super::place::{At, Net, Part, Pin, Side, Stand, place};
use crate::Session;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PARTS: &str = include_str!("../../../../hdl/tests/fixtures/parts.json");

/// The schematic's own netlist is the module again: its registers, operations and names.
#[test]
fn a_drawn_schematic_is_the_module_again() -> TestResult {
    let mut session = Session::new();
    let module = read_rtl(PARTS, "parts")?;
    let homes = BTreeMap::from([("parts", "rtl/parts.v")]);
    let drawn = super::draw(&module, "rtl/parts.v", &homes, &session.resolver())?;
    assert!(drawn.only_shown.is_empty());
    let sheet = lunarschem_core::Document::Schematic(drawn.sheet);
    let text = lunarschem_format::native::write_document(&sheet);
    session.execute("doc.load", &json!({ "name": "parts.lsch", "text": text }))?;
    let made = session.execute("netlist.verilog", &json!({}))?;
    let words: String = made.to_string().split_whitespace().collect();
    for part in [
        "assignn1=count[3:0]+1'd1;",
        "assignnext=load?d[3:0]:n1;",
        "if(!rst_n)r_reg1<=4'b0000;elseif(en)r_reg1<=next;",
        "initialr_reg2=1'b0;",
        "assignmixed[3:2]={2'd2};",
        "assigntop_bit={count[3]};",
    ] {
        assert!(words.contains(part), "no `{part}` in {made}");
    }
    let from = session
        .document
        .as_schematic()
        .and_then(|s| s.props.get(super::DRAWN_FROM));
    assert_eq!(from, Some("rtl/parts.v"));
    Ok(())
}

/// Whether the point is on the wire, which goes along or up.
fn on(point: At, (a, b): (At, At)) -> bool {
    let between = |v: i64, p: i64, q: i64| p.min(q) <= v && v <= p.max(q);
    between(point.0, a.0, b.0) && between(point.1, a.1, b.1)
}

/// Whatever is drawn, two nets never touch: an end of one on the other would join them. And all pins of a
/// net are on its wires or named.
#[test]
fn the_wires_of_two_nets_never_touch() {
    // Numbers that look random and are the same in each run.
    let mut seed = 7u64;
    let mut pick = |most: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(seed >> 33).unwrap_or(0) % most.max(1)
    };
    for size in [2, 5, 12, 40, 120] {
        let nets: Vec<Net> = (0..size * 2)
            .map(|n| Net {
                named: n % 11 == 5,
                width: 40,
                shown: n % 3 == 0,
            })
            .collect();
        let parts: Vec<Part> = (0..size)
            .map(|p| {
                let inputs = 1 + pick(4);
                let mut pins: Vec<Pin> = (0..inputs)
                    .map(|i| Pin {
                        net: pick(nets.len()),
                        side: Side::In,
                        at: (-40, 20 * i64::try_from(i).unwrap_or(0) - 10),
                    })
                    .collect();
                pins.push(Pin {
                    net: p,
                    side: Side::Out,
                    at: (40, 0),
                });
                pins.push(Pin {
                    net: p + size,
                    side: Side::Out,
                    at: (40, 20),
                });
                let bottom = 20 * i64::try_from(inputs).unwrap_or(0) + 10;
                Part {
                    left: -40,
                    right: 40,
                    top: -30,
                    bottom,
                    pins,
                    holds: p % 4 == 0,
                    stand: Stand::Between,
                }
            })
            .collect();
        let placed = place(&parts, &nets);
        let mut ends: Vec<(usize, At)> = Vec::new();
        for (net, a, b) in &placed.wires {
            assert!(a.0 == b.0 || a.1 == b.1, "a slanted wire");
            ends.extend([(*net, *a), (*net, *b)]);
        }
        for (p, part) in parts.iter().enumerate() {
            let (x, y) = placed.at[p];
            for (i, pin) in part.pins.iter().enumerate() {
                let at = (x + pin.at.0, y + pin.at.1);
                ends.push((pin.net, at));
                let wired = placed
                    .wires
                    .iter()
                    .any(|(net, a, b)| *net == pin.net && on(at, (*a, *b)));
                assert!(
                    wired || placed.named.contains(&(p, i)),
                    "pin {i} of part {p} is on nothing"
                );
            }
        }
        for (net, end) in ends {
            for (other, a, b) in &placed.wires {
                assert!(
                    net == *other || !on(end, (*a, *b)),
                    "nets {net} and {other} touch at {end:?}"
                );
            }
        }
    }
}
