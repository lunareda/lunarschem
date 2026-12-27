// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::remote::tests::gds_with_layers;
use crate::sim::test_fixtures::{MockSimBackend, sample_ascii_multiplot};
use lunarlayout_verify::{Tool, ToolOutput, ToolRequest, VerifyError};

/// A PDK, a layout with a cell `sub` placed at (1, 0) um, and a Magic that finds one violation.
#[derive(Debug, Default)]
pub(crate) struct FakeTools {
    /// `/d/layout.gds` and `/d/schematic.spice`, for a check sent from elsewhere.
    pub layout: Vec<u8>,
    pub netlist: Vec<u8>,
    /// `gf180mcuD` is installed too, and `$PDK` names sky130A.
    pub two_pdks: bool,
    /// The layout as it was last handed over in a file of the run's folder.
    pub handed: Mutex<Option<Vec<u8>>>,
    /// Programs started, and how often the layout file was changed by another program.
    pub runs: AtomicU64,
    pub changes: AtomicU64,
}

impl ToolHost for FakeTools {
    fn read_file(&self, path: &str, _max: usize) -> Result<Vec<u8>, VerifyError> {
        match path {
            "/d/top.mag" => {
                Ok(b"magic\ntech sky130A\n<< metal1 >>\nrect 0 0 100 200\n<< end >>\n".to_vec())
            }
            "/d/layout.gds" | "/d/layout/top.gds" => Ok(self.layout.clone()),
            "/d/schematic.spice" => Ok(self.netlist.clone()),
            p if p.ends_with("sky130A_setup.tcl") => Ok(b"lappend devices rpoly".to_vec()),
            _ => Err(VerifyError::File {
                path: path.to_owned(),
                reason: "no such file".to_owned(),
            }),
        }
    }
    fn stamp(&self, path: &str) -> Option<lunarlayout_verify::FileStamp> {
        path.ends_with(".gds")
            .then(|| lunarlayout_verify::FileStamp {
                modified: std::time::UNIX_EPOCH,
                bytes: self.changes.load(Ordering::Relaxed),
            })
    }
    fn resolve(&self, path: &str) -> Option<String> {
        (path.starts_with("/d/")
            || path == "/pdk"
            || path == "/pdk/sky130A/libs.tech"
            || (self.two_pdks && path == "/pdk/gf180mcuD/libs.tech")
            || path.ends_with("gf180mcuD.magicrc")
            || path.ends_with("sky130A.magicrc")
            || path.ends_with("sky130A_setup.tcl"))
        .then(|| path.to_owned())
    }
    fn list_dir(&self, path: &str) -> Vec<String> {
        if path == "/d/layout" {
            vec!["other.gds".to_owned(), "top.gds".to_owned()]
        } else if path == "/pdk" && self.two_pdks {
            vec!["gf180mcuD".to_owned(), "sky130A".to_owned()]
        } else if path == "/pdk" {
            vec!["sky130A".to_owned()]
        } else {
            Vec::new()
        }
    }
    fn var(&self, name: &str) -> Option<String> {
        match name {
            "PDK_ROOT" => Some("/pdk".to_owned()),
            "PDK" if self.two_pdks => Some("sky130A".to_owned()),
            _ => None,
        }
    }
    fn run(&self, request: &ToolRequest) -> Result<ToolOutput, VerifyError> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut handed) = self.handed.lock() {
            let gds = request.files.iter().find(|(name, _)| name == "design.gds");
            *handed = gds.map(|(_, bytes)| bytes.clone());
        }
        let files: Vec<(&str, &str)> = match request.tool {
            Tool::Netgen => vec![
                (
                    "comp.out",
                    "Final result: Circuits match uniquely.\nProperty errors were found.\n",
                ),
                (
                    "comp.json",
                    r#"[{"name":["top","top"],"devices":[[["r",1]],[["r",1]]],"nets":[2,2],
                        "properties":[[["r:0",[["value","1k"]]],["r:1",[["value","2k"]]]]]}]"#,
                ),
            ],
            _ if request.outputs.iter().any(|o| o == "layout.spice") => vec![
                ("lunarlayout_result.txt", "done\n"),
                (
                    "layout.spice",
                    ".subckt top a b\nR0 a b rpoly w=1 l=2\n.ends\n",
                ),
            ],
            _ => vec![(
                "lunarlayout_result.txt",
                "rule\tMetal1 width < 0.14um (met1.1)\nbox\t0\t0\t0.1\t1\ndone\n",
            )],
        };
        Ok(ToolOutput {
            exit_code: Some(0),
            log: String::new(),
            files: files
                .into_iter()
                .map(|(n, t)| (n.to_owned(), t.as_bytes().to_vec()))
                .collect(),
            duration_ms: 1,
        })
    }
}

#[test]
fn drc_reports_rules_and_marks_them_in_the_picture() -> Result<(), EngineError> {
    let mut s = Session::new();
    let params = json!({ "layout": "/d/top.mag" });
    assert!(s.execute("verify.drc.magic", &params).is_err(), "no tools");
    s.set_tool_host(Some(Arc::new(FakeTools::default())));
    let history = s.history().len();
    let report = s.execute("verify.drc.magic", &params)?;
    assert_eq!(report.get("status"), Some(&json!("violations")));
    assert_eq!(report.pointer("/rules/0/rule"), Some(&json!("met1.1")));
    assert_eq!(s.history().len(), history);
    assert_eq!(s.loaded_layout().map(|l| l.markers.len()), Some(1));
    // Opening the same file again, as LVS does, keeps the markers the panel still lists.
    s.execute("layout.load", &json!({ "path": "/d/top.mag" }))?;
    assert_eq!(s.loaded_layout().map(|l| l.markers.len()), Some(1));
    for bad in [
        json!({ "layout": "/d/top.mag", "timeout_s": 0 }),
        json!({ "layout": "/d/top.mag", "pdk": "nope" }),
        json!({ "layout": "/d/top.mag", "deck_options": { "a b": 1 } }),
    ] {
        assert!(s.execute("verify.drc.magic", &bad).is_err(), "{bad}");
    }
    // The KLayout decks need a GDSII file.
    assert!(s.execute("verify.drc.klayout", &params).is_err());
    Ok(())
}

#[test]
fn lvs_names_the_schematic_instance_that_differs() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.set_tool_host(Some(Arc::new(FakeTools::default())));
    s.execute("doc.new", &json!({ "name": "top.sch" }))?;
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "devices/res.sym", "pos": [0, 0], "props": { "name": "R1", "value": "2k" } }),
    )?;
    let history = s.history().len();
    let report = s.execute("verify.lvs.run", &json!({ "layout": "/d/top.mag" }))?;
    assert_eq!(report.get("status"), Some(&json!("mismatch")), "{report}");
    assert_eq!(
        report.pointer("/differences/0/instance"),
        Some(&json!("R1"))
    );
    assert_eq!(s.history().len(), history);

    for bad in [
        json!({ "layout": "/d/top.mag", "tool": "other" }),
        // The KLayout decks need a GDSII file, and only they have variables.
        json!({ "layout": "/d/top.mag", "tool": "klayout" }),
        json!({ "layout": "/d/top.mag", "deck_options": { "run_mode": "flat" } }),
    ] {
        assert!(s.execute("verify.lvs.run", &bad).is_err(), "{bad}");
    }

    // From a library's netlist the circuit named as the layout is taken, not the first one.
    s.set_tool_host(Some(Arc::new(FakeTools {
        netlist: b".subckt other a\n.ends\n.subckt top a b\n.ends\n".to_vec(),
        ..FakeTools::default()
    })));
    let library = json!({ "layout": "/d/top.mag", "schematic_netlist": "/d/schematic.spice" });
    let report = s.execute("verify.lvs.run", &library)?;
    assert_eq!(
        report.get("schematic_cell"),
        Some(&json!("top")),
        "{report}"
    );

    // A symbol nobody can find means the two circuits were not compared completely.
    s.execute(
        "sch.instance.place",
        &json!({ "symbol": "ghost.sym", "pos": [200, 0], "props": { "name": "x9" } }),
    )?;
    let report = s.execute("verify.lvs.run", &json!({ "layout": "/d/top.mag" }))?;
    assert!(report.to_string().contains("ghost.sym"), "{report}");
    Ok(())
}

#[test]
fn extraction_runs_the_testbench_with_and_without_the_wires() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.set_tool_host(Some(Arc::new(FakeTools::default())));
    let extracted = s.execute("verify.pex.extract", &json!({ "layout": "/d/top.mag" }))?;
    assert_eq!(extracted.get("complete"), Some(&json!(true)), "{extracted}");
    assert!(
        s.layout_netlist()
            .is_some_and(|n| n.contains("R0 a b rpoly"))
    );

    let deck = "* tb\n.subckt top b a\nR1 a b 1k\n.ends\nV1 in 0 1\nX1 0 in top\n.op\n.end\n";
    let params = json!({ "layout": "/d/top.mag", "deck": deck });
    assert!(
        s.execute("verify.pex.simulate", &params).is_err(),
        "no simulator"
    );
    s.set_sim_backend(Some(Box::new(MockSimBackend {
        raw: sample_ascii_multiplot().into_bytes(),
    })));
    let report = s.execute("verify.pex.simulate", &params)?;
    assert_eq!(report.pointer("/runs/1/run"), Some(&json!("layout")));
    let labels: Vec<_> = s
        .sim_dataset()
        .map(|d| d.plots.iter().map(|p| p.corner.clone()).collect())
        .unwrap_or_default();
    assert_eq!(labels.len(), 4);
    assert!(labels.contains(&Some("schematic".to_owned())), "{labels:?}");

    // A testbench that never uses the cell would give two equal results.
    let other = json!({ "layout": "/d/top.mag", "deck": "* tb\nV1 in 0 1\n.op\n.end\n" });
    assert!(s.execute("verify.pex.simulate", &other).is_err());

    // An app runs the two decks itself, from the extraction it already has.
    let decks = s.execute("verify.pex.decks", &json!({ "deck": deck }))?;
    assert_eq!(decks.pointer("/runs/1/run"), Some(&json!("layout")));
    let after = decks
        .pointer("/runs/1/deck")
        .and_then(Value::as_str)
        .unwrap_or_default();
    assert!(
        after.contains("rpoly") && !after.contains("R1 a b 1k"),
        "{after}"
    );
    assert!(s.execute("verify.pex.decks", &other).is_err());

    // A pin that the layout does not have used to be passed over.
    let ports = json!({ "deck": deck, "port_map": { "nope": "a" } });
    let refused = s.execute("verify.pex.decks", &ports);
    assert!(refused.is_err_and(|e| e.to_string().contains("no pin `nope`")));
    Ok(())
}

/// Netgen takes the first letter off a name, and the wrong one of `X1`, `V1` and `C1` was selected.
#[test]
fn a_device_of_netgen_is_found_by_its_card() {
    let spice = ".subckt top a b\nX1 a b amp\nV1 a 0 1\nC1 b 0 1p\nM1 a b 0 0 nch w=1\n.ends\n";
    let card = |model: &str| crate::lvs::card_of(spice, model, "1");
    assert_eq!(card("vsrc").as_deref(), Some("V1"));
    assert_eq!(card("c").as_deref(), Some("c1"));
    assert_eq!(card("amp").as_deref(), Some("X1"));
    assert_eq!(card("nch").as_deref(), Some("M1"));
}

/// LunarSchem issue 25: Run with the layouts of the testbench's cells.
#[test]
fn a_run_takes_cells_from_their_layouts_and_extracts_again_only_after_a_change()
-> Result<(), EngineError> {
    let tools = Arc::new(FakeTools {
        layout: gds_with_layers(&[(68, 20)]),
        ..FakeTools::default()
    });
    let mut s = Session::new();
    s.set_tool_host(Some(Arc::clone(&tools) as Arc<dyn ToolHost>));
    s.set_sim_backend(Some(Box::new(MockSimBackend {
        raw: sample_ascii_multiplot().into_bytes(),
    })));
    // The digital block goes with the schematic of the cell, so nothing has to build it.
    let deck = "* tb\n.subckt top b a\nX1 a b inner\n.ends\n\
                .subckt inner b a\nA1 [a] [b] null m\n\
                .model m d_cosim simulation=\"lunar-cosim:gone\"\n.ends\n\
                X1 0 in top\nV1 in 0 1\n.op\n.end\n";
    let mut params = json!({ "deck": deck, "working_dir": "/d", "pdk": "sky130A" });
    let listed = s.execute("sim.layouts.list", &params)?;
    assert_eq!(
        listed["cells"].as_array().map(Vec::len),
        Some(1),
        "{listed}"
    );
    assert_eq!(listed["cells"][0]["layout"], "/d/layout/top.gds");

    params["circuit"] = json!("layout");
    let report = s.execute("sim.run", &params)?;
    assert_eq!(report["layouts"][0]["cell"], "top", "{report}");
    let ran = s.sim_last_deck.clone().unwrap_or_default();
    assert!(
        ran.contains("rpoly") && !ran.contains("lunar-cosim"),
        "{ran}"
    );
    let extracted = || tools.runs.load(Ordering::Relaxed);
    assert_eq!(extracted(), 1);
    s.execute("sim.run", &params)?;
    assert_eq!(extracted(), 1, "the same layout");
    assert!(s.layouts_changed_since_run().is_empty());

    tools.changes.fetch_add(1, Ordering::Relaxed);
    assert_eq!(s.layouts_changed_since_run(), ["top"]);
    s.execute("sim.run", &params)?;
    assert_eq!(extracted(), 2, "the layout changed");

    // The block is not to be had, which the run of the schematic needs.
    params["circuit"] = json!("both");
    assert!(s.execute("sim.run", &params).is_err());
    params["cells"] = json!(["inner"]);
    assert!(s.execute("sim.run", &params).is_err(), "it has no layout");
    // Agents name no files.
    let given = json!({ "layouts": { "top": "/etc/top.gds" } });
    assert!(crate::assistant_param_refusal("sim.run", &given).is_some());
    Ok(())
}

/// The rules of another PDK look at other layers and would call any layout clean.
#[test]
fn a_layout_is_checked_with_the_pdk_it_is_drawn_for() -> Result<(), EngineError> {
    // Contact, poly and the first two metals of GF180MCU.
    let gf180 = gds_with_layers(&[(22, 0), (30, 0), (33, 0), (34, 0), (35, 0), (36, 0)]);
    let host = |two_pdks| FakeTools {
        layout: gf180.clone(),
        two_pdks,
        ..FakeTools::default()
    };
    let mut s = Session::new();
    s.set_tool_host(Some(Arc::new(host(true))));
    let layout = json!({ "layout": "/d/layout.gds" });
    let report = s.execute("verify.drc.magic", &layout)?;
    assert_eq!(report.get("pdk"), Some(&json!("gf180mcuD")), "{report}");

    // The wrong one by name, or none that fits, is refused; the layout still opens.
    let named = json!({ "layout": "/d/layout.gds", "pdk": "sky130A" });
    let refused = s.execute("verify.drc.klayout", &named);
    assert!(refused.is_err_and(|e| e.to_string().contains("drawn for `gf180")));
    s.set_tool_host(Some(Arc::new(host(false))));
    assert!(s.execute("verify.drc.magic", &layout).is_err());
    s.execute(
        "layout.load",
        &json!({ "path": "/d/layout.gds", "pdk": "sky130A" }),
    )?;
    Ok(())
}

/// Checks see what is on screen, in a file or not, and saving keeps the undo history.
#[test]
fn a_drawn_layout_is_checked_before_and_after_it_is_saved() -> Result<(), EngineError> {
    let mut s = Session::new();
    // A browser has no installed PDK, and the rules for drawing are built in.
    let other = |pdk: &str| json!({ "pdk": pdk });
    s.execute("layout.new", &other("gf180mcuD"))?;
    let rules = s.execute("layout.tech.info", &json!({}))?;
    assert_eq!(rules.get("pdk"), Some(&json!("gf180mcu")), "{rules}");
    assert!(s.execute("layout.new", &other("nothing")).is_err());

    let tools = Arc::new(FakeTools::default());
    s.set_tool_host(Some(tools.clone()));
    let handed = |tools: &FakeTools| tools.handed.lock().ok().and_then(|gds| gds.clone());
    let drawn = json!({ "layer": "68/20", "rect": [0, 0, 1, 2] });
    s.execute("layout.new", &json!({ "name": "inv", "cell": "inv" }))?;
    let rules = s.execute("layout.tech.info", &json!({}))?;
    assert_eq!(rules.get("pdk"), Some(&json!("sky130A")), "{rules}");
    s.execute("layout.shape.add", &drawn)?;
    let schematic_steps = s.history().len();

    let report = s.execute("verify.drc.magic", &json!({}))?;
    assert_eq!(report.get("status"), Some(&json!("violations")));
    let missing = |what: &str| EngineError::InvalidParams(what.to_owned());
    let gds = handed(&tools).ok_or_else(|| missing("no file handed over"))?;
    let read = lunarlayout::parse_gds(&gds).map_err(lunarlayout_engine::EditError::from)?;
    assert_eq!(read.cell("inv").map(|c| c.shapes.len()), Some(1));
    assert_eq!(s.loaded_layout().map(|l| l.markers.len()), Some(1));

    // Unsaved work is not dropped for another layout.
    for (id, params) in [
        ("layout.load", json!({ "path": "/d/top.mag" })),
        ("layout.new", json!({})),
        ("layout.close", json!({})),
    ] {
        assert!(s.execute(id, &params).is_err(), "{id}");
    }

    // Written to its file, and drawn on while that went on.
    let mut l = s
        .loaded_layout()
        .cloned()
        .ok_or_else(|| missing("no layout"))?;
    let copy = l.to_gds("/d/layout.gds", Some(0))?;
    l.editor.execute("layout.shape.add", &drawn)?;
    assert!(l.mark_saved(&copy.state, Some("/d/layout.gds".to_owned()), None));
    assert!(l.is_modified(), "the second shape is in no file");
    l.editor.execute("layout.undo", &json!({}))?;
    assert!(!l.is_modified());
    s.show_layout(Some(l));
    let tools = Arc::new(FakeTools {
        layout: copy.bytes,
        ..FakeTools::default()
    });
    s.set_tool_host(Some(tools.clone()));
    s.execute("verify.drc.magic", &json!({}))?;
    assert_eq!(handed(&tools), None, "the saved file itself is checked");
    s.execute("layout.undo", &json!({}))?;
    let modified = s.loaded_layout().map(crate::LoadedLayout::is_modified);
    assert_eq!(modified, Some(true), "the first shape can still be undone");
    assert_eq!(s.history().len(), schematic_steps);
    Ok(())
}

/// A cell opened from its testbench was compared without the supply that the testbench makes global.
#[test]
fn a_cell_opened_from_its_testbench_keeps_the_global_supply() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.execute("doc.new", &json!({ "name": "tb.sch" }))?;
    for (symbol, x, props) in [
        ("devices/res.sym", 0, json!({ "name": "R1", "value": "2k" })),
        (
            "devices/vdd.sym",
            400,
            json!({ "name": "l1", "lab": "VDD" }),
        ),
    ] {
        let part = json!({ "symbol": symbol, "pos": [x, 0], "props": props });
        s.execute("sch.instance.place", &part)?;
    }
    let made = json!({ "name": "cell", "indices": [0] });
    s.execute("sch.subcircuit.make", &made)?;
    s.execute("hier.descend", &json!({ "instance": "x1" }))?;
    let cell = s.document_side(None, true)?;
    assert_eq!(cell.cell, "cell");
    assert!(cell.spice.contains(".GLOBAL VDD"), "{}", cell.spice);
    // From the testbench itself, the layout's cell is compared, not the testbench.
    s.execute("hier.ascend", &json!({}))?;
    let params = json!({ "cell": "cell" });
    let asked = s.schematic_side(&FakeTools::default(), &params, true, "layout")?;
    assert_eq!(asked.cell, "cell");
    Ok(())
}

#[test]
fn lvs_against_an_empty_sheet_asks_for_the_schematic() -> Result<(), EngineError> {
    let mut s = Session::new();
    s.set_tool_host(Some(Arc::new(FakeTools::default())));
    let Err(refused) = s.execute("verify.lvs.run", &json!({ "layout": "/d/top.mag" })) else {
        return Err(crate::verify::invalid("compared with nothing"));
    };
    assert!(refused.to_string().contains("is empty"), "{refused}");
    Ok(())
}
