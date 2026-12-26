// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `lunarschem_render::template` through the public API.

use lunarschem_core::{
    Instance, Pin, PinDirection, Point, Properties, Rotation, Symbol, parse_template_props,
};
use lunarschem_render::template::{TemplateContext, expand_template};

fn sample_res_symbol() -> Symbol {
    let mut sym = Symbol::default();
    sym.props.set(
        "template",
        "name=R1\nvalue=1k\nfootprint=1206\ndevice=resistor\nm=1",
    );
    let mut p1 = Pin::new("P", PinDirection::InOut, Point::new(0.0, -30.0));
    p1.props.set("pinnumber", "1");
    let mut p2 = Pin::new("M", PinDirection::InOut, Point::new(0.0, 30.0));
    p2.props.set("pinnumber", "2");
    sym.pins.push(p1);
    sym.pins.push(p2);
    sym
}

#[test]
fn parses_template_props_with_newlines_and_quotes() {
    let props = parse_template_props("name=l1 author=\"A. Designer\"\nvalue=\"6.386\n+ TC1=0.1\"");
    assert_eq!(props.get("name"), Some("l1"));
    assert_eq!(props.get("author"), Some("A. Designer"));
    assert_eq!(props.get("value"), Some("6.386\n+ TC1=0.1"));
}

#[test]
fn expands_instance_overrides_template_defaults_pinnumbers_and_escapes() {
    let sym = sample_res_symbol();
    let mut inst_props = Properties::default();
    inst_props.set("name", "Rcx");
    inst_props.set("value", "6.386");
    inst_props.set("pinnumber(M)", "9");

    let inst = Instance {
        symbol: "devices/res.sym".to_owned(),
        pos: Point::new(0.0, 0.0),
        rot: Rotation::Deg0,
        flip: false,
        props: inst_props,
        raw_text: None,
        embedded_symbol: None,
        label_offsets: Default::default(),
        hidden_labels: Default::default(),
    };

    let ctx = TemplateContext::new(&inst, &sym, Some("examples/Q1.sch"), "x1.");
    assert_eq!(expand_template("@name", &ctx), "Rcx");
    assert_eq!(expand_template("@value", &ctx), "6.386");
    assert_eq!(expand_template("m=@m", &ctx), "m=1");
    assert_eq!(expand_template("@symname", &ctx), "res");
    assert_eq!(expand_template("@symname_ext", &ctx), "res.sym");
    assert_eq!(expand_template("@schname", &ctx), "Q1");
    assert_eq!(expand_template("@schname_ext", &ctx), "Q1.sch");
    assert_eq!(expand_template("@path", &ctx), "x1.");
    assert_eq!(expand_template("@#0:pinnumber", &ctx), "1");
    assert_eq!(expand_template("@#1:pinnumber", &ctx), "9");
    assert_eq!(expand_template("@#0:name", &ctx), "P");
    assert_eq!(expand_template("@#0:net_name", &ctx), "");
    assert_eq!(expand_template("@spice_get_current", &ctx), "");
    // Without a value the line goes, not only the token; other lines and values stay.
    for unset in [
        "id=@spice_get_node i(\\@m.x\\[id]) A",
        "vgs=expr(@#1:spice_get_voltage - @#2:spice_get_voltage )",
    ] {
        assert_eq!(expand_template(unset, &ctx), "");
        assert_eq!(expand_template(&format!("@name\n{unset}"), &ctx), "Rcx");
    }
    assert_eq!(
        expand_template("@name @spice_get_node i(\\@m.x\\[id]) A", &ctx),
        "Rcx  A"
    );
    assert_eq!(expand_template("(@name)", &ctx), "(Rcx)");
    assert_eq!(
        expand_template("\\@literal @name\\tail", &ctx),
        "@literal Rcxtail"
    );
}
