// SPDX-License-Identifier: GPL-3.0-or-later
//! The schematic and its layout as one: devices are placed from the schematic, and what is picked in
//! one is shown in the other, also on the sheet of a subcircuit.

mod dock_support;

use dock_support::Harness;
use egui::{Event, Pos2};
use lunarlayout_egui::Object;
use lunarschem_ui_egui::{PanelId, PanelPlacement, PlatformRequest};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const STAGE_SYMBOL: &str = "v {xschem version=3.4.8}
K {type=subcircuit
format=\"@name @pinlist @symname\"
template=\"name=x1\"}
B 5 -2.5 -2.5 2.5 2.5 {name=A dir=in}
B 5 97.5 -2.5 102.5 2.5 {name=Y dir=out}
B 5 47.5 47.5 52.5 52.5 {name=VSS dir=inout}
";

const STAGE: &str = "v {xschem version=3.4.8}
C {devices/nmos.sym} 0 0 0 0 {name=M1 model=sky130_fd_pr__nfet_01v8 w=1 l=0.15 m=1 spiceprefix=X}
N -60 0 -20 0 {}
N 20 -30 60 -30 {}
N 20 0 20 30 {}
N 20 30 60 30 {}
C {devices/ipin.sym} -60 0 0 0 {name=p1 lab=A}
C {devices/opin.sym} 60 -30 0 0 {name=p2 lab=Y}
C {devices/iopin.sym} 60 30 0 0 {name=p3 lab=VSS}
";

const TOP: &str = "v {xschem version=3.4.8}
C {stage.sym} 0 0 0 0 {name=x1}
C {stage.sym} 200 0 0 0 {name=x2}
N -40 0 0 0 {lab=IN}
N 100 0 200 0 {lab=MID}
N 300 0 340 0 {lab=OUT}
N 50 50 50 80 {lab=GND}
N 250 50 250 80 {lab=GND}
C {devices/ipin.sym} -40 0 0 0 {name=p1 lab=IN}
C {devices/opin.sym} 340 0 0 0 {name=p2 lab=OUT}
C {devices/iopin.sym} 50 80 0 0 {name=p3 lab=GND}
C {devices/iopin.sym} 250 80 0 0 {name=p4 lab=GND}
";

/// Answer what the layout asks for first: the libraries of the PDK, which this computer does not have.
fn read_cells(h: &mut Harness) {
    for _ in 0..3 {
        h.idle(1);
        for request in h.app.drain_platform_requests() {
            if let PlatformRequest::ReadCells { tab_id, read } = request
                && let Some(answer) = read.answer()
            {
                h.app.deliver_cells(tab_id, answer);
            }
        }
    }
}

/// Two stages of one transistor each, and their layout with both placed. The schematic is on screen, the
/// layout beside it.
fn placed() -> Result<Harness, Box<dyn std::error::Error>> {
    let mut h = Harness::new();
    let session = &mut h.app.session;
    for (id, name, text) in [
        ("lib.register_symbol", "stage.sym", STAGE_SYMBOL),
        ("lib.register_schematic", "stage.sch", STAGE),
        ("doc.load", "two.sch", TOP),
    ] {
        session.execute(id, &json!({ "name": name, "text": text }))?;
    }
    h.idle(3);
    h.app.layout_checks.pdk = "sky130A".to_owned();
    h.app.execute_palette_command("file.new_layout");
    h.idle(3);
    h.click("layout.schematic")?;
    h.idle(3);
    h.click("layout.schematic.place")?;
    read_cells(&mut h);
    h.idle(3);
    Ok(h)
}

/// The marks in the layout, and whether each is there.
fn marks(h: &Harness) -> Vec<(String, bool)> {
    let probe = &h.app.layout_checks.view.probe;
    let Some(Ok(found)) = probe.result() else {
        return Vec::new();
    };
    let marks = probe.marks().iter().map(|m| match &m.object {
        Object::Net(name) => (name.clone(), found.net(name)),
        Object::Device(name) => (name.clone(), found.device(name)),
    });
    marks
        .map(|(name, pieces)| (name, pieces.is_some_and(|p| !p.is_empty())))
        .collect()
}

fn selected(h: &Harness) -> Vec<String> {
    let sch = h.app.session.document.as_schematic();
    let chosen = h.app.session.selection.instances.iter();
    chosen
        .filter_map(|&i| sch?.instances.get(i)?.instance_name())
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_schematic_and_its_layout_show_each_others_selection() -> TestResult {
    let mut h = placed()?;
    assert!(h.has("layout.schematic.notice"));
    let info = h.app.session.execute("layout.probe", &Value::Null)?;
    assert_eq!(
        info["devices"],
        json!({ "found": 2, "missing": [], "of": 2 })
    );
    // A step of a batch takes the netlist of the open schematic, too.
    let steps = json!({ "steps": [{ "id": "layout.devices.place" }] });
    h.app.session.execute("layout.batch", &steps)?;

    let listed = h
        .app
        .layout_checks
        .view
        .probe
        .result()
        .ok_or("no match")??;
    assert_eq!(listed.listed().0, ["x1.XM1", "x2.XM1"]);

    // Beside the schematic, on the sheet of the second stage.
    h.app
        .set_panel_placement(PanelId::Layout, PanelPlacement::DockRight);
    h.app.open_panel(PanelId::Layout);
    h.app
        .navigate_to_sheet_and_target(&["x2".to_owned()], None, None, None);
    h.idle(3);
    h.app
        .session
        .execute("sel.set", &json!({ "instances": [0] }))?;
    h.idle(3);
    assert_eq!(marks(&h), [("x2.M1".to_owned(), true)]);
    // Its input is the net between the stages, and called so in the layout.
    h.app.select_net(Some("A".to_owned()));
    h.app.session.execute("sel.clear", &Value::Null)?;
    h.idle(3);
    assert_eq!(marks(&h), [("MID".to_owned(), true)]);

    // A click on the first transistor leads to the other sheet.
    h.app
        .layout_checks
        .view
        .probe
        .go_to(Object::Device("x1.M1".to_owned()));
    h.idle(3);
    h.click("layout.net")?;
    let middle: Pos2 = h.control("layout.view")?.center();
    h.frame(vec![Event::PointerMoved(middle)]);
    h.button(middle, true);
    h.button(middle, false);
    h.idle(3);
    assert_eq!(h.app.session.hier_path(), "x1.");
    assert_eq!(selected(&h), ["M1"]);
    assert_eq!(marks(&h), [("x1.M1".to_owned(), true)]);
    Ok(())
}

#[test]
fn a_device_changed_in_the_schematic_is_updated_where_it_is() -> TestResult {
    let mut h = placed()?;
    let refs = |h: &Harness| -> Vec<(String, f64)> {
        let layout = h.app.session.loaded_layout();
        let cell = layout.and_then(|l| l.editor.open_cell());
        let refs = cell.map_or(&[][..], |c| &c.refs);
        // Not the contacts to the substrate that were placed with them.
        let own = refs.iter().filter(|r| r.instance_name().is_some());
        own.map(|r| (r.cell.clone(), r.transform.c)).collect()
    };
    let before = refs(&h);
    assert!(!h.has("layout.schematic.update"));
    // The schematic both stages are made of, as someone draws in it with the layout beside.
    h.app
        .set_panel_placement(PanelId::Layout, PanelPlacement::DockRight);
    h.app.open_panel(PanelId::Layout);
    h.app
        .navigate_to_sheet_and_target(&["x1".to_owned()], None, None, None);
    let wider = json!({ "target": { "kind": "instance", "name": "M1" }, "key": "w", "value": "2" });
    h.app.session.execute("sch.prop.set", &wider)?;
    h.idle(6);
    h.click("layout.schematic.update")?;
    read_cells(&mut h);
    h.idle(3);
    let after = refs(&h);
    assert_eq!(after.len(), before.len());
    for ((old, x), (new, now)) in before.iter().zip(&after) {
        assert_eq!((old.as_str(), x), ("nfet_01v8_w1_l0p15_nf1", now));
        assert_eq!(new, "nfet_01v8_w2_l0p15_nf1");
    }
    Ok(())
}
