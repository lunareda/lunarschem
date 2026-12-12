// SPDX-License-Identifier: GPL-3.0-or-later
//! Design rule checks: does the drawing keep to the factory's minimum sizes and distances?

use std::collections::BTreeMap;

use ferroschem_layout_view::{Marker, MarkerShape, parse_lyrdb};
use serde::Serialize;

use crate::files::{LayoutFormat, LayoutSource};
use crate::host::{RUN_DIR, Tool, ToolHost, ToolOutput, ToolRequest};
use crate::{Pdk, VerifyError, magic};

/// The outcome of a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DrcStatus {
    /// Every rule ran on the whole layout and none was broken.
    Clean,
    Violations,
    /// The check did not finish or skipped something. There may be violations nobody has seen.
    Incomplete,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DrcRule {
    pub rule: String,
    pub description: String,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DrcReport {
    pub tool: Tool,
    pub cell: String,
    pub status: DrcStatus,
    /// Broken places over all rules, without waived ones.
    pub violations: usize,
    pub waived: usize,
    /// Broken rules, most broken first.
    pub rules: Vec<DrcRule>,
    /// Rules that were checked; Magic does not say.
    pub rules_checked: Option<usize>,
    /// Why the check is incomplete.
    pub problems: Vec<String>,
    pub notes: Vec<String>,
    pub duration_ms: u64,
    /// Where the violations are, in micrometres of the cell each marker names.
    #[serde(skip)]
    pub markers: Vec<Marker>,
    #[serde(skip)]
    pub log: String,
}

impl DrcReport {
    fn new(tool: Tool, cell: &str, out: &ToolOutput) -> Self {
        Self {
            tool,
            cell: cell.to_owned(),
            status: DrcStatus::Incomplete,
            violations: 0,
            waived: 0,
            rules: Vec::new(),
            rules_checked: None,
            problems: Vec::new(),
            notes: Vec::new(),
            duration_ms: out.duration_ms,
            markers: Vec::new(),
            log: out.log.clone(),
        }
    }

    fn finish(mut self, descriptions: &BTreeMap<String, String>) -> Self {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for m in self.markers.iter().filter(|m| !m.waived) {
            *counts.entry(m.rule.as_str()).or_default() += 1;
        }
        self.rules = counts
            .into_iter()
            .map(|(rule, count)| DrcRule {
                rule: rule.to_owned(),
                description: descriptions.get(rule).cloned().unwrap_or_default(),
                count,
            })
            .collect();
        self.rules.sort_by_key(|r| std::cmp::Reverse(r.count));
        self.status = if !self.problems.is_empty() {
            DrcStatus::Incomplete
        } else if self.violations > 0 {
            DrcStatus::Violations
        } else {
            DrcStatus::Clean
        };
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrcOptions {
    pub timeout_ms: u64,
    /// Extra variables for a KLayout deck, over the PDK's defaults.
    pub deck_options: BTreeMap<String, String>,
    /// A KLayout deck to use instead of the PDK's.
    pub deck: Option<String>,
    /// Shapes and references drawn in the cell itself.
    pub own_items: usize,
}

/// Magic's `gds flatten true` moves cells of up to 10 shapes into their parents. It does the same to the
/// top cell, which has no parent: the cell is then empty and reads as clean. Stay well above that limit.
const FLATTEN_ABOVE: usize = 100;

/// Check `cell` with a KLayout rule deck.
///
/// # Errors
/// When the run cannot start or runs out of time. A run that fails is an incomplete report.
pub fn run_klayout_drc(
    host: &dyn ToolHost,
    source: &LayoutSource,
    pdk: &Pdk,
    cell: &str,
    options: &DrcOptions,
) -> Result<DrcReport, VerifyError> {
    if source.format != LayoutFormat::Gds {
        return Err(VerifyError::Invalid(
            "the KLayout decks check GDSII files; use Magic for a .mag layout".to_owned(),
        ));
    }
    let deck = match &options.deck {
        Some(d) => host.resolve(d).ok_or_else(|| VerifyError::File {
            path: d.clone(),
            reason: "no such file".to_owned(),
        })?,
        None => pdk.klayout_drc.clone().ok_or_else(|| {
            VerifyError::Invalid(format!("PDK `{}` has no KLayout DRC deck", pdk.name))
        })?,
    };
    // Decks name the same things differently; a variable a deck does not know is ignored.
    let mut vars: BTreeMap<String, String> = [
        ("input", format!("{RUN_DIR}/design.gds")),
        ("report", format!("{RUN_DIR}/report.lyrdb")),
        ("log", format!("{RUN_DIR}/deck.log")),
        ("topcell", cell.to_owned()),
        ("top_cell", cell.to_owned()),
    ]
    .map(|(k, v)| (k.to_owned(), v))
    .into();
    if pdk.name.starts_with("sky130") {
        // This deck leaves out the rules for transistors, metal and grid unless asked.
        for group in ["feol", "beol", "offgrid"] {
            vars.insert(group.to_owned(), "true".to_owned());
        }
    }
    if pdk.name.starts_with("gf180mcu") {
        vars.insert("variant".to_owned(), pdk.name.clone());
    }
    vars.extend(options.deck_options.clone());

    let mut request = ToolRequest::new(Tool::Klayout);
    request.timeout_ms = options.timeout_ms;
    request.args = vec!["-b".to_owned(), "-r".to_owned(), deck];
    for (name, value) in &vars {
        request.args.push("-rd".to_owned());
        request.args.push(format!("{name}={value}"));
    }
    request.env = [
        ("PDK_ROOT".to_owned(), pdk.root.clone()),
        ("PDK".to_owned(), pdk.name.clone()),
    ]
    .into();
    request.links = vec![("design.gds".to_owned(), source.path.clone())];
    request.outputs = vec!["report.lyrdb".to_owned()];
    let out = host.run(&request)?;
    Ok(klayout_report(cell, &out))
}

fn klayout_report(cell: &str, out: &ToolOutput) -> DrcReport {
    let mut report = DrcReport::new(Tool::Klayout, cell, out);
    if out.exit_code != Some(0) {
        report.problems.push(match out.exit_code {
            Some(code) => format!("KLayout ended with exit code {code}"),
            None => "KLayout crashed".to_owned(),
        });
        report.problems.extend(klayout_errors(&out.log));
    }
    let db = match out.text("report.lyrdb").map(|t| parse_lyrdb(&t)) {
        Some(Ok(db)) => db,
        Some(Err(e)) => {
            report.problems.push(format!("broken report: {e}"));
            return report.finish(&BTreeMap::new());
        }
        None => {
            report.problems.push("no report was written".to_owned());
            return report.finish(&BTreeMap::new());
        }
    };
    if db.rules.is_empty() {
        report.problems.push("the deck checked no rules".to_owned());
    }
    if db.top_cell != cell {
        report
            .problems
            .push(format!("cell `{}` was checked instead", db.top_cell));
    }
    report.rules_checked = Some(db.rules.len());
    report.waived = db.markers.iter().filter(|m| m.waived).count();
    // Places beyond the number kept are counted, so the total stays right.
    report.violations = db.total.saturating_sub(report.waived);
    if db.total > db.markers.len() {
        report.notes.push(format!(
            "{} of {} places are listed",
            db.markers.len(),
            db.total
        ));
    }
    report.markers = db.markers;
    report.finish(&db.rules.into_iter().collect())
}

/// The lines of KLayout's log that say what went wrong.
pub(crate) fn klayout_errors(log: &str) -> Vec<String> {
    let mut out: Vec<String> = log
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("ERROR") || l.contains("SyntaxError") || l.contains("Error:"))
        .take(5)
        .map(str::to_owned)
        .collect();
    out.dedup();
    if out.iter().any(|l| l.contains("SyntaxError")) {
        out.push(
            "the deck is written for a newer Ruby than this KLayout contains; \
             use a KLayout build with Ruby 3, or Magic"
                .to_owned(),
        );
    }
    out
}

/// Check `cell` with Magic and its complete rule set.
///
/// # Errors
/// As [`run_klayout_drc`].
pub fn run_magic_drc(
    host: &dyn ToolHost,
    source: &LayoutSource,
    pdk: &Pdk,
    cell: &str,
    options: &DrcOptions,
) -> Result<DrcReport, VerifyError> {
    let load = magic::load_steps(source, pdk, cell, options.own_items > FLATTEN_ABOVE)?;
    // `drc(full)` is the sign-off rule set; the default one is made for speed while drawing.
    // Magic marks a shape that is too thin just outside it, and lists only marks inside the box. With
    // the box around the cell, a thin wire along the cell's edge goes unseen, so the box is made larger.
    let steps = format!(
        "drc euclidean on\ndrc style drc(full)\n\
         if {{[drc list style] ne \"drc(full)\"}} {{ error \"the PDK has no complete DRC rules\" }}\n\
         drc on\n{load}\
         box grow center 4000i\ndrc check\ndrc catchup\n\
         set fs_scale [cif scale out]\n\
         foreach {{fs_why fs_boxes}} [drc listall why] {{\n\
         puts $fs_out \"rule\\t$fs_why\"\n\
         foreach b $fs_boxes {{\n\
         puts $fs_out \"box\\t[expr {{$fs_scale * [lindex $b 0]}}]\\t[expr {{$fs_scale * [lindex $b 1]}}]\\t[expr {{$fs_scale * [lindex $b 2]}}]\\t[expr {{$fs_scale * [lindex $b 3]}}]\"\n\
         }}\n}}\n"
    );
    let out = magic::run(host, source, pdk, &steps, &[], options.timeout_ms)?;
    Ok(magic_report(cell, &out))
}

fn magic_report(cell: &str, out: &ToolOutput) -> DrcReport {
    let mut report = DrcReport::new(Tool::Magic, cell, out);
    let found = magic::findings(out);
    report.problems = found.problems;
    report.notes = found.notes;
    let mut descriptions = BTreeMap::new();
    let mut rule = String::new();
    for line in out.text(magic::RESULT).unwrap_or_default().lines() {
        if let Some(why) = line.strip_prefix("rule\t") {
            let (name, text) = split_rule(why);
            descriptions.insert(name.clone(), text);
            rule = name;
        } else if let Some(numbers) = line.strip_prefix("box\t") {
            let n: Vec<f64> = numbers
                .split('\t')
                .filter_map(|v| v.parse().ok())
                .map(|v: f64| (v * 1e5).round() / 1e5)
                .collect();
            let &[x0, y0, x1, y1] = n.as_slice() else {
                report
                    .problems
                    .push(format!("cannot read a violation: {line}"));
                continue;
            };
            report.violations += 1;
            if report.markers.len() < ferroschem_layout_view::lyrdb::MAX_MARKERS {
                report.markers.push(Marker {
                    rule: rule.clone(),
                    cell: cell.to_owned(),
                    shapes: vec![MarkerShape::Polygon(vec![
                        (x0, y0),
                        (x1, y0),
                        (x1, y1),
                        (x0, y1),
                    ])],
                    waived: false,
                });
            }
        }
    }
    report.finish(&descriptions)
}

/// `Metal1 width < 0.14um (met1.1)` names its rule at the end. Without a name the text serves as one.
fn split_rule(why: &str) -> (String, String) {
    let why = why.trim();
    match why.strip_suffix(')').and_then(|w| w.rsplit_once('(')) {
        Some((text, name)) if !name.is_empty() => (name.to_owned(), text.trim().to_owned()),
        _ => (why.to_owned(), why.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(exit_code: i32, log: &str, files: &[(&str, &str)]) -> ToolOutput {
        ToolOutput {
            exit_code: Some(exit_code),
            log: log.to_owned(),
            files: files
                .iter()
                .map(|(n, t)| ((*n).to_owned(), t.as_bytes().to_vec()))
                .collect(),
            duration_ms: 1,
        }
    }

    #[test]
    fn magic_reports_are_clean_only_when_the_run_was_complete() {
        let start =
            "Error parsing rc file: couldn't be read\nLoading \"run.tcl\" from command line.\n";
        let clean = magic_report("top", &output(0, start, &[(magic::RESULT, "done\n")]));
        assert_eq!(clean.status, DrcStatus::Clean);

        let found = "rule\tMetal1 width < 0.14um (met1.1)\nbox\t0.05\t0\t0.1\t1\ndone\n";
        let found = magic_report("top", &output(0, start, &[(magic::RESULT, found)]));
        assert_eq!(found.status, DrcStatus::Violations);
        assert_eq!(found.rules.first().map(|r| r.rule.as_str()), Some("met1.1"));

        // Remarks about a GDSII cell are not all equal.
        let remark = |cell: &str, what: &str| {
            let log =
                format!("{start}Error while reading cell \"{cell}\" (byte position 9): {what}\n");
            let r = magic_report("top", &output(0, &log, &[(magic::RESULT, "done\n")]));
            (r.status, r.notes.len())
        };
        let layer = "Unknown layer/datatype in boundary, layer=0 type=0";
        assert_eq!(remark("$$$CONTEXT_INFO$$$", layer), (DrcStatus::Clean, 0));
        assert_eq!(remark("top", layer), (DrcStatus::Clean, 1));
        assert_eq!(remark("top", "Unexpected end"), (DrcStatus::Incomplete, 0));

        // What Magic leaves behind when it was killed, hit an error, or lacks part of the layout.
        let missing = format!("{start}File /d/ghost.mag couldn't be read\n");
        for (log, files) in [
            (start, vec![]),
            (start, vec![(magic::RESULT, "")]),
            (start, vec![(magic::RESULT, "error\tthe cell is empty\n")]),
            (missing.as_str(), vec![(magic::RESULT, "done\n")]),
        ] {
            let r = magic_report("top", &output(0, log, &files));
            assert_eq!(r.status, DrcStatus::Incomplete, "{log} {files:?}");
        }
    }

    #[test]
    fn klayout_reports_are_clean_only_when_rules_ran_on_the_right_cell() {
        let db = |top: &str, rules: &str| {
            format!(
                "<report-database><top-cell>{top}</top-cell><categories>{rules}</categories><items></items></report-database>"
            )
        };
        let rule = "<category><name>m1.1</name><description>width</description></category>";
        let good = db("top", rule);
        let r = klayout_report("top", &output(0, "", &[("report.lyrdb", &good)]));
        assert_eq!((r.status, r.rules_checked), (DrcStatus::Clean, Some(1)));

        let cases = [
            output(1, "ERROR: SyntaxError", &[("report.lyrdb", &good)]),
            output(0, "", &[]),
            output(0, "", &[("report.lyrdb", good.get(..90).unwrap_or(""))]),
            output(0, "", &[("report.lyrdb", &db("top", ""))]),
            output(0, "", &[("report.lyrdb", &db("other", rule))]),
        ];
        for out in &cases {
            assert_eq!(klayout_report("top", out).status, DrcStatus::Incomplete);
        }
    }
}
