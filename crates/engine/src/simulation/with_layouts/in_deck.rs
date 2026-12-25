// SPDX-License-Identifier: GPL-3.0-or-later
//! Putting extracted layouts into a deck, in place of the schematics of their cells.

use super::*;

/// The value of `name` in `map`, in upper or lower case.
pub(super) fn of_cell<'a, T>(map: &'a BTreeMap<String, T>, name: &str) -> Option<&'a T> {
    map.iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

/// The subcircuits that are used when those of `replaced` are looked at from the outside only.
pub(super) fn reached(
    placed: &BTreeMap<String, BTreeSet<String>>,
    from: &str,
    replaced: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut next = vec![from.to_owned()];
    while let Some(cell) = next.pop() {
        for below in placed.get(&cell).into_iter().flatten() {
            if found.insert(below.clone()) && !replaced.contains(below) {
                next.push(below.clone());
            }
        }
    }
    found
}

/// A deck with a layout in it.
#[derive(Debug)]
pub(crate) struct Spliced {
    pub(crate) deck: String,
    /// Nets of the schematic that the testbench names, and the layout has no name for.
    pub(crate) lost: Vec<String>,
}

/// Put `pex` in place of its cell. The parts of the cell that are not on the chip stay.
pub(crate) fn splice(
    deck: &str,
    pex: &PexReport,
    port_map: &BTreeMap<String, String>,
    off_chip: &BTreeMap<String, Vec<String>>,
) -> Result<Spliced, EngineError> {
    if !pex.complete {
        return Err(invalid(format!(
            "the extraction of `{}` did not finish: {}",
            pex.cell,
            pex.problems.join("; ")
        )));
    }
    // A cell deeper inside has no pins of its own any more that such a part could be joined to.
    let below = reached(
        &placed_subckts(deck),
        &pex.cell.to_ascii_lowercase(),
        &BTreeSet::new(),
    );
    for (cell, parts) in off_chip {
        if let Some(part) = parts
            .first()
            .filter(|_| below.contains(&cell.to_ascii_lowercase()))
        {
            return Err(invalid(format!(
                "`{part}` in `{cell}` is not on the chip, and `{cell}` is inside the layout of `{}`; \
                 move the part out of `{}`, or simulate that cell as its schematic",
                pex.cell, pex.cell
            )));
        }
    }
    let kept = of_cell(off_chip, &pex.cell).map_or(&[][..], Vec::as_slice);
    let after = splice_extracted(deck, pex, port_map, kept)?;
    let (deck, lost) = inner_nets::rename(deck, &after, &pex.cell, port_map, &pex.netlist);
    Ok(Spliced { deck, lost })
}

/// `deck` without the definitions of `cells`.
pub(super) fn without(deck: &str, cells: &BTreeSet<String>) -> String {
    let mut out = String::with_capacity(deck.len());
    let mut dropping = false;
    for line in deck.lines() {
        let mut words = line.split_whitespace();
        let first = words.next().unwrap_or_default();
        if first.eq_ignore_ascii_case(".subckt") {
            let name = words.next().unwrap_or_default().to_ascii_lowercase();
            dropping = cells.contains(&name);
        }
        if !dropping {
            out.push_str(line);
            out.push('\n');
        }
        if first.eq_ignore_ascii_case(".ends") {
            dropping = false;
        }
    }
    out
}

/// Why the sheet shown cannot take a cell from its layout.
pub(crate) fn no_testbench(cell: &str) -> String {
    format!(
        "this sheet does not use `{cell}` as a block; open a test sheet that holds the symbol of \
         `{cell}` with its supplies and signals"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part on the board that is inside a cell inside the layout: where it is joined to is not known.
    #[test]
    fn a_part_deep_inside_a_layout_that_is_not_on_the_chip_is_refused() -> Result<(), EngineError> {
        let deck = "x1 a 0 outer\n.subckt outer p n\nx2 p n inner\n.ends\n\
                    .subckt inner p n\nC1 p n 1u\n.ends\n.end\n";
        let pex: PexReport = serde_json::from_value(json!({
            "cell": "outer", "complete": true, "ports": ["p", "n"], "devices": 1, "capacitors": 0,
            "resistors": 0, "total_capacitance_ff": 0.0, "problems": [], "notes": [],
            "duration_ms": 0, "netlist": ".subckt outer p n\nR0 p n 1\n.ends\n", "log": "",
        }))
        .map_err(|e| invalid(e.to_string()))?;
        let off_chip = |cell: &str| BTreeMap::from([(cell.to_owned(), vec!["C1".to_owned()])]);
        let none = BTreeMap::new();
        assert!(splice(deck, &pex, &none, &off_chip("elsewhere")).is_ok());
        let refused = splice(deck, &pex, &none, &off_chip("inner"));
        assert!(refused.is_err_and(|e| e.to_string().contains("`C1`")));

        // Without the outer cell the inner one is used by nothing.
        let placed = placed_subckts(deck);
        assert_eq!(reached(&placed, "", &BTreeSet::new()).len(), 2);
        assert_eq!(
            reached(&placed, "", &BTreeSet::from(["outer".to_owned()])).len(),
            1
        );
        Ok(())
    }
}
