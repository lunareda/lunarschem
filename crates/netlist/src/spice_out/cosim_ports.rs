// SPDX-License-Identifier: GPL-3.0-or-later
//! The order a Verilog or VHDL block's nodes are listed in.
//!
//! `d_cosim` binds a block's nodes to its ports by position. Icarus and GHDL bind in the order
//! the ports are declared, which is the order a symbol made from the module lists its pins in.
//! Verilator binds in the order of the headers it generates for ngspice, which can differ, so
//! the netlister notes each block's ports in a comment before its line and the session puts
//! the nodes in the simulator's order once the block is built. Some GHDL builds take each bus
//! low bit first, so a block built with one has each bus reversed in place as well.

/// The comment the netlister writes before each block line, naming its ports by direction in
/// the order the line lists their nodes: `* lunar-cosim-ports <module> in=a:1,b:4 out=y:1 inout=`.
pub const COSIM_PORTS_COMMENT: &str = "* lunar-cosim-ports ";

/// One direction's ports, by name and width, in the order a simulator binds them.
pub type CosimPortList = Vec<(String, u32)>;

pub(crate) fn port_list_text(ports: &[(String, usize)]) -> String {
    ports
        .iter()
        .map(|(name, width)| format!("{name}:{width}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_port_list(text: &str) -> Option<Vec<(String, usize)>> {
    if text.is_empty() {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|item| {
            let (name, width) = item.rsplit_once(':')?;
            let width: usize = width.parse().ok().filter(|w| *w > 0)?;
            (!name.is_empty()).then(|| (name.to_owned(), width))
        })
        .collect()
}

/// A block line's three node groups: inputs, outputs and inouts, each `[...]` or `null`.
fn split_block_line(line: &str) -> Option<(String, [Vec<String>; 3], String)> {
    let mut rest = line.trim_end();
    let (name, after) = rest.split_once(char::is_whitespace)?;
    rest = after.trim_start();
    let mut groups: [Vec<String>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for group in &mut groups {
        if let Some(after) = rest.strip_prefix("null") {
            rest = after.trim_start();
        } else {
            let inner = rest.strip_prefix('[')?;
            let end = inner.find(']')?;
            *group = inner
                .get(..end)?
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            rest = inner.get(end + 1..)?.trim_start();
        }
    }
    Some((name.to_owned(), groups, rest.to_owned()))
}

/// Put each block's nodes in the order its simulator binds ports in. `order_for` gives, for a
/// module, the ports by direction (inputs, outputs, inouts) in that order, or `None` to keep
/// the netlister's order, which is the order the symbol lists its pins in.
///
/// # Errors
/// A block whose ports do not match what the simulator reports, as a sentence.
pub fn apply_cosim_port_order(
    deck: &str,
    mut order_for: impl FnMut(&str) -> Option<[CosimPortList; 3]>,
) -> Result<String, String> {
    let mut out = String::with_capacity(deck.len());
    let mut pending: Option<PortsComment> = None;
    for line in deck.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let ending = line.get(body.len()..).unwrap_or("");
        if let Some(rest) = body.strip_prefix(COSIM_PORTS_COMMENT) {
            pending = parse_ports_comment(rest);
            out.push_str(line);
            continue;
        }
        let Some((module, declared)) = pending.take() else {
            out.push_str(line);
            continue;
        };
        let Some(order) = order_for(&module) else {
            out.push_str(line);
            continue;
        };
        let Some((name, groups, tail)) = split_block_line(body) else {
            return Err(format!("the line for a `{module}` block cannot be read"));
        };
        let mut rendered: Vec<String> = Vec::with_capacity(3);
        for ((nodes, ports), wanted) in groups.iter().zip(declared.iter()).zip(order.iter()) {
            let total: usize = ports.iter().map(|(_, w)| *w).sum();
            if total != nodes.len() {
                return Err(format!(
                    "block `{name}` lists {} nodes for {total} bits",
                    nodes.len()
                ));
            }
            let mut by_name: Vec<(&str, &[String])> = Vec::with_capacity(ports.len());
            let mut at = 0usize;
            for (port, width) in ports {
                let chunk = nodes.get(at..at + width).unwrap_or(&[]);
                by_name.push((port.as_str(), chunk));
                at += width;
            }
            let mut reordered: Vec<String> = Vec::with_capacity(nodes.len());
            for (port, width) in wanted {
                let Some(pos) = by_name.iter().position(|(n, _)| n == port) else {
                    return Err(format!(
                        "block `{name}` has no pin for port `{port}` of `{module}`; \
                         update its symbol from the module"
                    ));
                };
                let (_, chunk) = by_name.remove(pos);
                if u32::try_from(chunk.len()).ok() != Some(*width) {
                    return Err(format!(
                        "pin `{port}` of block `{name}` has {} bits, and `{module}` declares {width}; \
                         update its symbol from the module",
                        chunk.len()
                    ));
                }
                reordered.extend(chunk.iter().cloned());
            }
            if let Some((extra, _)) = by_name.first() {
                return Err(format!(
                    "block `{name}` has a pin `{extra}` that `{module}` does not declare; \
                     update its symbol from the module"
                ));
            }
            rendered.push(if reordered.is_empty() {
                "null".to_owned()
            } else {
                format!("[{}]", reordered.join(" "))
            });
        }
        out.push_str(&format!("{name} {} {tail}{ending}", rendered.join(" ")));
    }
    Ok(out)
}

/// Reverse the bits of each multi-bit port of the blocks whose simulator takes a bus low bit
/// first. The netlister lists a port's nodes high bit first; `reversed_for` gives, for a
/// module, whether its inputs, outputs and inouts need the other way, or `None` to keep the
/// line. Ports keep their places, so [`apply_cosim_port_order`] can follow.
///
/// # Errors
/// A marked block line that cannot be read, or whose node count does not match its ports.
pub fn apply_cosim_bit_order(
    deck: &str,
    mut reversed_for: impl FnMut(&str) -> Option<[bool; 3]>,
) -> Result<String, String> {
    let mut out = String::with_capacity(deck.len());
    let mut pending: Option<PortsComment> = None;
    for line in deck.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let ending = line.get(body.len()..).unwrap_or("");
        if let Some(rest) = body.strip_prefix(COSIM_PORTS_COMMENT) {
            pending = parse_ports_comment(rest);
            out.push_str(line);
            continue;
        }
        let Some((module, declared)) = pending.take() else {
            out.push_str(line);
            continue;
        };
        let Some(reversed) = reversed_for(&module).filter(|r| r.iter().any(|b| *b)) else {
            out.push_str(line);
            continue;
        };
        let Some((name, groups, tail)) = split_block_line(body) else {
            return Err(format!("the line for a `{module}` block cannot be read"));
        };
        let mut rendered: Vec<String> = Vec::with_capacity(3);
        for ((nodes, ports), flip) in groups.iter().zip(declared.iter()).zip(reversed.iter()) {
            let total: usize = ports.iter().map(|(_, w)| *w).sum();
            if total != nodes.len() {
                return Err(format!(
                    "block `{name}` lists {} nodes for {total} bits",
                    nodes.len()
                ));
            }
            let mut placed: Vec<String> = Vec::with_capacity(nodes.len());
            let mut at = 0usize;
            for (_, width) in ports {
                let chunk = nodes.get(at..at + width).unwrap_or(&[]);
                if *flip {
                    placed.extend(chunk.iter().rev().cloned());
                } else {
                    placed.extend(chunk.iter().cloned());
                }
                at += width;
            }
            rendered.push(if placed.is_empty() {
                "null".to_owned()
            } else {
                format!("[{}]", placed.join(" "))
            });
        }
        out.push_str(&format!("{name} {} {tail}{ending}", rendered.join(" ")));
    }
    Ok(out)
}

/// A block's module name and its pins (name and width) for inputs, outputs and inouts, as read
/// from its ports comment.
type PortsComment = (String, [Vec<(String, usize)>; 3]);

fn parse_ports_comment(rest: &str) -> Option<PortsComment> {
    let mut words = rest.split_whitespace();
    let module = words.next()?.to_owned();
    let mut lists: [Vec<(String, usize)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for (word, list) in words.zip(lists.iter_mut()) {
        let text = word
            .strip_prefix("in=")
            .or_else(|| word.strip_prefix("out="))
            .or_else(|| word.strip_prefix("inout="))?;
        *list = parse_port_list(text)?;
    }
    Some((module, lists))
}

/// A block line of a deck, read back with the ports comment before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CosimBlockLine {
    /// Index of the comment line; the block line follows it.
    pub comment_line: usize,
    pub instance: String,
    pub module: String,
    /// Ports by direction (inputs, outputs, inouts), each with its width, in line order.
    pub ports: [Vec<(String, usize)>; 3],
    /// The nodes of each direction, most significant bit first within a port.
    pub nodes: [Vec<String>; 3],
}

/// Every block line in `deck` that has a ports comment before it.
///
/// # Errors
/// A commented block line that cannot be read, or whose node count does not match its ports.
pub fn cosim_block_lines(deck: &str) -> Result<Vec<CosimBlockLine>, String> {
    let lines: Vec<&str> = deck.lines().collect();
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let Some(rest) = line.strip_prefix(COSIM_PORTS_COMMENT) else {
            continue;
        };
        let Some((module, ports)) = parse_ports_comment(rest) else {
            return Err(format!(
                "line {} lists a block's ports unreadably",
                index + 1
            ));
        };
        let body = lines.get(index + 1).copied().unwrap_or("");
        let Some((instance, nodes, _)) = split_block_line(body) else {
            return Err(format!("the line for a `{module}` block cannot be read"));
        };
        for (list, group) in ports.iter().zip(nodes.iter()) {
            let total: usize = list.iter().map(|(_, w)| *w).sum();
            if total != group.len() {
                return Err(format!(
                    "block `{instance}` lists {} nodes for {total} bits",
                    group.len()
                ));
            }
        }
        found.push(CosimBlockLine {
            comment_line: index,
            instance,
            module,
            ports,
            nodes,
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(ins: &[(&str, u32)], outs: &[(&str, u32)]) -> [CosimPortList; 3] {
        let list = |items: &[(&str, u32)]| -> CosimPortList {
            items.iter().map(|(n, w)| ((*n).to_owned(), *w)).collect()
        };
        [list(ins), list(outs), Vec::new()]
    }

    const PLL: &str = "* lunar-cosim-ports pll in=refclk:1,vco:1 out=up:1,dn:1,fb:1 inout=\n\
                       AU1 [r v] [u d f] null lunar_cosim_pll\n\
                       R1 a b 1k\n";

    #[test]
    fn nodes_follow_the_simulators_port_order() {
        let done = apply_cosim_port_order(PLL, |m| {
            (m == "pll").then(|| {
                order(
                    &[("refclk", 1), ("vco", 1)],
                    &[("fb", 1), ("up", 1), ("dn", 1)],
                )
            })
        });
        assert_eq!(
            done.as_deref(),
            Ok(
                "* lunar-cosim-ports pll in=refclk:1,vco:1 out=up:1,dn:1,fb:1 inout=\n\
                AU1 [r v] [f u d] null lunar_cosim_pll\n\
                R1 a b 1k\n"
            )
        );
    }

    #[test]
    fn a_block_with_no_reported_order_keeps_its_line() {
        assert_eq!(apply_cosim_port_order(PLL, |_| None).as_deref(), Ok(PLL));
    }

    #[test]
    fn bus_bits_move_together() {
        let deck = "* lunar-cosim-ports sar in=clk:1 out=done:1,code:3 inout=\n\
                    AU1 [c] [dn c2 c1 c0] null lunar_cosim_sar\n";
        let done = apply_cosim_port_order(deck, |_| {
            Some(order(&[("clk", 1)], &[("code", 3), ("done", 1)]))
        });
        assert_eq!(
            done.as_deref(),
            Ok(
                "* lunar-cosim-ports sar in=clk:1 out=done:1,code:3 inout=\n\
                AU1 [c] [c2 c1 c0 dn] null lunar_cosim_sar\n"
            )
        );
    }

    #[test]
    fn a_low_bit_first_block_gets_each_bus_reversed_in_place() {
        let deck = "* lunar-cosim-ports counter in=clk:1,load:2 out=q:4,done:1 inout=\n\
                    AU1 [c l1 l0] [q3 q2 q1 q0 dn] null lunar_cosim_counter\n";
        let outputs_only = apply_cosim_bit_order(deck, |_| Some([false, true, false]));
        assert_eq!(
            outputs_only.as_deref(),
            Ok(
                "* lunar-cosim-ports counter in=clk:1,load:2 out=q:4,done:1 inout=\n\
                AU1 [c l1 l0] [q0 q1 q2 q3 dn] null lunar_cosim_counter\n"
            )
        );
        let both = apply_cosim_bit_order(deck, |_| Some([true, true, true]));
        assert_eq!(
            both.as_deref(),
            Ok(
                "* lunar-cosim-ports counter in=clk:1,load:2 out=q:4,done:1 inout=\n\
                AU1 [c l0 l1] [q0 q1 q2 q3 dn] null lunar_cosim_counter\n"
            )
        );
        assert_eq!(
            apply_cosim_bit_order(deck, |_| Some([false; 3])).as_deref(),
            Ok(deck)
        );
        assert_eq!(apply_cosim_bit_order(PLL, |_| None).as_deref(), Ok(PLL));
    }

    #[test]
    fn a_symbol_that_does_not_match_the_module_is_refused() {
        let missing = apply_cosim_port_order(PLL, |_| {
            Some(order(
                &[("refclk", 1), ("vco", 1)],
                &[("fb", 1), ("up", 1), ("lock", 1)],
            ))
        });
        assert!(missing.is_err_and(|e| e.contains("`lock`")));
        let narrow = apply_cosim_port_order(PLL, |_| {
            Some(order(
                &[("refclk", 1), ("vco", 1)],
                &[("fb", 2), ("up", 1), ("dn", 1)],
            ))
        });
        assert!(narrow.is_err_and(|e| e.contains("declares 2")));
        let extra = apply_cosim_port_order(PLL, |_| {
            Some(order(&[("refclk", 1), ("vco", 1)], &[("fb", 1), ("up", 1)]))
        });
        assert!(extra.is_err_and(|e| e.contains("`dn`")));
    }
}
