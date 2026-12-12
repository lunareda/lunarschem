// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading Netgen's comparison report.
//!
//! Netgen ends with exit code 0 whatever it found, and prints "Circuits match uniquely." also when a
//! width is wrong, with the bad news on the next line. So the verdict is a list of known good lines:
//! every line of the final result has to be on it. A line nobody expected can then never become a match.

use serde::Serialize;
use serde_json::Value;

/// Most differences kept; the rest is counted.
const MAX_DIFFERENCES: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DifferenceKind {
    Net,
    Device,
    Property,
    Pin,
}

/// One thing that is not the same on both sides. A side that has no counterpart is `None`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Difference {
    /// Cell of the schematic's hierarchy.
    pub cell: String,
    pub kind: DifferenceKind,
    pub layout: Option<String>,
    pub schematic: Option<String>,
    /// What is connected to a net, or the two values of a property.
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Match,
    Mismatch,
    /// No verdict, or words we do not know.
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Summary {
    pub verdict: Verdict,
    /// Netgen's own words.
    pub text: String,
    /// Cells with contents on one side that were compared by their pins only.
    pub not_compared: Vec<String>,
}

/// The verdict at the end of `comp.out`.
pub(crate) fn parse_summary(report: &str) -> Summary {
    let not_compared = report
        .rfind("and their contents were not compared:")
        .and_then(|i| report.get(i..))
        .into_iter()
        .flat_map(str::lines)
        .skip(1)
        .map_while(|l| l.trim().strip_prefix("Circuit ("))
        .filter_map(|l| l.split_once("): "))
        .flat_map(|(_, names)| names.split_whitespace().map(str::to_owned))
        .collect();
    let block = report
        .rfind("Final result:")
        .and_then(|i| report.get(i + "Final result:".len()..))
        .unwrap_or("");
    let lines: Vec<&str> = block
        .lines()
        .map(str::trim)
        // The report closes with a line that holds only a dot.
        .filter(|l| !l.is_empty() && *l != ".")
        .collect();
    let mut matched = false;
    let mut verdict = None;
    for line in &lines {
        let symmetric = line.starts_with("Circuits match with ")
            && (line.ends_with(" symmetry.") || line.ends_with(" symmetries."));
        if *line == "Circuits match uniquely." || *line == "Circuits match correctly." || symmetric
        {
            matched = true;
        } else if line.contains("do not match")
            || line.contains("failed")
            || line.contains("errors")
            || line.contains("mismatch")
        {
            verdict = Some(Verdict::Mismatch);
        } else if *line != "Port matching may fail to disambiguate symmetries." && verdict.is_none()
        {
            verdict = Some(Verdict::Unknown);
        }
    }
    Summary {
        verdict: verdict.unwrap_or(if matched {
            Verdict::Match
        } else {
            Verdict::Unknown
        }),
        text: lines.join(" "),
        not_compared,
    }
}

/// What `comp.json` says about the circuits.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Details {
    pub differences: Vec<Difference>,
    pub total: usize,
    /// Devices and nets of the top cell: layout, schematic.
    pub devices: (u64, u64),
    pub nets: (u64, u64),
    /// Both names of the last cell compared, which is the top.
    pub top: Option<(String, String)>,
}

/// # Errors
/// When this is not Netgen's JSON.
pub(crate) fn parse_details(json: &str) -> Result<Details, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let cells = root.as_array().ok_or("not a list of cells")?;
    let mut d = Details::default();
    for cell in cells {
        let Some((Some(layout), Some(schematic))) =
            cell.get("name").map(|n| (text(at(n, 0)), text(at(n, 1))))
        else {
            continue;
        };
        let name = schematic.clone();
        let before = d.total;
        let pairs = |key: &str| {
            list(cell.get(key))
                .iter()
                .flat_map(|group| {
                    let (a, b) = (list(Some(at(group, 0))), list(Some(at(group, 1))));
                    (0..a.len().max(b.len())).map(|i| (a.get(i), b.get(i)))
                })
                .collect::<Vec<_>>()
        };
        for (kind, key) in [
            (DifferenceKind::Net, "badnets"),
            (DifferenceKind::Device, "badelements"),
        ] {
            for (a, b) in pairs(key) {
                let (la, sa) = (named(a), named(b));
                let detail = match kind {
                    DifferenceKind::Net => format!(
                        "layout: {}; schematic: {}",
                        fanout(a, la.is_some()),
                        fanout(b, sa.is_some())
                    ),
                    _ => String::new(),
                };
                d.push(&name, kind, la, sa, detail);
            }
        }
        for pair in list(cell.get("properties")) {
            let (a, b) = (at(pair, 0), at(pair, 1));
            let (pa, pb) = (list(Some(at(a, 1))), list(Some(at(b, 1))));
            let value = |of: &[Value], i: usize| {
                let v = of.get(i);
                let part = |n| v.and_then(|v| text(at(v, n))).unwrap_or_default();
                (part(0), part(1))
            };
            let detail: Vec<String> = (0..pa.len().max(pb.len()))
                .map(|i| {
                    let ((na, va), (nb, vb)) = (value(pa, i), value(pb, i));
                    let n = if na.is_empty() { nb } else { na };
                    format!("{n}: layout {va}, schematic {vb}")
                })
                .collect();
            d.push(
                &name,
                DifferenceKind::Property,
                named(Some(a)),
                named(Some(b)),
                detail.join("; "),
            );
        }
        // With different nets, the pins differ as a consequence. Only on their own are they news.
        if d.total == before
            && let Some(pins) = cell.get("pins")
        {
            let (a, b) = (list(Some(at(pins, 0))), list(Some(at(pins, 1))));
            for i in 0..a.len().max(b.len()) {
                let (pa, pb) = (real(a.get(i)), real(b.get(i)));
                let same = match (&pa, &pb) {
                    (Some(x), Some(y)) => x.eq_ignore_ascii_case(y),
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    d.push(&name, DifferenceKind::Pin, pa, pb, String::new());
                }
            }
        }
        let count = |side| {
            list(cell.get("devices").map(|v| at(v, side)))
                .iter()
                .filter_map(|v| at(v, 1).as_u64())
                .sum()
        };
        d.devices = (count(0), count(1));
        let nets = |side| {
            cell.get("nets")
                .and_then(|v| at(v, side).as_u64())
                .unwrap_or(0)
        };
        d.nets = (nets(0), nets(1));
        d.top = Some((layout, schematic));
    }
    Ok(d)
}

impl Details {
    fn push(
        &mut self,
        cell: &str,
        kind: DifferenceKind,
        layout: Option<String>,
        schematic: Option<String>,
        detail: String,
    ) {
        if layout.is_none() && schematic.is_none() {
            return;
        }
        self.total += 1;
        if self.differences.len() < MAX_DIFFERENCES {
            self.differences.push(Difference {
                cell: cell.to_owned(),
                kind,
                layout,
                schematic,
                detail,
            });
        }
    }
}

fn at(v: &Value, i: usize) -> &Value {
    v.get(i).unwrap_or(&Value::Null)
}

fn list(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A name, unless it is one of Netgen's stand-ins such as `(no matching net)`.
fn real(v: Option<&Value>) -> Option<String> {
    v.and_then(text)
        .filter(|s| !s.is_empty() && !s.starts_with("(no "))
}

/// The name in a `[name, details]` pair.
fn named(v: Option<&Value>) -> Option<String> {
    real(v.map(|v| at(v, 0)))
}

/// `[["nfet", "1|3", 2]]` as `nfet/1|3 x2`.
fn fanout(net: Option<&Value>, exists: bool) -> String {
    if !exists {
        return "no such net".to_owned();
    }
    let parts: Vec<String> = list(net.map(|n| at(n, 1)))
        .iter()
        .take(12)
        .filter_map(|f| {
            let (device, pin) = (text(at(f, 0))?, text(at(f, 1))?);
            let n = at(f, 2).as_u64().unwrap_or(1);
            Some(match n {
                1 => format!("{device}/{pin}"),
                n => format!("{device}/{pin} x{n}"),
            })
        })
        .collect();
    if parts.is_empty() {
        "no connections".to_owned()
    } else {
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_good_words_are_a_match() {
        let verdict = |tail: &str| parse_summary(&format!("...\nFinal result: {tail}\n")).verdict;
        for good in [
            "Circuits match uniquely.\n.",
            "\nCircuits match with 2 symmetries.\nPort matching may fail to disambiguate symmetries.",
        ] {
            assert_eq!(verdict(good), Verdict::Match, "{good}");
        }
        for bad in [
            "Circuits match uniquely.\nProperty errors were found.",
            "Circuits match uniquely with port errors.",
            "Circuits match uniquely.\n\nThe following subcells failed to match:\n inv(1)",
            "Netlists do not match.",
            "Top level cell failed pin matching.",
        ] {
            assert_eq!(verdict(bad), Verdict::Mismatch, "{bad}");
        }
        assert_eq!(verdict(""), Verdict::Unknown);
        assert_eq!(
            verdict("Circuits match uniquely.\nSomething new."),
            Verdict::Unknown
        );
        assert_eq!(parse_summary("no result").verdict, Verdict::Unknown);
    }

    /// Cut from real reports: a changed width, a deleted transistor, a renamed pin.
    #[test]
    fn differences_name_both_sides() -> Result<(), String> {
        let width = r#"[{"pins":[["1"],["1"]]},{"name":["inv","inv"],"devices":[[["p",1],["n",1]],[["p",1],["n",1]]],
            "nets":[6,6],"badnets":[],"badelements":[],
            "properties":[[["n:1",[["w","0.65"]]],["n:M1",[["w","0.7"]]]]],"pins":[["A"],["A"]]}]"#;
        let d = parse_details(width)?;
        assert_eq!((d.devices, d.nets, d.total), ((2, 2), (6, 6), 1));
        let first = d.differences.first().ok_or("none")?;
        assert_eq!(first.schematic.as_deref(), Some("n:M1"));
        assert_eq!(first.detail, "w: layout 0.65, schematic 0.7");

        let deleted = r#"[{"name":["inv","inv"],"badnets":[[[["Y",[["p","1|3",1]]]],[["(no matching net)",[["","",0]]]]]],
            "badelements":[[[["p:0",[["1",2]]]],[["(no matching instance)",[["",0]]]]]],
            "pins":[["Y"],["(no matching pin)"]]}]"#;
        let d = parse_details(deleted)?;
        let kinds: Vec<_> = d
            .differences
            .iter()
            .map(|d| (d.kind, &d.schematic))
            .collect();
        assert_eq!(
            kinds,
            [
                (DifferenceKind::Net, &None),
                (DifferenceKind::Device, &None)
            ]
        );

        let pin =
            r#"[{"name":["inv","inv"],"badnets":[],"pins":[["Y","a"],["(no matching pin)","A"]]}]"#;
        let d = parse_details(pin)?;
        assert_eq!(d.differences.len(), 1);
        assert!(parse_details("{").is_err());
        Ok(())
    }
}
