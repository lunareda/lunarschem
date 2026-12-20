// SPDX-License-Identifier: GPL-3.0-or-later
//! Layout versus schematic with stand-ins for the layout tools: what they are asked, and what is made
//! of their answers.

use std::sync::Mutex;

use ferroschem_verify::{
    DifferenceKind, LayoutSource, LvsOptions, LvsReport, LvsStatus, Pdk, SchematicNetlist, Tool,
    ToolHost, ToolOutput, ToolRequest, VerifyError, run_klayout_lvs, run_lvs,
};

/// Answers every KLayout run with `klayout`, and remembers what the tools were asked.
#[derive(Debug, Default)]
struct Tools {
    klayout: ToolOutput,
    requests: Mutex<Vec<ToolRequest>>,
}

impl ToolHost for Tools {
    fn read_file(&self, _path: &str, _max: usize) -> Result<Vec<u8>, VerifyError> {
        Ok(b"lappend devices nfet".to_vec())
    }
    fn resolve(&self, path: &str) -> Option<String> {
        Some(path.to_owned())
    }
    fn list_dir(&self, _path: &str) -> Vec<String> {
        Vec::new()
    }
    fn var(&self, _name: &str) -> Option<String> {
        None
    }
    fn run(&self, request: &ToolRequest) -> Result<ToolOutput, VerifyError> {
        if let Ok(mut r) = self.requests.lock() {
            r.push(request.clone());
        }
        let file = |name: &str, text: &str| (name.to_owned(), text.as_bytes().to_vec());
        Ok(match request.tool {
            Tool::Klayout => self.klayout.clone(),
            Tool::Magic => ToolOutput {
                exit_code: Some(0),
                files: [
                    file("ferroschem_result.txt", "done\n"),
                    file("layout.spice", NETLIST),
                ]
                .into(),
                ..ToolOutput::default()
            },
            Tool::Netgen => ToolOutput {
                exit_code: Some(0),
                files: [
                    file(
                        "comp.out",
                        "Final result: Circuits match uniquely.\n",
                    ),
                    file(
                        "comp.json",
                        r#"[{"name":["top","top"],"devices":[[["nfet",1]],[["nfet",1]]],"nets":[2,2]}]"#,
                    ),
                ]
                .into(),
                ..ToolOutput::default()
            },
        })
    }
}

const NETLIST: &str = ".subckt top a b\nXM1 a b b b nfet L=1\n.ends\n";

fn pdk(name: &str) -> Pdk {
    Pdk {
        name: name.to_owned(),
        root: "/pdk".to_owned(),
        tech: name.to_owned(),
        lambda_um: 0.01,
        magic_rc: Some("/pdk/magicrc".to_owned()),
        netgen_setup: Some("/pdk/its setup.tcl".to_owned()),
        klayout_drc: None,
        klayout_lvs: Some("/pdk/deck.lvs".to_owned()),
        layer_properties: None,
        mag_dirs: Vec::new(),
        cell_netlists: Vec::new(),
    }
}

fn gds() -> Result<LayoutSource, VerifyError> {
    LayoutSource::find(&Tools::default(), "/d/top.gds")
}

const fn schematic(spice: &str) -> SchematicNetlist<'_> {
    SchematicNetlist { spice, cell: "top" }
}

/// The newer IHP symbols say whether a device takes part in a mismatch simulation. No layout holds
/// that, so every device differed.
#[test]
fn netgen_ignores_the_simulation_flag_of_ihp_devices() -> Result<(), VerifyError> {
    for (name, own) in [("ihp-sg13g2", true), ("sky130A", false)] {
        let tools = Tools::default();
        let options = LvsOptions::default();
        let report = run_lvs(
            &tools,
            &gds()?,
            &pdk(name),
            "top",
            schematic(NETLIST),
            &options,
        )?;
        assert_eq!(report.status, LvsStatus::Match, "{report:?}");
        let requests = tools.requests.lock().map(|r| r.clone()).unwrap_or_default();
        let netgen = requests.iter().find(|r| r.tool == Tool::Netgen);
        let setup = netgen
            .and_then(|r| r.files.iter().find(|(n, _)| n == "setup.tcl"))
            .map(|(_, text)| String::from_utf8_lossy(text).into_owned());
        assert_eq!(setup.is_some(), own, "{name}");
        if let Some(setup) = setup {
            assert!(setup.starts_with("source {/pdk/its setup.tcl}"), "{setup}");
            assert!(setup.contains("delete mm_ok"), "{setup}");
        }
    }
    Ok(())
}

const EQUAL: &str = "Z(X(top TOP 1 Z(N(1 1 1) N(2 2 1) P(0 0 1) P(1 1 1) D(1 1 1))))";

fn klayout(
    spice: &str,
    pairs: &str,
    log: &str,
    exit_code: Option<i32>,
) -> Result<LvsReport, VerifyError> {
    let circuit = |name: &str, device: &str| {
        format!("K(NFET MOS4) X({name} N(1 I(a)) N(2 I(b)) P(1 I(a)) P(2 I(b)) D(1 {device}))")
    };
    let report = format!(
        "#%lvsdb-klayout\nJ({})\nH({})\n{pairs}\n",
        circuit("top", "D$nfet E(L 1)"),
        circuit("TOP", "NFET I(M1) E(L 2)")
    );
    let tools = Tools {
        klayout: ToolOutput {
            exit_code,
            log: log.to_owned(),
            files: [("report.lvsdb".to_owned(), report.into_bytes())].into(),
            duration_ms: 1,
        },
        ..Tools::default()
    };
    let options = LvsOptions::default();
    run_klayout_lvs(
        &tools,
        &gds()?,
        &pdk("gf180mcuD"),
        "top",
        schematic(spice),
        &options,
    )
}

const SAYS_EQUAL: &str = "INFO : Congratulations! Netlists match.\n";

/// The decks end with exit code 0 also after a mismatch, and KLayout drops empty cells silently.
#[test]
fn klayout_matches_only_when_everything_agrees() -> Result<(), VerifyError> {
    let good = klayout(NETLIST, EQUAL, SAYS_EQUAL, Some(0))?;
    assert_eq!(good.status, LvsStatus::Match, "{good:?}");

    let ghost = NETLIST.replace(".ends", "X2 a ghost\n.ends");
    let skipped = EQUAL.replace("TOP 1", "TOP S");
    let other_cell = EQUAL.replace("X(top TOP", "X(sub SUB");
    for (why, spice, pairs, log, exit) in [
        ("stopped early", NETLIST, "", SAYS_EQUAL, Some(0)),
        ("cut report", NETLIST, "Z(X(top TOP 1", SAYS_EQUAL, Some(0)),
        ("nothing paired", NETLIST, "Z()", SAYS_EQUAL, Some(0)),
        ("other cell", NETLIST, &other_cell, SAYS_EQUAL, Some(0)),
        ("not compared", NETLIST, &skipped, SAYS_EQUAL, Some(0)),
        ("no closing words", NETLIST, EQUAL, "", Some(0)),
        (
            "deck disagrees",
            NETLIST,
            EQUAL,
            "Netlists don't match",
            Some(0),
        ),
        ("failed", NETLIST, EQUAL, SAYS_EQUAL, Some(1)),
        ("crashed", NETLIST, EQUAL, SAYS_EQUAL, None),
        ("cell without contents", &ghost, EQUAL, SAYS_EQUAL, Some(0)),
    ] {
        let report = klayout(spice, pairs, log, exit)?;
        assert_eq!(report.status, LvsStatus::Incomplete, "{why}: {report:?}");
        assert!(!report.problems.is_empty(), "{why}");
    }

    let wrong_size = EQUAL
        .replace("TOP 1", "TOP X")
        .replace("D(1 1 1)", "D(1 1 W)");
    let report = klayout(
        NETLIST,
        &wrong_size,
        "ERROR : Netlists don't match\n",
        Some(0),
    )?;
    assert_eq!(report.status, LvsStatus::Mismatch);
    let d = report.differences.first();
    assert_eq!(d.map(|d| d.kind), Some(DifferenceKind::Property));
    assert_eq!(d.and_then(|d| d.schematic.as_deref()), Some("NFET:XM1"));
    assert_eq!(
        d.map(|d| d.detail.as_str()),
        Some("L: layout 1, schematic 2")
    );
    Ok(())
}

/// The viewer opens `.gds.gz` layouts, but the check tools are handed plain GDSII only: a check on
/// a compressed layout must stop with a reason instead of feeding a tool bytes it may not read.
#[test]
fn a_compressed_layout_is_found_but_not_handed_to_the_tools() -> Result<(), VerifyError> {
    let tools = Tools::default();
    let source = LayoutSource::find(&tools, "/d/top.gds.gz")?;
    assert_eq!(source.stem, "top");
    assert!(source.is_compressed());
    let run = run_klayout_lvs(
        &tools,
        &source,
        &pdk("gf180mcuD"),
        "top",
        schematic(".subckt top\n.ends\n"),
        &LvsOptions::default(),
    );
    assert!(matches!(run, Err(VerifyError::Invalid(m)) if m.contains("not supported yet")));
    assert!(
        tools.requests.lock().is_ok_and(|r| r.is_empty()),
        "no tool was started"
    );
    Ok(())
}
