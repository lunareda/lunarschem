// SPDX-License-Identifier: GPL-3.0-or-later
//! Magic cells, KLayout marker databases and layer properties.

use ferroschem_layout_view::{
    BBox, Hierarchy, LayoutError, MarkerShape, StipplePattern, load_mag, parse_lyp, parse_lyrdb,
    parse_mag,
};

const CHILD: &str = "magic\ntech sky130A\nmagscale 1 2\ntimestamp 1\n<< metal1 >>\n\
    rect 0 0 10 20\n<< checkpaint >>\nrect -900 -900 900 900\n<< labels >>\n\
    rlabel metal1 0 0 10 20 0 A out\nport 1 nsew\n<< end >>\n";

const PARENT: &str = "magic\ntech sky130A\ntimestamp 1\n<< poly >>\ntri 0 0 4 4 se\n\
    use child  child_0 ../lib\narray 0 2 20 0 1 30\ntimestamp 1\ntransform 0 -1 100 1 0 0\n\
    box 0 0 5 10\nuse ghost  ghost_0\ntransform 1 0 0 0 1 0\nbox 0 0 1 1\n<< end >>\n";

#[test]
fn magic_cells_load_with_scales_arrays_and_missing_parts() -> Result<(), LayoutError> {
    let mut hints = Vec::new();
    let layout = load_mag("parent", 0.01, &mut |cell, hint| {
        hints.push((cell.to_owned(), hint.map(str::to_owned)));
        match cell {
            "parent" => Some(PARENT.to_owned()),
            "child" => Some(CHILD.to_owned()),
            _ => None,
        }
    })?;
    assert!(hints.contains(&("child".to_owned(), Some("../lib".to_owned()))));
    assert!((layout.dbu_um - 0.005).abs() < 1e-12);
    assert!(layout.warnings.iter().any(|w| w.contains("ghost")));

    let hier = Hierarchy::new(&layout);
    let parent = layout.cell_position("parent").unwrap_or(usize::MAX);
    // In half lambda the child is 10 x 20. Turned by 90 degrees and moved to x = 200 it covers
    // x 180..200, y 0..10; columns 40 apart now run upwards, rows 60 apart to the left.
    let want = BBox {
        x0: 0.0,
        y0: 0.0,
        x1: 200.0,
        y1: 90.0,
    };
    assert_eq!(hier.bbox(parent), Some(want));
    let metal: u64 = layout
        .layer_ids("metal1")
        .iter()
        .filter_map(|id| hier.counts(parent)?.get(id))
        .map(|n| n.flat)
        .sum();
    assert_eq!(metal, 12, "a box and a label in each of 6 copies");

    // Every unfinished file is refused: half a layout must not pass as a whole one.
    for end in 0..CHILD.trim_end().len() {
        assert!(parse_mag(CHILD.get(..end).unwrap_or("")).is_err());
    }
    Ok(())
}

const LYRDB: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<report-database>
 <description>rules</description><original-file/>
 <generator>drc: script='x.drc'</generator><top-cell>top</top-cell><tags></tags>
 <categories>
  <category><name>met1.1</name><description>width &lt; 0.14</description><categories>
   <category><name>sub</name><description/><categories/></category></categories></category>
  <category><name>met1.2</name><description>space</description><categories/></category>
 </categories>
 <cells><cell><name>top</name><variant/><layout-name/><references/></cell></cells>
 <items>
  <item><tags/><category>'met1.1'</category><cell>top</cell><visited>false</visited>
   <multiplicity>1</multiplicity><values><value>edge-pair: (0,0;0,1)|(0.1,1;0.1,0)</value></values></item>
  <item><tags>waived</tags><category>'met1.1'.sub</category><cell>inv:1</cell>
   <values><value>polygon: (0,0;0,2;2,2)</value><value>text: 'hi'</value></values></item>
 </items>
</report-database>"#;

#[test]
fn marker_databases_give_rules_and_places_and_refuse_cut_files() -> Result<(), LayoutError> {
    let db = parse_lyrdb(LYRDB)?;
    let rules: Vec<&str> = db.rules.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(rules, ["met1.1", "met1.1.sub", "met1.2"]);
    assert_eq!(db.rules.first().map(|r| r.1.as_str()), Some("width < 0.14"));
    assert_eq!(db.total, 2);
    let [edge, polygon] = db.markers.as_slice() else {
        return Err(LayoutError::NotFound("two markers".into()));
    };
    assert_eq!(edge.rule, "met1.1");
    let lines = vec![[(0.0, 0.0), (0.0, 1.0)], [(0.1, 1.0), (0.1, 0.0)]];
    assert_eq!(edge.shapes, [MarkerShape::Edges(lines)]);
    assert!(polygon.waived && polygon.rule == "met1.1.sub" && polygon.shapes.len() == 2);

    for end in 0..LYRDB.len() {
        assert!(
            parse_lyrdb(LYRDB.get(..end).unwrap_or("")).is_err(),
            "a report cut at byte {end} was accepted"
        );
    }
    Ok(())
}

#[test]
fn layer_properties_give_names_and_colours_inside_groups() -> Result<(), LayoutError> {
    let text = "<layer-properties><properties><name>Metals</name><source>*/*@*</source>\
        <group-members><fill-color>#ff0102ff</fill-color><frame-color>#ff102030</frame-color>\
        <dither-pattern>I5</dither-pattern><visible>false</visible>\
        <source>met1.drawing 68/20@1</source></group-members></properties></layer-properties>";
    let styles = parse_lyp(text)?;
    let [met1] = styles.as_slice() else {
        return Err(LayoutError::NotFound("one layer".into()));
    };
    assert_eq!((met1.layer, met1.datatype), (68, 20));
    assert_eq!(met1.name, "met1.drawing");
    assert_eq!(met1.color, Some([1, 2, 255]));
    assert_eq!(met1.frame_color, Some([0x10, 0x20, 0x30]));
    assert_eq!(met1.stipple, StipplePattern::DiagRight);
    assert_eq!(met1.group.as_deref(), Some("Metals"));
    assert!(!met1.visible);
    Ok(())
}
