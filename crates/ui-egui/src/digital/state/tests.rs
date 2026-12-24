// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for the Digital panel state: paths, run settings, jumps and find.

use super::*;

fn diag(file: &str, line: u32) -> Diagnostic {
    Diagnostic {
        file: Some(file.to_owned()),
        line: Some(line),
        column: None,
        severity: Severity::Error,
        message: "syntax error".to_owned(),
        code: None,
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= b.abs() * 1e-9
}

#[test]
fn run_times_read_with_and_without_units() {
    assert_eq!(parse_run_time(""), Ok(None));
    assert_eq!(parse_run_time("   "), Ok(None));
    let cases = [
        ("10u", 10e-6),
        ("10us", 10e-6),
        ("250 ns", 250e-9),
        ("1.5ms", 1.5e-3),
        ("2e-6", 2e-6),
        ("3E2p", 3e-10),
        ("7µs", 7e-6),
        ("1", 1.0),
    ];
    for (text, want) in cases {
        let got = parse_run_time(text).ok().flatten();
        assert!(got.is_some_and(|g| close(g, want)), "{text} gave {got:?}");
    }
    for bad in ["10x", "ns", "0", "-5n", "1..2u"] {
        assert!(parse_run_time(bad).is_err(), "{bad} was taken");
    }
}

#[test]
fn files_outside_the_project_are_refused_and_same_paths_replace() {
    let mut state = DigitalUiState::default();
    for bad in ["/etc/passwd", "../up.v", "a/../../b.v", "", "a//b.v"] {
        assert!(state.add_file(bad, String::new(), None).is_err(), "{bad}");
    }
    assert_eq!(
        state.add_file("./rtl\\top.v", "module a;".into(), None),
        Ok(0)
    );
    assert_eq!(
        state.files.first().map(|f| f.path.as_str()),
        Some("rtl/top.v")
    );
    assert_eq!(state.add_file("tb.v", "module tb;".into(), None), Ok(1));
    assert_eq!(state.add_file("rtl/top.v", "module b;".into(), None), Ok(0));
    assert_eq!(state.files.len(), 2);
    assert_eq!(state.active, 0);
    assert_eq!(
        state.active_file().map(|f| f.text.as_str()),
        Some("module b;")
    );
    let big = "x".repeat(MAX_SOURCE_BYTES + 1);
    assert!(state.add_file("big.v", big, None).is_err());

    let first = state.new_file();
    let second = state.new_file();
    assert_eq!(first, Ok(2));
    assert_eq!(second, Ok(3));
    assert_eq!(
        state.files.get(3).map(|f| f.path.as_str()),
        Some("testbench_2.v")
    );
    assert!(state.files.get(3).is_some_and(DigitalFile::is_dirty));
    let last = state.files.get(3).map_or(0, |f| f.id);
    state.remove_file(last);
    assert_eq!(state.active, 2);
}

#[test]
fn run_settings_become_command_parameters() {
    let mut state = DigitalUiState::default();
    let _ = state.add_file("tb.v", "module tb; endmodule".into(), None);
    state.simulator = DigitalSimChoice::Verilator;
    state.top = Some("tb".into());
    state.dump = DumpFormat::Vcd;
    state.end_time = "20ns".into();
    state.trusted = true;
    let params = state.run_params().unwrap_or_default();
    assert_eq!(params["simulator"], "verilator");
    assert_eq!(params["top"], "tb");
    assert_eq!(params["dump"], "vcd");
    assert_eq!(params["trusted"], true);
    assert!(params["end_time"].as_f64().is_some_and(|t| close(t, 20e-9)));
    assert_eq!(params["files"][0]["path"], "tb.v");

    state.simulator = DigitalSimChoice::Auto;
    state.end_time.clear();
    let params = state.run_params().unwrap_or_default();
    assert!(params.get("simulator").is_none());
    assert!(params.get("end_time").is_none());
    state.end_time = "soon".into();
    assert!(state.run_params().is_err());
}

#[test]
fn messages_jump_to_their_file_and_line() {
    let mut state = DigitalUiState::default();
    let _ = state.add_file("rtl/counter.v", "a\nb\nc\nd\n".into(), None);
    let _ = state.add_file("tb.v", "one\ntwo\n".into(), None);
    let _ = state.add_file("sim/x/top.v", "t".into(), None);
    let _ = state.add_file("other/top.v", "t".into(), None);

    assert!(state.jump_to(&diag("/tmp/build/rtl/counter.v", 3)));
    assert_eq!(state.active, 0);
    assert_eq!(state.select, Some((4, 4)));
    assert_eq!(state.last_jump, Some(("rtl/counter.v".to_owned(), 3)));

    assert_eq!(state.diagnostic_target(&diag("tb.v", 0)), Some((1, 1)));
    assert_eq!(
        state.diagnostic_target(&diag("C:\\work\\tb.v", 2)),
        Some((1, 2))
    );
    // Two open files share the base name, so a bare name points nowhere.
    assert_eq!(state.diagnostic_target(&diag("top.v", 1)), None);
    assert!(!state.jump_to(&diag("missing.v", 1)));
    state.diagnostics = vec![diag("rtl/counter.v", 2), diag("tb.v", 1), diag("top.v", 1)];
    assert_eq!(state.line_marks(0), vec![(2, Severity::Error)]);
    assert_eq!(state.line_marks(1), vec![(1, Severity::Error)]);
    assert!(state.line_marks(2).is_empty());
    let mut no_line = diag("tb.v", 1);
    no_line.line = None;
    assert_eq!(state.diagnostic_target(&no_line), None);
}

#[test]
fn line_starts_count_characters_not_bytes() {
    let text = "µ\nβγ\nlast";
    assert_eq!(line_start_char(text, 0), 0);
    assert_eq!(line_start_char(text, 1), 0);
    assert_eq!(line_start_char(text, 2), 2);
    assert_eq!(line_start_char(text, 3), 5);
    assert_eq!(line_start_char(text, 99), text.chars().count());
}

#[test]
fn find_ignores_case_and_wraps() {
    let mut state = DigitalUiState::default();
    let _ = state.add_file("tb.v", "Clk clk CLK".into(), None);
    state.find = "clk".into();
    assert!(state.find_next());
    assert_eq!(state.select, Some((0, 3)));
    assert!(state.find_next());
    assert_eq!(state.select, Some((4, 7)));
    assert!(state.find_next());
    assert_eq!(state.select, Some((8, 11)));
    assert!(state.find_next());
    assert_eq!(state.select, Some((0, 3)));
    state.find = "reset".into();
    assert!(!state.find_next());
    state.find.clear();
    assert!(!state.find_next());
}
