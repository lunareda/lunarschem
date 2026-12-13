// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `drc` that use its private items.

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
    let start = "Error parsing rc file: couldn't be read\nLoading \"run.tcl\" from command line.\n";
    let clean = magic_report("top", &output(0, start, &[(magic::RESULT, "done\n")]));
    assert_eq!(clean.status, DrcStatus::Clean);

    let found = "rule\tMetal1 width < 0.14um (met1.1)\nbox\t0.05\t0\t0.1\t1\ndone\n";
    let found = magic_report("top", &output(0, start, &[(magic::RESULT, found)]));
    assert_eq!(found.status, DrcStatus::Violations);
    assert_eq!(found.rules.first().map(|r| r.rule.as_str()), Some("met1.1"));

    // Remarks about a GDSII cell are not all equal.
    let remark = |cell: &str, what: &str| {
        let log = format!("{start}Error while reading cell \"{cell}\" (byte position 9): {what}\n");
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
